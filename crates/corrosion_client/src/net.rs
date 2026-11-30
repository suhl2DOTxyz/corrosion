//! Client networking: connecting (to an embedded single-player server or a
//! remote server), receiving server messages and sending player intents.

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use bevy::prelude::*;
use bevy_renet::netcode::{ClientAuthentication, NetcodeClientPlugin, NetcodeClientTransport, generate_random_bytes};
use bevy_renet::{RenetClient, RenetClientPlugin, RenetReceive};
use corrosion_items::GameData;
use corrosion_network::{
    Channel, ClientMessage, ConnectRequest, MoveUpdate, PROTOCOL_ID, PROTOCOL_VERSION, ServerMessage, Welcome, connection_config,
    decode, encode,
};
use corrosion_server::{EmbeddedServer, ServerConfig};
use serde::{Deserialize, Serialize};

use crate::player::{LocalPlayer, Look, Motor};
use crate::settings::ClientSettings;
use crate::{AppState, InGameMenu};

pub struct NetPlugin;

impl Plugin for NetPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((RenetClientPlugin, NetcodeClientPlugin))
            .add_message::<NetMessage>()
            .init_resource::<MenuMessage>()
            .insert_resource(Data(Arc::new(GameData::builtin())))
            .add_systems(OnEnter(AppState::Connecting), begin_connection)
            .add_systems(OnEnter(AppState::MainMenu), end_connection.in_set(EndConnection))
            .add_systems(PreUpdate, receive_messages.after(RenetReceive).run_if(resource_exists::<RenetClient>))
            .add_systems(
                Update,
                (connection_watchdog, connecting_progress.run_if(in_state(AppState::Connecting)))
                    .run_if(resource_exists::<Session>),
            )
            .add_systems(Update, send_movement.run_if(in_state(AppState::InGame)))
            .add_systems(Update, announce_eos_code.run_if(in_state(AppState::InGame)));
    }
}

/// System set containing connection teardown (runs on entering the main menu).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EndConnection;

impl NetPlugin {
    pub fn end_connection_set() -> EndConnection {
        EndConnection
    }
}

/// Item and recipe definitions (must match the server's).
#[derive(Resource, Clone)]
pub struct Data(pub Arc<GameData>);

/// A decoded server message, delivered to every interested system.
#[derive(Message, Clone, Debug)]
pub struct NetMessage(pub ServerMessage);

/// Where to connect.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectTarget {
    /// Start (or continue) the local single-player world.
    SinglePlayer,
    Remote(String),
}

/// Request to start a session; inserted by the menu before entering `Connecting`.
#[derive(Resource, Clone, Debug)]
pub struct PendingConnect(pub ConnectTarget);

/// Message shown on the main menu (e.g. why a connection failed).
#[derive(Resource, Default, Clone, Debug)]
pub struct MenuMessage(pub Option<String>);

/// The active connection.
#[derive(Resource)]
pub struct Session {
    pub target: ConnectTarget,
    pub addr: SocketAddr,
    pub embedded: Option<EmbeddedServer>,
    pub welcome: Option<Welcome>,
    pub got_world: bool,
    pub spawn: Option<Vec3>,
    pub started: f64,
    seq: u32,
    send_timer: f32,
    pub jumped: bool,
}

impl Session {
    pub fn is_single_player(&self) -> bool {
        self.target == ConnectTarget::SinglePlayer
    }
}

/// Sends a message to the server on the appropriate channel.
pub fn send(client: &mut RenetClient, msg: &ClientMessage) {
    let channel = match msg {
        ClientMessage::Move(_) => Channel::Unreliable,
        _ => Channel::Reliable,
    };
    client.send_message(channel, encode(msg));
}

pub fn data_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x).join("corrosion");
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".local/share/corrosion"))
        .unwrap_or_else(|| PathBuf::from("saves"))
}

/// Per-server identity keys (`~/.config/corrosion/identities.toml`).
/// A separate random key per server means one server cannot impersonate you on another.
#[derive(Default, Serialize, Deserialize)]
struct Identities {
    servers: HashMap<String, String>,
}

