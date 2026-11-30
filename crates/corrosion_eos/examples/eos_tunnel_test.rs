//! End-to-end EOS P2P test between two processes on one or two machines.
//!
//!   XDG_CACHE_HOME=/tmp/a cargo run -p corrosion_eos --example eos_tunnel_test -- host
//!   XDG_CACHE_HOME=/tmp/b cargo run -p corrosion_eos --example eos_tunnel_test -- join <code>
//!
//! The host echoes every datagram; the joiner sends small and large
//! (fragmented) datagrams through the tunnel and checks the echoes.
use std::net::UdpSocket;
use std::time::{Duration, Instant};

struct Stderr;
impl log::Log for Stderr {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{}] {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

fn wait_ready() -> String {
    let until = Instant::now() + Duration::from_secs(45);
    while Instant::now() < until {
        match corrosion_eos::status().login {
            corrosion_eos::LoginState::Ready { code } => return code,
            corrosion_eos::LoginState::Failed(e) => panic!("login failed: {e}"),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    panic!("login timed out");
}

fn main() {
    let _ = log::set_logger(&Stderr).map(|()| log::set_max_level(log::LevelFilter::Info));
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("host") => {
            let echo = UdpSocket::bind("127.0.0.1:0").unwrap();
            let echo_addr = echo.local_addr().unwrap();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok((n, from)) = echo.recv_from(&mut buf) {
                    let _ = echo.send_to(&buf[..n], from);
                }
            });
            corrosion_eos::start("tunnel-host").unwrap();
            let code = wait_ready();
            corrosion_eos::host(echo_addr).unwrap();
            println!("HOST_CODE {code}");
            std::thread::sleep(Duration::from_secs(90));
        }
        Some("join") => {
            let code = args.get(2).expect("join code");
            corrosion_eos::start("tunnel-joiner").unwrap();
            let mine = wait_ready();
            println!("joiner id {}", corrosion_eos::pretty_join_code(&mine));
            if corrosion_eos::parse_join_code(code).as_deref() == Some(mine.as_str()) {
                eprintln!("joiner has the same EOS identity as the host; run it as another user (e.g. HOME=/tmp/other)");
                std::process::exit(2);
            }
            let local = corrosion_eos::join(code).unwrap();
            let s = UdpSocket::bind("127.0.0.1:0").unwrap();
            s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
            // Paced sends (20/s); echoes are matched by sequence number.
            let mut outstanding: std::collections::HashMap<u32, (Instant, Vec<u8>)> = std::collections::HashMap::new();
            let (mut sent, mut echoed, mut big_ok) = (0u32, 0, 0);
            let mut rtts = Vec::new();
            let start = Instant::now();
            let mut next_send = Instant::now();
            let mut buf = [0u8; 4096];
            while start.elapsed() < Duration::from_secs(40) && echoed < 60 {
                if Instant::now() >= next_send && sent < 400 {
                    let len = if sent % 3 == 2 { 1300 } else { 120 };
                    let mut msg = vec![(sent % 251) as u8; len];
                    msg[..4].copy_from_slice(&sent.to_le_bytes());
                    s.send_to(&msg, local).unwrap();
                    outstanding.insert(sent, (Instant::now(), msg));
                    sent += 1;
                    next_send = Instant::now() + Duration::from_millis(50);
                }
                if let Ok(n) = s.recv(&mut buf)
                    && n >= 4
                {
                    let seq = u32::from_le_bytes(buf[..4].try_into().unwrap());
                    if let Some((t, msg)) = outstanding.remove(&seq)
                        && buf[..n] == msg[..]
                    {
                        echoed += 1;
                        rtts.push(t.elapsed().as_millis());
                        if n > 1170 {
                            big_ok += 1;
                        }
                    }
                }
            }
            rtts.sort();
            let med = rtts.get(rtts.len() / 2).copied().unwrap_or(0);
            println!("RESULT sent {sent}, echoed {echoed}, fragmented echoed {big_ok}, median rtt {med} ms, status {:?}", corrosion_eos::status().session);
            std::process::exit(if echoed >= 10 && big_ok > 0 { 0 } else { 1 });
        }
        _ => eprintln!("usage: eos_tunnel_test host | join <code>"),
    }
}
