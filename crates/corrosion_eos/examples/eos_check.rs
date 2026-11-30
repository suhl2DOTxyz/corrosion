//! Checks that EOS works on this machine: loads the SDK, logs in with this
//! device and prints the join code.
//!
//!   cargo run -p corrosion_eos --example eos_check
//!   cargo run -p corrosion_eos --example eos_check -- --dummy   # fake credentials: tests the SDK plumbing only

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

fn main() {
    let _ = log::set_logger(&Stderr).map(|()| log::set_max_level(log::LevelFilter::Info));
    if std::env::args().any(|a| a == "--dummy") {
        for (var, value) in [
            ("CORROSION_EOS_PRODUCT_ID", "00000000000000000000000000000000"),
            ("CORROSION_EOS_SANDBOX_ID", "00000000000000000000000000000000"),
            ("CORROSION_EOS_DEPLOYMENT_ID", "00000000000000000000000000000000"),
            ("CORROSION_EOS_CLIENT_ID", "xyza0000000000000000000000000000"),
            ("CORROSION_EOS_CLIENT_SECRET", "dummy-secret-for-plumbing-test"),
        ] {
            // SAFETY: single-threaded at this point; no other thread reads the environment.
            unsafe { std::env::set_var(var, value) };
        }
    }
    match corrosion_eos::check_available() {
        Ok(c) => eprintln!("credentials: {c:?}"),
        Err(e) => {
            eprintln!("EOS unavailable: {e}");
            std::process::exit(2);
        }
    }
    if let Err(e) = corrosion_eos::start("eos_check") {
        eprintln!("could not start EOS: {e}");
        std::process::exit(1);
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(45);
    while std::time::Instant::now() < until {
        match corrosion_eos::status().login {
            corrosion_eos::LoginState::Ready { code } => {
                println!("EOS OK - join code {}", corrosion_eos::pretty_join_code(&code));
                return;
            }
            corrosion_eos::LoginState::Failed(e) => {
                println!("EOS login failed: {e}");
                std::process::exit(1);
            }
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    println!("EOS login timed out");
    std::process::exit(1);
}
