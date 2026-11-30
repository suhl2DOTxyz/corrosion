//! Optional Epic Online Services (EOS) support for CORROSION.
//!
//! EOS gives players free NAT traversal with relay fallback, so friends can
//! join a hosted world without port forwarding. CORROSION uses it as a plain
//! tunnel: a background thread logs in with an anonymous device ID and
//! forwards the game's normal UDP (netcode) datagrams over EOS P2P. The game
//! protocol, authentication and server are unchanged.
//!
//! The proprietary SDK is never linked at build time: `libEOSSDK-Linux-Shipping.so`
//! is loaded at runtime if present (see `ffi::library_candidates`), so the
//! default build is pure free software and needs no Epic account. EOS turns on
//! only when both the library and credentials are available.
//!
//! Credentials (from the Epic Developer Portal) are read from, in order:
//! `CORROSION_EOS_*` environment variables, `~/.config/corrosion/eos.toml`,
//! and values baked in at build time via the same environment variables.
//! They must never be committed to the repository.

mod ffi;
pub mod frag;
mod service;

use std::net::SocketAddr;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
pub use service::{LoginState, SessionState, Status};

/// Product credentials from the Epic Developer Portal.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Credentials {
    pub product_id: String,
    pub sandbox_id: String,
    pub deployment_id: String,
    pub client_id: String,
    pub client_secret: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the secret.
        f.debug_struct("Credentials")
            .field("product_id", &self.product_id)
            .field("sandbox_id", &self.sandbox_id)
            .field("deployment_id", &self.deployment_id)
            .field("client_id", &self.client_id)
            .field("client_secret", &if self.client_secret.is_empty() { "<missing>" } else { "<redacted>" })
            .finish()
    }
}

const FIELDS: [(&str, &str); 5] = [
    ("product_id", "CORROSION_EOS_PRODUCT_ID"),
    ("sandbox_id", "CORROSION_EOS_SANDBOX_ID"),
    ("deployment_id", "CORROSION_EOS_DEPLOYMENT_ID"),
    ("client_id", "CORROSION_EOS_CLIENT_ID"),
    ("client_secret", "CORROSION_EOS_CLIENT_SECRET"),
];

impl Credentials {
    fn field_mut(&mut self, name: &str) -> &mut String {
        match name {
            "product_id" => &mut self.product_id,
            "sandbox_id" => &mut self.sandbox_id,
            "deployment_id" => &mut self.deployment_id,
            "client_id" => &mut self.client_id,
            _ => &mut self.client_secret,
        }
    }

    /// Names of the fields that are still empty.
    pub fn missing(&self) -> Vec<&'static str> {
        let mut c = self.clone();
        FIELDS.iter().filter(|(name, _)| c.field_mut(name).trim().is_empty()).map(|(name, _)| *name).collect()
    }

    /// `~/.config/corrosion/eos.toml` (or under `$XDG_CONFIG_HOME`).
    pub fn config_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("corrosion").join("eos.toml"))
    }

    /// Loads credentials: environment, then the config file, then build-time values.
    pub fn load() -> Result<Credentials, String> {
        let mut c = match Self::config_path() {
            Some(p) if p.is_file() => {
                let text = std::fs::read_to_string(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
                toml::from_str(&text).map_err(|e| format!("bad {}: {e}", p.display()))?
            }
            _ => Credentials::default(),
        };
        let built_in = [
            option_env!("CORROSION_EOS_PRODUCT_ID"),
            option_env!("CORROSION_EOS_SANDBOX_ID"),
            option_env!("CORROSION_EOS_DEPLOYMENT_ID"),
            option_env!("CORROSION_EOS_CLIENT_ID"),
            option_env!("CORROSION_EOS_CLIENT_SECRET"),
        ];
        for ((name, var), baked) in FIELDS.iter().zip(built_in) {
            if let Ok(v) = std::env::var(var)
                && !v.trim().is_empty()
            {
                *c.field_mut(name) = v.trim().to_string();
            } else if c.field_mut(name).trim().is_empty()
                && let Some(b) = baked
            {
                *c.field_mut(name) = b.trim().to_string();
            }
        }
        let missing = c.missing();
        if missing.is_empty() {
            Ok(c)
        } else {
            let path = Self::config_path().map(|p| p.display().to_string()).unwrap_or_else(|| "~/.config/corrosion/eos.toml".into());
            Err(format!("EOS credentials missing ({}); put them in {path}", missing.join(", ")))
        }
    }
}

