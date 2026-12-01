//! Server browser: finds servers on the local network (UDP broadcast) and
//! refreshes recently played servers, using the info query on `port + 1`.

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::{Activate, Button};
use corrosion_network::query::{QUERY_PORT_OFFSET, ServerInfo, parse_response, query_addr, request};
use corrosion_network::{DEFAULT_PORT, ServerMessage};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::menu::{AddressInput, LastServerAddress, NameInput, connect_to};
use crate::net::{ConnectTarget, NetMessage, Session};
use crate::settings::ClientSettings;
use crate::ui::{text, theme};

pub struct BrowserPlugin;

impl Plugin for BrowserPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ServerBrowser>()
            .add_systems(OnEnter(AppState::MainMenu), start_browsing)
            .add_systems(Update, (scan, show_list).chain().run_if(in_state(AppState::MainMenu)))
            .add_systems(Update, remember_server.run_if(resource_exists::<Session>));
    }
}

/// Marker for the list container in the connect panel.
#[derive(Component)]
pub struct BrowserList;

#[derive(Clone, Debug)]
pub struct BrowserEntry {
    /// What the player would type to connect.
    pub address: String,
    pub info: ServerInfo,
    pub ping_ms: u32,
    pub recent: bool,
    seen: Instant,
}

#[derive(Resource, Default)]
pub struct ServerBrowser {
    socket: Option<UdpSocket>,
    pub entries: Vec<BrowserEntry>,
    /// Recently played servers: typed address -> resolved address (filled in the background).
    recent: Arc<Mutex<Vec<(String, Option<SocketAddr>)>>>,
    /// Servers listed by the configured master servers (filled in the background).
    internet: Arc<Mutex<Vec<SocketAddr>>>,
    /// Outstanding queries: nonce -> (sent at, typed address if a recent server).
    pending: HashMap<u64, Instant>,
    nonce: u64,
    timer: f32,
    shown: Vec<(String, u16, u32)>,
}

/// `~/.config/corrosion/servers.toml`.
#[derive(Default, Serialize, Deserialize)]
struct RecentFile {
    recent: Vec<String>,
}

fn recent_path() -> Option<std::path::PathBuf> {
    ClientSettings::user_config_dir().map(|d| d.join("servers.toml"))
}

fn load_recent() -> Vec<String> {
    recent_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| toml::from_str::<RecentFile>(&t).ok())
        .map(|f| f.recent)
        .unwrap_or_default()
}

/// Adds `address` to the front of the recent list (max 8 entries).
pub fn add_recent(address: &str) {
    let mut recent = load_recent();
    recent.retain(|a| a != address);
    recent.insert(0, address.to_string());
    recent.truncate(8);
    if let Some(p) = recent_path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = toml::to_string(&RecentFile { recent }) {
            let _ = std::fs::write(p, t);
        }
    }
}

fn start_browsing(mut browser: ResMut<ServerBrowser>, settings: Res<crate::settings::ClientSettings>) {
    browser.entries.clear();
    browser.shown.clear();
    browser.timer = 0.0;
    if browser.socket.is_none() {
        browser.socket = UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| {
                s.set_nonblocking(true)?;
                s.set_broadcast(true)?;
                Ok(s)
            })
            .map_err(|e| warn!("Server browser disabled: {e}"))
            .ok();
    }
    // Download the internet server lists off the main thread.
    let internet = Arc::clone(&browser.internet);
    let masters = settings.browser.master_servers.clone();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        for m in masters {
            let with_port = if m.contains(':') { m.clone() } else { format!("{m}:{}", corrosion_network::master::DEFAULT_MASTER_PORT) };
            let Some(addr) = with_port.to_socket_addrs().ok().and_then(|mut it| it.next()) else {
                warn!("Master server {m}: cannot resolve");
                continue;
            };
            match corrosion_network::master::fetch_list(addr, std::time::Duration::from_secs(3)) {
                Ok(list) => {
                    info!("Master server {m}: {} servers", list.len());
                    all.extend(list);
                }
                Err(e) => warn!("{e}"),
            }
        }
        all.sort();
        all.dedup();
        if let Ok(mut l) = internet.lock() {
            *l = all;
        }
    });
    // Resolve recent servers off the main thread (DNS can be slow).
    let list = Arc::clone(&browser.recent);
    std::thread::spawn(move || {
        let resolved: Vec<(String, Option<SocketAddr>)> = load_recent()
            .into_iter()
            .filter(|a| corrosion_eos::parse_join_code(a).is_none())
            .map(|a| {
                let with_port = if a.contains(':') { a.clone() } else { format!("{a}:{DEFAULT_PORT}") };
                let addr = with_port.to_socket_addrs().ok().and_then(|mut it| it.next());
                (a, addr)
            })
            .collect();
        if let Ok(mut l) = list.lock() {
            *l = resolved;
        }
    });
}