fn identity_for(server_key: &str) -> [u8; 16] {
    let path = ClientSettings::user_config_dir().map(|d| d.join("identities.toml"));
    let mut ids: Identities = path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default();
    if let Some(hex) = ids.servers.get(server_key)
        && let Some(bytes) = parse_hex16(hex)
    {
        return bytes;
    }
    let key: [u8; 16] = generate_random_bytes();
    ids.servers.insert(server_key.to_string(), key.iter().map(|b| format!("{b:02x}")).collect());
    if let Some(p) = path {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = toml::to_string(&ids) {
            let tmp = p.with_extension("toml.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }
    key
}

fn parse_hex16(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Resolves "host[:port]" to a socket address.
pub fn resolve(addr: &str) -> Result<SocketAddr, String> {
    let addr = addr.trim();
    let with_port = if addr.contains(':') && !addr.ends_with(']') { addr.to_string() } else { format!("{addr}:{}", corrosion_network::DEFAULT_PORT) };
    with_port
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve '{addr}': {e}"))?
        .find(|a| a.is_ipv4())
        .or_else(|| with_port.to_socket_addrs().ok()?.next())
        .ok_or_else(|| format!("no address for '{addr}'"))
}

fn begin_connection(
    mut commands: Commands,
    pending: Option<Res<PendingConnect>>,
    settings: Res<ClientSettings>,
    time: Res<Time>,
    mut menu_msg: ResMut<MenuMessage>,
    mut next: ResMut<NextState<AppState>>,
) {
    let target = pending.map(|p| p.0.clone()).unwrap_or(ConnectTarget::SinglePlayer);
    commands.remove_resource::<PendingConnect>();
    let fail = |msg: String, menu_msg: &mut MenuMessage, next: &mut NextState<AppState>| {
        error!("{msg}");
        menu_msg.0 = Some(msg);
        next.set(AppState::MainMenu);
    };

    let (addr, embedded, server_key) = match &target {
        ConnectTarget::SinglePlayer => {
            // The autotest plays in a fresh throwaway world, never the real save.
            let save_dir = match crate::autotest::autotest_dir() {
                Some(dir) => {
                    let d = dir.join("save");
                    let _ = std::fs::remove_dir_all(&d);
                    d
                }
                None => data_dir().join("saves").join("singleplayer"),
            };
            let new_world = !corrosion_server::persistence::save_path(&save_dir).exists();
            let seed = if new_world && crate::autotest::autotest_dir().is_none() {
                u64::from_le_bytes(generate_random_bytes::<8>()) % 1_000_000
            } else {
                1337
            };
            // Hosting for friends turns off admin commands, which would apply to everyone.
            let hosting = settings.hosting.allow_friends && crate::autotest::autotest_dir().is_none();
            let config = ServerConfig {
                name: format!("{}'s world", settings.player.name),
                motd: String::new(),
                save_dir,
                world_seed: seed,
                max_players: if hosting { 8 } else { 4 },
                autosave_secs: 120,
                allow_cheats: !hosting,
                port: settings.hosting.port,
                ..Default::default()
            };
            let started = if hosting { EmbeddedServer::start_hosted(config) } else { EmbeddedServer::start(config) };
            if hosting && started.is_ok() {
                info!("Hosting single-player world for friends on UDP port {}", settings.hosting.port);
                if settings.hosting.eos {
                    let game = std::net::SocketAddr::from(([127, 0, 0, 1], settings.hosting.port));
                    match corrosion_eos::start(&settings.player.name).and_then(|()| corrosion_eos::host(game)) {
                        Ok(()) => info!("Also sharing the world over EOS; the join code appears once logged in"),
                        Err(e) => info!("Not sharing over EOS: {e}"),
                    }
                }
            }
            match started {
                Ok(s) => (s.addr, Some(s), "singleplayer".to_string()),
                Err(e) => return fail(format!("Could not start the world: {e}"), &mut menu_msg, &mut next),
            }
        }
        ConnectTarget::Remote(a) => match corrosion_eos::parse_join_code(a) {
            // An EOS join code: tunnel the normal connection through EOS P2P.
            Some(code) => {
                if let Err(e) = corrosion_eos::start(&settings.player.name) {
                    return fail(format!("Cannot use EOS join codes: {e}"), &mut menu_msg, &mut next);
                }
                match corrosion_eos::join(&code) {
                    Ok(local) => (local, None, format!("eos:{code}")),
                    Err(e) => return fail(format!("EOS join failed: {e}"), &mut menu_msg, &mut next),
                }
            }
            None => match resolve(a) {
                Ok(addr) => (addr, None, addr.to_string()),
                Err(e) => return fail(e, &mut menu_msg, &mut next),
            },
        },
    };

    let socket = match UdpSocket::bind(if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }) {
        Ok(s) => s,
        Err(e) => return fail(format!("Cannot open socket: {e}"), &mut menu_msg, &mut next),
    };
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let request = ConnectRequest { protocol_version: PROTOCOL_VERSION, name: settings.player.name.clone(), identity: identity_for(&server_key) };
    let auth = ClientAuthentication::Unsecure {
        protocol_id: PROTOCOL_ID,
        client_id: u64::from_le_bytes(generate_random_bytes::<8>()),
        server_addr: addr,
        user_data: Some(request.to_user_data()),
    };
    let transport = match NetcodeClientTransport::new(now, auth, socket) {
        Ok(t) => t,
        Err(e) => return fail(format!("Cannot connect: {e}"), &mut menu_msg, &mut next),
    };
    info!("Connecting to {addr} as '{}'", settings.player.name);
    commands.insert_resource(RenetClient::new(connection_config()));
    commands.insert_resource(transport);
    commands.insert_resource(Session {
        target,
        addr,
        embedded,
        welcome: None,
        got_world: false,
        spawn: None,
        started: time.elapsed_secs_f64(),
        seq: 0,
        send_timer: 0.0,
        jumped: false,
    });
}

fn end_connection(mut commands: Commands, session: Option<ResMut<Session>>, transport: Option<ResMut<NetcodeClientTransport>>) {
    if let Some(mut t) = transport {
        t.disconnect();
    }
    commands.remove_resource::<NetcodeClientTransport>();
    commands.remove_resource::<RenetClient>();
    if corrosion_eos::status().session != corrosion_eos::SessionState::Idle {
        corrosion_eos::stop_session();
    }
    if let Some(mut s) = session {
        if let Some(mut server) = s.embedded.take() {
            info!("Stopping single-player world (saving)...");
            server.stop();
        }
        commands.remove_resource::<Session>();
    }
}

fn receive_messages(mut client: ResMut<RenetClient>, mut out: MessageWriter<NetMessage>) {
    for channel in [Channel::Reliable, Channel::Bulk, Channel::Unreliable] {
        while let Some(bytes) = client.receive_message(channel) {
            match decode::<ServerMessage>(&bytes) {
                Ok(m) => {
                    out.write(NetMessage(m));
                }
                Err(e) => warn!("Bad message from server: {e}"),
            }
        }
    }
}

/// Detects lost connections and connection timeouts.
fn connection_watchdog(
    client: Option<Res<RenetClient>>,
    transport: Option<Res<NetcodeClientTransport>>,
    session: Res<Session>,
    time: Res<Time>,
    state: Res<State<AppState>>,
    mut menu_msg: ResMut<MenuMessage>,
    mut next: ResMut<NextState<AppState>>,
    mut messages: MessageReader<NetMessage>,
) {
    let mut notice = None;
    for m in messages.read() {
        if let ServerMessage::Notice(n) = &m.0 {
            notice = Some(n.clone());
        }
    }
    let Some(client) = client else { return };
    if client.is_disconnected() {
        let reason = transport
            .and_then(|t| t.disconnect_reason())
            .map(|r| format!("{r:?}"))
            .or_else(|| client.disconnect_reason().map(|r| format!("{r:?}")))
            .unwrap_or_else(|| "connection lost".into());
        let text = match notice {
            Some(n) => format!("Disconnected: {n}"),
            None => format!("Disconnected from server ({reason})"),
        };
        warn!("{text}");
        menu_msg.0 = Some(text);
        next.set(AppState::MainMenu);
        return;
    }
    // EOS needs time to log in and punch through NATs (or fall back to a relay).
    let eos_code = match &session.target {
        ConnectTarget::Remote(a) => corrosion_eos::parse_join_code(a),
        ConnectTarget::SinglePlayer => None,
    };
    let limit = if eos_code.is_some() { 45.0 } else { 15.0 };
    if *state.get() == AppState::Connecting && time.elapsed_secs_f64() - session.started > limit {
        menu_msg.0 = Some(match (eos_code, corrosion_eos::status().login) {
            (Some(_), corrosion_eos::LoginState::Failed(e)) => format!("Could not connect over EOS: {e}"),
            (Some(code), _) => format!("Could not reach {} over EOS (timed out)", corrosion_eos::pretty_join_code(&code)),
            (None, _) => format!("Could not connect to {} (timed out)", session.addr),
        });
        next.set(AppState::MainMenu);
    }
}

/// Collects the initial state and enters the game once everything arrived.
fn connecting_progress(
    mut commands: Commands,
    mut session: ResMut<Session>,
    mut messages: MessageReader<NetMessage>,
    data: Res<Data>,
    mut next: ResMut<NextState<AppState>>,
    mut menu_msg: ResMut<MenuMessage>,
) {
    for m in messages.read() {
        match &m.0 {
            ServerMessage::Welcome(w) => {
                if w.data_checksum != data.0.checksum() {
                    warn!("Server game data differs from ours (modded server?); item names may be wrong");
                }
                info!("Connected to '{}' ({}), world seed {} size {}", w.server_name, session.addr, w.world.seed, w.world.size);
                commands.insert_resource(crate::world::GameWorld::new(w.world));
                session.welcome = Some(w.clone());
            }
            ServerMessage::WorldState { .. } => session.got_world = true,
            ServerMessage::Teleport { position, .. } => session.spawn = Some(*position),
            _ => {}
        }
    }
    if session.welcome.is_some() && session.got_world && session.spawn.is_some() {
        menu_msg.0 = None;
        next.set(AppState::InGame);
    }
}

/// Sends the local player's movement ~30 times per second.
fn send_movement(
    time: Res<Time>,
    mut session: ResMut<Session>,
    client: Option<ResMut<RenetClient>>,
    player: Query<(&Motor, &Look), With<LocalPlayer>>,
    menu: Res<State<InGameMenu>>,
) {
    let Some(mut client) = client else { return };
    let Ok((motor, look)) = player.single() else { return };
    session.send_timer -= time.delta_secs();
    if motor.state.velocity.y > 3.0 && motor.state.air_time < 0.05 {
        session.jumped = true;
    }
    let idle = *menu.get() != InGameMenu::None && motor.state.velocity.length() < 0.01;
    if session.send_timer > 0.0 || (idle && session.send_timer > -0.5) {
        return;
    }
    session.send_timer = 1.0 / 30.0;
    session.seq += 1;
    let s = &motor.state;
    let update = MoveUpdate {
        seq: session.seq,
        position: s.position,
        velocity: s.velocity,
        yaw: look.yaw,
        pitch: look.pitch,
        mode: s.mode,
        crouch: s.crouch,
        sprinting: s.sprinting,
        jumped: std::mem::take(&mut session.jumped),
    };
    send(&mut client, &ClientMessage::Move(update));
}

/// Tells the host their EOS join code once EOS has logged in.
fn announce_eos_code(time: Res<Time>, mut local: ResMut<crate::game_state::LocalState>, mut announced: Local<Option<String>>, mut timer: Local<f32>) {
    *timer -= time.delta_secs();
    if *timer > 0.0 {
        return;
    }
    *timer = 1.0;
    let status = corrosion_eos::status();
    if let (corrosion_eos::LoginState::Ready { code }, corrosion_eos::SessionState::Hosting { .. }) = (&status.login, &status.session)
        && announced.as_deref() != Some(code.as_str())
    {
        local.push_feed(format!("Friends can join with EOS code {}", corrosion_eos::pretty_join_code(code)), true);
        *announced = Some(code.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_adds_default_port() {
        let a = resolve("127.0.0.1").unwrap();
        assert_eq!(a.port(), corrosion_network::DEFAULT_PORT);
        let b = resolve("127.0.0.1:4000").unwrap();
        assert_eq!(b.port(), 4000);
    }

    #[test]
    fn hex_identity_round_trip() {
        let k = [0x0f, 0xa0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0xff];
        let hex: String = k.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(parse_hex16(&hex), Some(k));
        assert_eq!(parse_hex16("zz"), None);
    }
}

