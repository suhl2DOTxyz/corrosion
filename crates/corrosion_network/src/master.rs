//! Master server protocol: a public list of internet servers.
//!
//! Dedicated servers send a heartbeat to the master every few minutes. The master
//! lists a server only after it answers an info query on its own query port
//! (`port + 1`), so nobody can list someone else's address. Clients ask the
//! master for the list page by page and then query each server directly.
//!
//! Like the info query, every request is padded to `REQUEST_LEN` bytes and
//! every reply is kept under three times that, so a master cannot be used to
//! amplify traffic towards a spoofed address.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::query::REQUEST_LEN;

/// Default UDP port of a master server.
pub const DEFAULT_MASTER_PORT: u16 = 28_100;
/// Servers send a heartbeat this often.
pub const HEARTBEAT_SECS: u64 = 120;
/// A server stays listed this long after its last verified heartbeat.
pub const LISTING_SECS: u64 = 330;
/// Addresses per list page (12 IPv6 addresses still fit the reply limit).
pub const PAGE_SIZE: usize = 12;

const HEARTBEAT_MAGIC: &[u8; 6] = b"CRSNH1";
const LIST_MAGIC: &[u8; 6] = b"CRSNL1";
const REPLY_MAGIC: &[u8; 6] = b"CRSNM1";

/// "I run a game server on `game_port` at the address this packet comes from."
pub fn heartbeat(game_port: u16) -> [u8; REQUEST_LEN] {
    let mut r = [0u8; REQUEST_LEN];
    r[..6].copy_from_slice(HEARTBEAT_MAGIC);
    r[6..8].copy_from_slice(&game_port.to_le_bytes());
    r
}

pub fn parse_heartbeat(buf: &[u8]) -> Option<u16> {
    (buf.len() >= REQUEST_LEN && &buf[..6] == HEARTBEAT_MAGIC).then(|| u16::from_le_bytes([buf[6], buf[7]]))
}

pub fn list_request(nonce: u64, page: u16) -> [u8; REQUEST_LEN] {
    let mut r = [0u8; REQUEST_LEN];
    r[..6].copy_from_slice(LIST_MAGIC);
    r[6..14].copy_from_slice(&nonce.to_le_bytes());
    r[14..16].copy_from_slice(&page.to_le_bytes());
    r
}

pub fn parse_list_request(buf: &[u8]) -> Option<(u64, u16)> {
    if buf.len() < REQUEST_LEN || &buf[..6] != LIST_MAGIC {
        return None;
    }
    Some((u64::from_le_bytes(buf[6..14].try_into().ok()?), u16::from_le_bytes([buf[14], buf[15]])))
}

/// One page of the server list (`servers` holds at most `PAGE_SIZE` addresses).
pub fn list_reply(nonce: u64, page: u16, pages: u16, servers: &[SocketAddr]) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(REPLY_MAGIC);
    out.extend_from_slice(&nonce.to_le_bytes());
    out.extend_from_slice(&page.to_le_bytes());
    out.extend_from_slice(&pages.to_le_bytes());
    let servers = &servers[..servers.len().min(PAGE_SIZE)];
    out.extend_from_slice(&postcard::to_stdvec(servers).unwrap_or_default());
    out
}

/// (nonce, page, total pages, addresses)
pub fn parse_list_reply(buf: &[u8]) -> Option<(u64, u16, u16, Vec<SocketAddr>)> {
    if buf.len() < 18 || &buf[..6] != REPLY_MAGIC {
        return None;
    }
    let nonce = u64::from_le_bytes(buf[6..14].try_into().ok()?);
    let page = u16::from_le_bytes([buf[14], buf[15]]);
    let pages = u16::from_le_bytes([buf[16], buf[17]]);
    let servers: Vec<SocketAddr> = postcard::from_bytes(&buf[18..]).ok()?;
    Some((nonce, page, pages, servers))
}

/// Downloads the whole list from a master (blocking).
pub fn fetch_list(master: SocketAddr, timeout: Duration) -> Result<Vec<SocketAddr>, String> {
    let socket = UdpSocket::bind(if master.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_millis(100))).map_err(|e| e.to_string())?;
    let nonce = Instant::now().elapsed().as_nanos() as u64 ^ 0x4D41_5354_4552;
    let start = Instant::now();
    let mut got: Vec<Option<Vec<SocketAddr>>> = Vec::new();
    let mut buf = [0u8; 1500];
    let mut next_send = start;
    while start.elapsed() < timeout {
        if Instant::now() >= next_send {
            // Ask for page 0 first, then for every page still missing.
            let missing: Vec<u16> = if got.is_empty() { vec![0] } else { (0..got.len() as u16).filter(|p| got[*p as usize].is_none()).collect() };
            for p in missing {
                socket.send_to(&list_request(nonce, p), master).map_err(|e| e.to_string())?;
            }
            next_send = Instant::now() + Duration::from_millis(400);
        }
        if let Ok((n, from)) = socket.recv_from(&mut buf)
            && from.ip() == master.ip()
            && let Some((n_got, page, pages, servers)) = parse_list_reply(&buf[..n])
            && n_got == nonce
        {
            if got.is_empty() {
                got = vec![None; pages.clamp(1, 512) as usize];
                next_send = Instant::now();
            }
            if let Some(slot) = got.get_mut(page as usize) {
                *slot = Some(servers);
            }
            if got.iter().all(Option::is_some) {
                return Ok(got.into_iter().flatten().flatten().collect());
            }
        }
    }
    Err(format!("no complete answer from master {master}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_round_trip() {
        assert_eq!(parse_heartbeat(&heartbeat(28015)), Some(28015));
        assert_eq!(parse_heartbeat(&heartbeat(28015)[..20]), None, "short heartbeats are ignored");
        assert_eq!(parse_list_request(&list_request(7, 3)), Some((7, 3)));
        let addrs: Vec<SocketAddr> = vec!["1.2.3.4:28015".parse().unwrap(), "[2001:db8::1]:28015".parse().unwrap()];
        let r = list_reply(7, 0, 1, &addrs);
        assert_eq!(parse_list_reply(&r), Some((7, 0, 1, addrs)));
        assert_eq!(parse_list_reply(b"nonsense"), None);
    }

    #[test]
    fn replies_never_amplify_more_than_three_times() {
        let v6: Vec<SocketAddr> = (0..40).map(|i| format!("[2001:db8:ffff:ffff:ffff:ffff:ffff:{i:x}]:65535").parse().unwrap()).collect();
        let r = list_reply(u64::MAX, 9, 9, &v6);
        assert!(r.len() < REQUEST_LEN * 3, "reply is {} bytes", r.len());
        assert_eq!(parse_list_reply(&r).unwrap().3.len(), PAGE_SIZE);
    }
}
