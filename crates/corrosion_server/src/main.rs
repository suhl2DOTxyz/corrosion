//! `corrosion-server`: headless dedicated server.
//!
//! Usage:
//!   corrosion-server [--config path/to/server.toml] [--port N] [--seed N] [--save-dir DIR]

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

    if let Err(e) = corrosion_server::run_dedicated(config, ShutdownSignal(flag)) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
