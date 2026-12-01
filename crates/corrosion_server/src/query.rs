//! Answers server-browser info queries on UDP `game port + 1`.

use std::net::{IpAddr, SocketAddr, UdpSocket};

use bevy::prelude::*;
use corrosion_network::PROTOCOL_VERSION;
use corrosion_network::query::{QUERY_PORT_OFFSET, ServerInfo, parse_request, response};

use crate::state::ServerState;

/// Answers at most this many queries per second (abuse protection).
const MAX_ANSWERS_PER_SEC: f32 = 200.0;

#[derive(Resource)]
pub struct QuerySocket {
    socket: UdpSocket,
    budget: f32,
    /// Seconds until the next heartbeat to the master servers.
    heartbeat_in: f32,
}

impl QuerySocket {
    /// Binds next to the game port; `None` (with a warning) if that fails.
    pub fn bind(ip: IpAddr, game_port: u16) -> Option<UdpSocket> {
        let addr = SocketAddr::new(ip, game_port.wrapping_add(QUERY_PORT_OFFSET));
        match UdpSocket::bind(addr).and_then(|s| s.set_nonblocking(true).map(|()| s)) {
            Ok(s) => Some(s),
            Err(e) => {
                warn!("Server browser queries disabled: cannot bind {addr}: {e}");
                None
            }
        }
    }

    pub fn new(socket: UdpSocket) -> Self {
        Self { socket, budget: MAX_ANSWERS_PER_SEC, heartbeat_in: 1.0 }
    }
}

pub fn server_info(state: &ServerState) -> ServerInfo {
    let eos = corrosion_eos::status();
    let eos_code = match (eos.login, eos.session) {
        (corrosion_eos::LoginState::Ready { code }, corrosion_eos::SessionState::Hosting { .. }) => Some(code),
        _ => None,
    };
    ServerInfo {
        name: state.config.name.clone(),
        motd: state.config.motd.clone(),
        players: state.clients.len() as u16,
        max_players: state.config.max_players as u16,
        port: state.config.port,
        protocol: PROTOCOL_VERSION,
        version: corrosion_shared::GAME_VERSION.to_string(),
        world_size: state.generator.size(),
        eos_code,
    }
}

pub fn answer_queries(time: Res<Time>, state: Res<ServerState>, socket: Option<ResMut<QuerySocket>>) {
    let Some(mut q) = socket else { return };
    q.budget = (q.budget + time.delta_secs() * MAX_ANSWERS_PER_SEC).min(MAX_ANSWERS_PER_SEC);
    // Announce ourselves to the master servers from the query socket: the master
    // verifies us by querying this very port.
    q.heartbeat_in -= time.delta_secs();
    if q.heartbeat_in <= 0.0 && !state.config.master_servers.is_empty() {
        q.heartbeat_in = corrosion_network::master::HEARTBEAT_SECS as f32;
        if let Ok(socket) = q.socket.try_clone() {
            let masters = state.config.master_servers.clone();
            let packet = corrosion_network::master::heartbeat(state.config.port);
            // DNS lookups can block, so resolve off the main thread.
            std::thread::spawn(move || {
                for m in masters {
                    let with_port = if m.contains(':') { m.clone() } else { format!("{m}:{}", corrosion_network::master::DEFAULT_MASTER_PORT) };
                    match std::net::ToSocketAddrs::to_socket_addrs(&with_port).map(|mut it| it.next()) {
                        Ok(Some(addr)) => {
                            let _ = socket.send_to(&packet, addr);
                        }
                        _ => warn!("Master server {m}: cannot resolve"),
                    }
                }
            });
        }
    }
    let mut buf = [0u8; 512];
    let mut info = None;
    while let Ok((n, from)) = q.socket.recv_from(&mut buf) {
        let Some(nonce) = parse_request(&buf[..n]) else { continue };
        if q.budget < 1.0 {
            continue;
        }
        q.budget -= 1.0;
        let info = info.get_or_insert_with(|| server_info(&state));
        let _ = q.socket.send_to(&response(nonce, info), from);
    }
}
