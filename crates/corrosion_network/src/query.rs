//! Server info queries for the server browser.
//!
//! Servers answer on UDP `game port + 1` (separate from netcode). A request is
//! padded to `REQUEST_LEN` bytes and the answer is small, so the responder
//! cannot be abused to amplify traffic. Clients broadcast requests on the LAN
//! and send them directly to servers they know to measure ping.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::PROTOCOL_VERSION;

/// Query port = game port + this.
pub const QUERY_PORT_OFFSET: u16 = 1;
const REQUEST_MAGIC: &[u8; 6] = b"CRSNQ1";
const RESPONSE_MAGIC: &[u8; 6] = b"CRSNR1";
/// Requests are padded to this size (anti-amplification).
pub const REQUEST_LEN: usize = 96;
const MAX_NAME: usize = 48;
const MAX_MOTD: usize = 160;

/// Public description of a running server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    pub motd: String,
    pub players: u16,
    pub max_players: u16,
    /// UDP game port (the query arrives on `port + 1`).
    pub port: u16,
    pub protocol: u32,
    pub version: String,
    pub world_size: f32,
    /// EOS join code, when the server is also shared over EOS.
    pub eos_code: Option<String>,
}

impl ServerInfo {
    fn clamped(&self) -> ServerInfo {
        let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
        ServerInfo { name: cut(&self.name, MAX_NAME), motd: cut(&self.motd, MAX_MOTD), ..self.clone() }
    }

    /// Whether this client can join (same protocol).
    pub fn compatible(&self) -> bool {
        self.protocol == PROTOCOL_VERSION
    }
}

pub fn request(nonce: u64) -> [u8; REQUEST_LEN] {
    let mut r = [0u8; REQUEST_LEN];
    r[..6].copy_from_slice(REQUEST_MAGIC);
    r[6..14].copy_from_slice(&nonce.to_le_bytes());
    r
}

/// The nonce of a valid request.
pub fn parse_request(buf: &[u8]) -> Option<u64> {
    (buf.len() >= REQUEST_LEN && &buf[..6] == REQUEST_MAGIC).then(|| u64::from_le_bytes(buf[6..14].try_into().unwrap_or([0; 8])))
}

pub fn response(nonce: u64, info: &ServerInfo) -> Vec<u8> {
    let mut out = Vec::with_capacity(320);
    out.extend_from_slice(RESPONSE_MAGIC);
    out.extend_from_slice(&nonce.to_le_bytes());
    out.extend_from_slice(&postcard::to_stdvec(&info.clamped()).unwrap_or_default());
    out
}

pub fn parse_response(buf: &[u8]) -> Option<(u64, ServerInfo)> {
    if buf.len() < 14 || &buf[..6] != RESPONSE_MAGIC {
        return None;
    }
    let nonce = u64::from_le_bytes(buf[6..14].try_into().ok()?);
    let info: ServerInfo = postcard::from_bytes(&buf[14..]).ok()?;
    Some((nonce, info))
}

/// Query address for a game address.
pub fn query_addr(game: SocketAddr) -> SocketAddr {
    SocketAddr::new(game.ip(), game.port().wrapping_add(QUERY_PORT_OFFSET))
}

/// Asks one server for its info; returns it with the round-trip time.
pub fn query_blocking(game: SocketAddr, timeout: Duration) -> Result<(ServerInfo, Duration), String> {
    let socket = UdpSocket::bind(if game.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_millis(100))).map_err(|e| e.to_string())?;
    let nonce = Instant::now().elapsed().as_nanos() as u64 ^ 0x5EED_C0DE;
    let start = Instant::now();
    let mut buf = [0u8; 1500];
    let mut next_send = start;
    while start.elapsed() < timeout {
        if Instant::now() >= next_send {
            socket.send_to(&request(nonce), query_addr(game)).map_err(|e| e.to_string())?;
            next_send = Instant::now() + Duration::from_millis(500);
        }
        if let Ok((n, _)) = socket.recv_from(&mut buf)
            && let Some((got, info)) = parse_response(&buf[..n])
            && got == nonce
        {
            return Ok((info, start.elapsed()));
        }
    }
    Err(format!("no answer from {game}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> ServerInfo {
        ServerInfo {
            name: "Rusty".into(),
            motd: "hi".into(),
            players: 3,
            max_players: 50,
            port: 28015,
            protocol: PROTOCOL_VERSION,
            version: "0.1.0".into(),
            world_size: 2048.0,
            eos_code: None,
        }
    }

    #[test]
    fn requests_and_responses_round_trip() {
        let r = request(42);
        assert_eq!(parse_request(&r), Some(42));
        assert_eq!(parse_request(&r[..20]), None, "short requests are ignored");
        let resp = response(42, &info());
        assert_eq!(parse_response(&resp), Some((42, info())));
        assert_eq!(parse_response(b"garbage"), None);
        assert!(info().compatible());
    }

    #[test]
    fn responses_stay_small_even_with_long_texts() {
        let long = ServerInfo { name: "n".repeat(500), motd: "m".repeat(5000), ..info() };
        let resp = response(1, &long);
        assert!(resp.len() < 300, "response is {} bytes", resp.len());
        // Amplification factor stays below ~3x.
        assert!(resp.len() < REQUEST_LEN * 3);
        assert_eq!(parse_response(&resp).unwrap().1.name.len(), MAX_NAME);
    }
}