/// Template for the credentials file (written by `--eos-setup`).
pub const CREDENTIALS_TEMPLATE: &str = r#"# Epic Online Services credentials for CORROSION.
# Developer Portal (dev.epicgames.com/portal) -> your product -> Product Settings:
#   product_id / sandbox_id / deployment_id: "SDK Download & Credentials" page
#   client_id / client_secret: "Clients" tab (client policy must allow Connect and P2P)
# Keep this file private: never commit it.
product_id = ""
sandbox_id = ""
deployment_id = ""
client_id = ""
client_secret = ""
"#;

/// Where EOS keeps its cache (`~/.cache/corrosion/eos`).
pub fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("corrosion")
        .join("eos")
}

/// Accepts a join code (an EOS Product User ID: 32 hex characters), optionally
/// prefixed with `eos:` and with spaces or dashes for readability.
pub fn parse_join_code(input: &str) -> Option<String> {
    let s = input.trim();
    let s = s.strip_prefix("eos:").or_else(|| s.strip_prefix("EOS:")).unwrap_or(s);
    let code: String = s.chars().filter(|c| !matches!(c, ' ' | '-')).collect::<String>().to_ascii_lowercase();
    (code.len() == 32 && code.chars().all(|c| c.is_ascii_hexdigit())).then_some(code)
}

/// Formats a join code in groups of four for reading aloud.
pub fn pretty_join_code(code: &str) -> String {
    code.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).to_uppercase()).collect::<Vec<_>>().join("-")
}

/// Why EOS cannot be used right now, or `Ok` if it can be started.
pub fn check_available() -> Result<Credentials, String> {
    let creds = Credentials::load()?;
    if !ffi::library_candidates().iter().any(|p| p.is_file()) {
        return Err(format!("EOS SDK library {} not found next to the game", ffi::library_name()));
    }
    Ok(creds)
}

/// Starts the EOS service thread and logs in (once per process).
pub fn start(display_name: &str) -> Result<(), String> {
    let creds = check_available()?;
    service::start(creds, display_name, cache_dir())
}

/// Current login and session state.
pub fn status() -> Status {
    service::status()
}

/// Shares a local game server (UDP `game`) with players who join by code.
pub fn host(game: SocketAddr) -> Result<(), String> {
    service::command_host(game)
}

/// Connects to a host by join code; returns the local UDP address the game
/// client should connect to.
pub fn join(code: &str) -> Result<SocketAddr, String> {
    let code = parse_join_code(code).ok_or("not a valid join code")?;
    service::command_join(code)
}

/// Ends hosting or joining (EOS stays logged in for later sessions).
pub fn stop_session() {
    service::command_stop();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_codes_parse_leniently() {
        let code = "0123456789abcdef0123456789abcdef";
        assert_eq!(parse_join_code(code).as_deref(), Some(code));
        assert_eq!(parse_join_code(&format!("eos:{}", code.to_uppercase())).as_deref(), Some(code));
        assert_eq!(parse_join_code(&pretty_join_code(code)).as_deref(), Some(code));
        assert_eq!(parse_join_code("127.0.0.1:28015"), None);
        assert_eq!(parse_join_code("0123"), None);
        assert_eq!(pretty_join_code("0123456789abcdef"), "0123-4567-89AB-CDEF");
    }

    #[test]
    fn credentials_report_missing_fields_and_hide_the_secret() {
        let c = Credentials { product_id: "p".into(), client_secret: "s3cr3t".into(), ..Default::default() };
        assert_eq!(c.missing(), vec!["sandbox_id", "deployment_id", "client_id"]);
        let shown = format!("{c:?}");
        assert!(!shown.contains("s3cr3t") && shown.contains("<redacted>"));
        let parsed: Credentials = toml::from_str(CREDENTIALS_TEMPLATE).unwrap();
        assert_eq!(parsed.missing().len(), 5);
    }
}
