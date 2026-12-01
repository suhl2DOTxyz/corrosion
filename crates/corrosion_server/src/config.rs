//! Server configuration (`server.toml`).

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub name: String,
    pub motd: String,
    /// Address to bind; `0.0.0.0` accepts connections on all interfaces.
    pub bind_address: IpAddr,
    pub port: u16,
    pub max_players: usize,
    pub world_seed: u64,
    /// Edge length of the square map in metres (1024 - 8192).
    pub world_size: f32,
    pub save_dir: PathBuf,
    /// Simulation ticks per second.
    pub tick_rate: u16,
    /// Seconds between automatic saves (0 disables autosave).
    pub autosave_secs: u32,
    /// Real seconds per in-game day.
    pub day_length_secs: f32,
    /// Allow players to damage each other.
    pub pvp: bool,
    /// Multiplier on gathered resource amounts.
    pub gather_rate: f32,
    /// Optional directory with items.ron / recipes.ron overrides (modding).
    pub data_dir: Option<PathBuf>,
    /// Enables /tp, /give, /time and /heal chat commands for everyone.
    /// Intended for single player and private test servers.
    pub allow_cheats: bool,
    /// Master servers ("host:port") to announce this server to, so it appears in
    /// the internet server list. Empty (the default) keeps the server unlisted.
    pub master_servers: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            name: "CORROSION Server".into(),
            motd: "Welcome. Trust no one.".into(),
            bind_address: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: corrosion_network::DEFAULT_PORT,
            max_players: 32,
            world_seed: 1337,
            world_size: 2048.0,
            save_dir: PathBuf::from("server_saves/default"),
            tick_rate: 30,
            autosave_secs: 300,
            day_length_secs: 45.0 * 60.0,
            pvp: true,
            gather_rate: 1.0,
            data_dir: None,
            allow_cheats: false,
            master_servers: Vec::new(),
        }
    }
}

impl ServerConfig {
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let cfg: ServerConfig = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(cfg.sanitized())
    }

    pub fn sanitized(mut self) -> Self {
        self.max_players = self.max_players.clamp(1, 256);
        self.world_size = (self.world_size.clamp(1024.0, 8192.0) / 64.0).round() * 64.0;
        self.tick_rate = self.tick_rate.clamp(10, 60);
        self.day_length_secs = self.day_length_secs.clamp(60.0, 24.0 * 3600.0);
        self.gather_rate = self.gather_rate.clamp(0.1, 100.0);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_config_uses_defaults_and_is_sanitized() {
        let cfg: ServerConfig = toml::from_str("name = \"Test\"\nport = 30000\nworld_size = 100.0\n").unwrap();
        let cfg = cfg.sanitized();
        assert_eq!(cfg.name, "Test");
        assert_eq!(cfg.port, 30000);
        assert_eq!(cfg.world_size, 1024.0);
        assert_eq!(cfg.tick_rate, 30);
    }
}
