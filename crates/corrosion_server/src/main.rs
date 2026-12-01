//! `corrosion-server`: headless dedicated server.
//!
//! Usage:
//!   corrosion-server [--config path/to/server.toml] [--port N] [--seed N] [--save-dir DIR] [--eos]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use corrosion_server::ServerConfig;
use corrosion_server::state::ShutdownSignal;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("corrosion-server {}\n", env!("CARGO_PKG_VERSION"));
        println!("  --config <file>    server configuration (default: config/server.toml if present)");
        println!("  --port <port>      override UDP port");
        println!("  --seed <seed>      override world seed (new worlds only)");
        println!("  --save-dir <dir>   override save directory");
        println!("  --eos              also accept players over Epic Online Services (join code; needs the");
        println!("                     EOS SDK library and ~/.config/corrosion/eos.toml credentials)");
        println!("  stdin console      help, status, players, save, kick <client-id>, announce <message>, shutdown");
        return;
    }

    let config_path = arg("--config").map(PathBuf::from).or_else(|| {
        let default = PathBuf::from("config/server.toml");
        default.exists().then_some(default)
    });
    let mut config = match &config_path {
        Some(p) => match ServerConfig::load(p) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(2);
            }
        },
        None => ServerConfig::default(),
    };
    if let Some(p) = arg("--port").and_then(|v| v.parse().ok()) {
        config.port = p;
    }
    if let Some(s) = arg("--seed").and_then(|v| v.parse().ok()) {
        config.world_seed = s;
    }
    if let Some(d) = arg("--save-dir") {
        config.save_dir = PathBuf::from(d);
    }
    let config = config.sanitized();

    // SIGINT / SIGTERM trigger a graceful save-and-exit.
    let flag = Arc::new(AtomicBool::new(false));
    let handler_flag = Arc::clone(&flag);
    if let Err(e) = ctrlc::set_handler(move || {
        if handler_flag.swap(true, Ordering::Relaxed) {
            eprintln!("forced exit");
            std::process::exit(130);
        }
        eprintln!("shutdown requested; saving...");
    }) {
        eprintln!("warning: cannot install signal handler: {e}");
    }

    if args.iter().any(|a| a == "--eos") {
        share_over_eos(&config);
    }

    if let Err(e) = corrosion_server::run_dedicated(config, ShutdownSignal(flag)) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// Starts the EOS bridge towards this server's UDP port and prints the join code.
fn share_over_eos(config: &ServerConfig) {
    let game = std::net::SocketAddr::from(([127, 0, 0, 1], config.port));
    if let Err(e) = corrosion_eos::start(&config.name).and_then(|()| corrosion_eos::host(game)) {
        eprintln!("warning: not sharing over EOS: {e}");
        return;
    }
    std::thread::spawn(|| {
        for _ in 0..600 {
            match corrosion_eos::status().login {
                corrosion_eos::LoginState::Ready { code } => {
                    println!("EOS join code: {}", corrosion_eos::pretty_join_code(&code));
                    return;
                }
                corrosion_eos::LoginState::Failed(e) => {
                    eprintln!("warning: EOS login failed: {e}");
                    return;
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
        eprintln!("warning: EOS login timed out");
    });
}
