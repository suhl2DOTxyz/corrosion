//! Joins a server by EOS join code with a real netcode game client (no
//! window) and waits for the server's Welcome: proves the whole EOS path.
//!
//!   corrosion-server --eos                       # prints "EOS join code: ..."
//!   HOME=/tmp/other cargo run -p corrosion_server --example eos_join_check -- <code>
//! (A different HOME gives the joiner its own EOS device identity.)
use std::net::UdpSocket;
use std::time::{Duration, Instant, SystemTime};

use bevy_renet::netcode::{ClientAuthentication, NetcodeClientTransport};
use bevy_renet::renet::RenetClient;
use corrosion_network::*;

fn main() {
    let code = std::env::args().nth(1).expect("usage: eos_join_check <join code>");
    corrosion_eos::start("join-check").expect("EOS available");
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        match corrosion_eos::status().login {
            corrosion_eos::LoginState::Ready { code } => {
                println!("logged in as {}", corrosion_eos::pretty_join_code(&code));
                break;
            }
            corrosion_eos::LoginState::Failed(e) => panic!("EOS login failed: {e}"),
            _ if Instant::now() > until => panic!("EOS login timed out"),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let local = corrosion_eos::join(&code).expect("join");
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
    let req = ConnectRequest { protocol_version: PROTOCOL_VERSION, name: "EOS Tester".into(), identity: [0xE5; 16] };
    let auth = ClientAuthentication::Unsecure {
        protocol_id: PROTOCOL_ID,
        client_id: now.as_nanos() as u64,
        server_addr: local,
        user_data: Some(req.to_user_data()),
    };
    let mut transport = NetcodeClientTransport::new(now, auth, socket).unwrap();
    let mut client = RenetClient::new(connection_config());
    let start = Instant::now();
    let mut last = Instant::now();
    let mut got = (None, false, false);
    while start.elapsed() < Duration::from_secs(40) {
        let dt = last.elapsed();
        last = Instant::now();
        client.update(dt);
        if transport.update(dt, &mut client).is_err() {
            break;
        }
        for ch in [Channel::Reliable, Channel::Unreliable, Channel::Bulk] {
            while let Some(bytes) = client.receive_message(ch) {
                match decode::<ServerMessage>(&bytes) {
                    Ok(ServerMessage::Welcome(w)) => got.0 = Some(w.server_name.clone()),
                    Ok(ServerMessage::WorldState { .. }) => got.1 = true,
                    Ok(ServerMessage::Snapshot { .. }) => got.2 = true,
                    _ => {}
                }
            }
        }
        transport.send_packets(&mut client).ok();
        if got.0.is_some() && got.1 && got.2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    match got {
        (Some(name), true, true) => {
            println!("JOINED '{name}' over EOS in {:.1}s: welcome, world state and snapshots received", start.elapsed().as_secs_f32());
            transport.disconnect();
        }
        other => {
            println!("FAILED: welcome {:?}, world state {}, snapshots {}", other.0, other.1, other.2);
            std::process::exit(1);
        }
    }
}
