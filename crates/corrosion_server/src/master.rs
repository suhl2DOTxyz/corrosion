//! The master server (`corrosion-master`): keeps the public list of internet
//! servers (see `corrosion_network::master` for the protocol).
//!
//! A heartbeat only gets a server listed after the master has queried the
//! server's info port and received a matching answer from the same IP.
//! Verification queries are limited per IP and all replies are rate-limited.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use corrosion_network::master::{LISTING_SECS, PAGE_SIZE, list_reply, parse_heartbeat, parse_list_request};
use corrosion_network::query::{parse_response, query_addr, request};

/// Packets answered per second, in total (abuse protection).
const MAX_REPLIES_PER_SEC: f32 = 500.0;
/// Each IP may trigger at most `VERIFY_PER_WINDOW` verification queries per window
/// (several servers can share one host; spoofed heartbeats cannot flood anyone).
const VERIFY_WINDOW: Duration = Duration::from_secs(10);
const VERIFY_PER_WINDOW: u32 = 4;

pub struct Master {
    socket: UdpSocket,
    /// Listed game addresses and when their listing expires.
    servers: HashMap<SocketAddr, Instant>,
    /// Verification queries in flight: nonce -> (game address, sent at).
    pending: HashMap<u64, (SocketAddr, Instant)>,
    /// Verification queries per IP in the current window: (window start, count).
    verifies: HashMap<IpAddr, (Instant, u32)>,
    budget: f32,
    last_tick: Instant,
    nonce: u64,
}

impl Master {
    pub fn bind(addr: SocketAddr) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        Ok(Self {
            socket,
            servers: HashMap::new(),
            pending: HashMap::new(),
            verifies: HashMap::new(),
            budget: MAX_REPLIES_PER_SEC,
            last_tick: Instant::now(),
            nonce: Instant::now().elapsed().as_nanos() as u64 ^ 0x6D61_7374,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.socket.local_addr().expect("bound socket has an address")
    }

    /// Currently listed servers, in a stable order.
    pub fn listed(&self) -> Vec<SocketAddr> {
        let mut v: Vec<SocketAddr> = self.servers.keys().copied().collect();
        v.sort();
        v
    }

    /// Handles packets for up to `max_wait` and expires old entries.
    pub fn poll(&mut self, max_wait: Duration) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        self.budget = (self.budget + dt * MAX_REPLIES_PER_SEC).min(MAX_REPLIES_PER_SEC);
        self.servers.retain(|_, until| *until > now);
        self.pending.retain(|_, (_, sent)| sent.elapsed() < Duration::from_secs(5));
        self.verifies.retain(|_, (start, _)| start.elapsed() < VERIFY_WINDOW);

        let deadline = now + max_wait;
        let mut buf = [0u8; 1500];
        while Instant::now() < deadline {
            let Ok((n, from)) = self.socket.recv_from(&mut buf) else { break };
            self.handle(&buf[..n], from);
        }
    }

    fn handle(&mut self, packet: &[u8], from: SocketAddr) {
        if let Some(port) = parse_heartbeat(packet) {
            let game = SocketAddr::new(from.ip(), port);
            let (_, count) = self.verifies.entry(from.ip()).or_insert((Instant::now(), 0));
            if *count >= VERIFY_PER_WINDOW || self.budget < 1.0 {
                return;
            }
            *count += 1;
            self.budget -= 1.0;
            self.nonce = self.nonce.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            self.pending.insert(self.nonce, (game, Instant::now()));
            let _ = self.socket.send_to(&request(self.nonce), query_addr(game));
        } else if let Some((nonce, _info)) = parse_response(packet) {
            // The server answered our verification query from its own IP: list it.
            if let Some((game, _)) = self.pending.remove(&nonce)
                && game.ip() == from.ip()
            {
                self.servers.insert(game, Instant::now() + Duration::from_secs(LISTING_SECS));
            }
        } else if let Some((nonce, page)) = parse_list_request(packet) {
            if self.budget < 1.0 {
                return;
            }
            self.budget -= 1.0;
            let all = self.listed();
            let pages = all.len().div_ceil(PAGE_SIZE).max(1);
            let start = (page as usize * PAGE_SIZE).min(all.len());
            let end = (start + PAGE_SIZE).min(all.len());
            let _ = self.socket.send_to(&list_reply(nonce, page, pages as u16, &all[start..end]), from);
        }
    }

    /// Serves forever (until `stop` is set).
    pub fn run(&mut self, stop: &std::sync::atomic::AtomicBool) {
        let mut last_report = Instant::now();
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            self.poll(Duration::from_millis(250));
            if last_report.elapsed() > Duration::from_secs(600) {
                last_report = Instant::now();
                println!("{} servers listed", self.servers.len());
            }
        }
    }
}