fn scan(time: Res<Time>, mut browser: ResMut<ServerBrowser>) {
    let b = &mut *browser;
    let Some(socket) = &b.socket else { return };
    b.timer -= time.delta_secs();
    if b.timer <= 0.0 {
        b.timer = 3.0;
        b.nonce = b.nonce.wrapping_add(1) ^ (time.elapsed().as_nanos() as u64).rotate_left(17);
        let req = request(b.nonce);
        b.pending.retain(|_, sent| sent.elapsed().as_secs_f32() < 5.0);
        b.pending.insert(b.nonce, Instant::now());
        // Everyone on the LAN listening on the default query port.
        let _ = socket.send_to(&req, SocketAddr::from(([255, 255, 255, 255], DEFAULT_PORT + QUERY_PORT_OFFSET)));
        if let Ok(list) = b.recent.lock() {
            for (_, addr) in list.iter() {
                if let Some(a) = addr {
                    let _ = socket.send_to(&req, query_addr(*a));
                }
            }
        }
        if let Ok(list) = b.internet.lock() {
            for a in list.iter() {
                let _ = socket.send_to(&req, query_addr(*a));
            }
        }
    }
    let mut buf = [0u8; 1500];
    while let Ok((n, from)) = socket.recv_from(&mut buf) {
        let Some((nonce, info)) = parse_response(&buf[..n]) else { continue };
        let Some(sent) = b.pending.get(&nonce) else { continue };
        let game = SocketAddr::new(from.ip(), info.port);
        let recent_name = b.recent.lock().ok().and_then(|l| l.iter().find(|(_, a)| *a == Some(game)).map(|(name, _)| name.clone()));
        let address = recent_name.clone().unwrap_or_else(|| game.to_string());
        let entry = BrowserEntry { address: address.clone(), ping_ms: sent.elapsed().as_millis() as u32, recent: recent_name.is_some(), info, seen: Instant::now() };
        match b.entries.iter_mut().find(|e| e.address == address) {
            Some(e) => *e = entry,
            None => b.entries.push(entry),
        }
    }
    b.entries.retain(|e| e.seen.elapsed().as_secs_f32() < 10.0);
    b.entries.sort_by(|x, y| y.info.players.cmp(&x.info.players).then(x.ping_ms.cmp(&y.ping_ms)));
}

/// One line describing a server.
pub fn describe(e: &BrowserEntry) -> String {
    let mut s = format!("{}  ·  {}/{}  ·  {} ms", e.info.name, e.info.players, e.info.max_players, e.ping_ms);
    if e.recent {
        s.push_str("  ·  recent");
    }
    if !e.info.compatible() {
        s.push_str("  ·  other version");
    }
    s
}

fn show_list(mut commands: Commands, mut browser: ResMut<ServerBrowser>, lists: Query<Entity, With<BrowserList>>) {
    let Ok(list) = lists.single() else { return };
    let shown: Vec<(String, u16, u32)> = browser.entries.iter().map(|e| (e.address.clone(), e.info.players, e.ping_ms / 20)).collect();
    if shown == browser.shown {
        return;
    }
    browser.shown = shown;
    commands.entity(list).despawn_children();
    if browser.entries.is_empty() {
        commands.entity(list).with_child(text("No servers found yet", 14.0, theme::TEXT_DIM));
        return;
    }
    for e in browser.entries.iter().take(6) {
        let address = e.address.clone();
        let joinable = e.info.compatible();
        commands.entity(list).with_children(|l| {
            let mut row = l.spawn((
                Button,
                crate::ui::ThemedButton::default(),
                bevy::picking::hover::Hovered::default(),
                Node {
                    width: px(420),
                    height: px(32),
                    padding: UiRect::horizontal(px(10)),
                    align_items: AlignItems::Center,
                    border: UiRect::left(px(3)),
                    ..default()
                },
                BackgroundColor(theme::PANEL),
                BorderColor::all(if joinable { theme::ACCENT } else { theme::PANEL_BORDER }),
            ));
            row.with_child(text(&describe(e), 14.0, if joinable { theme::TEXT } else { theme::TEXT_DIM }));
            if joinable {
                row.observe(
                    move |_: On<Activate>,
                          mut commands: Commands,
                          name: Query<&EditableText, (With<NameInput>, Without<AddressInput>)>,
                          mut settings: ResMut<ClientSettings>,
                          mut last: ResMut<LastServerAddress>,
                          mut next: ResMut<NextState<AppState>>| {
                        connect_to(&mut commands, address.clone(), &name, &mut settings, &mut last, &mut next);
                    },
                );
            }
        });
    }
}

/// Remembers a remote server once the connection succeeds.
fn remember_server(session: Res<Session>, mut messages: MessageReader<NetMessage>) {
    for NetMessage(m) in messages.read() {
        if let ServerMessage::Welcome(_) = m
            && let ConnectTarget::Remote(a) = &session.target
            && corrosion_eos::parse_join_code(a).is_none()
        {
            add_recent(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_flag_recent_and_incompatible_servers() {
        let info = ServerInfo {
            name: "Rust Belt".into(),
            motd: String::new(),
            players: 4,
            max_players: 50,
            port: 28015,
            protocol: corrosion_network::PROTOCOL_VERSION + 1,
            version: "9.9".into(),
            world_size: 2048.0,
            eos_code: None,
        };
        let e = BrowserEntry { address: "x:1".into(), info, ping_ms: 33, recent: true, seen: Instant::now() };
        let d = describe(&e);
        assert!(d.contains("Rust Belt") && d.contains("4/50") && d.contains("33 ms") && d.contains("recent") && d.contains("other version"));
    }
}
