//! `corrosion-master`: the public server list (see `corrosion_server::master`).
//!
//!   corrosion-master [--bind 0.0.0.0:28100]

use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;

fn main() {
    let mut bind: SocketAddr = ([0, 0, 0, 0], corrosion_network::master::DEFAULT_MASTER_PORT).into();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bind" => match args.next().and_then(|v| v.parse().ok()) {
                Some(v) => bind = v,
                None => fail("--bind needs an address like 0.0.0.0:28100"),
            },
            "--help" | "-h" => {
                println!("corrosion-master [--bind ADDRESS:PORT]   (default 0.0.0.0:28100)");
                println!("Keeps the internet server list. Servers announce themselves with");
                println!("master_servers = [\"this-host:28100\"] in server.toml; players add the same");
                println!("address to [browser] master_servers in client.toml.");
                return;
            }
            other => fail(&format!("unknown argument {other} (try --help)")),
        }
    }
    let mut master = match corrosion_server::master::Master::bind(bind) {
        Ok(m) => m,
        Err(e) => fail(&format!("cannot bind {bind}: {e}")),
    };
    // The master keeps no state worth saving: Ctrl+C simply ends the process.
    let stop = AtomicBool::new(false);
    println!("CORROSION master server listening on udp://{}", master.local_addr());
    master.run(&stop);
}

fn fail(msg: &str) -> ! {
    eprintln!("corrosion-master: {msg}");
    std::process::exit(2);
}
