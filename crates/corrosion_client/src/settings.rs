//! Persistent client settings (`client.toml`).
//!
//! Lookup order: `$XDG_CONFIG_HOME/corrosion/client.toml` (or
//! `~/.config/corrosion/client.toml`), then `config/client.toml` next to the
//! working directory, then built-in defaults. Saving always writes the user
//! file, atomically.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowModeSetting {
    #[default]
    Windowed,
    Borderless,
    Fullscreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Low, Quality::Medium, Quality::High, Quality::Ultra];

    pub fn label(self) -> &'static str {
        match self {
            Quality::Low => "Low",
            Quality::Medium => "Medium",
            Quality::High => "High",
            Quality::Ultra => "Ultra",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShadowQuality {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl ShadowQuality {
    pub const ALL: [ShadowQuality; 4] = [ShadowQuality::Off, ShadowQuality::Low, ShadowQuality::Medium, ShadowQuality::High];

    pub fn label(self) -> &'static str {
        match self {
            ShadowQuality::Off => "Off",
            ShadowQuality::Low => "Low",
            ShadowQuality::Medium => "Medium",
            ShadowQuality::High => "High",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    pub resolution: [u32; 2],
    pub window_mode: WindowModeSetting,
    pub vsync: bool,
    /// Frame rate cap; 0 disables the limiter.
    pub fps_limit: u32,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self { resolution: [1600, 900], window_mode: WindowModeSetting::Windowed, vsync: true, fps_limit: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsSettings {
    /// Overall preset: drives MSAA, vegetation density and LOD distances.
    pub quality: Quality,
    /// View distance in metres.
    pub render_distance: f32,
    pub shadows: ShadowQuality,
    pub fov_degrees: f32,
    pub head_bob: bool,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            quality: Quality::Medium,
            render_distance: 640.0,
            shadows: ShadowQuality::Medium,
            fov_degrees: 80.0,
            head_bob: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub master_volume: f32,
    pub effects_volume: f32,
    pub ambient_volume: f32,
    pub ui_volume: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self { master_volume: 0.8, effects_volume: 1.0, ambient_volume: 0.7, ui_volume: 0.8 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlSettings {
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    /// Action name -> key name (see `crate::keys`).
    pub keys: std::collections::BTreeMap<String, String>,
}

impl Default for ControlSettings {
    fn default() -> Self {
        Self {
            mouse_sensitivity: 1.0,
            invert_y: false,
            keys: crate::keys::Action::ALL.iter().map(|a| (a.id().to_string(), crate::keys::key_name(a.default_key()).to_string())).collect(),
        }
    }
}

/// Single-player world hosting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostingSettings {
    /// Listen on all interfaces so friends can join your single-player world.
    pub allow_friends: bool,
    /// UDP port to listen on when hosting.
    pub port: u16,
    /// Also share the world over Epic Online Services (join code, no port
    /// forwarding). Only works when the EOS SDK and credentials are present.
    pub eos: bool,
}

impl Default for HostingSettings {
    fn default() -> Self {
        Self { allow_friends: false, port: 28_015, eos: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerSettings {
    pub name: String,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self { name: "Survivor".into() }
    }
}

/// Server browser.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BrowserSettings {
    /// Master servers ("host:port") whose internet server lists are shown in the
    /// browser. Empty by default: CORROSION has no official master server.
    pub master_servers: Vec<String>,
}

/// All client-side settings.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ClientSettings {
    pub display: DisplaySettings,
    pub graphics: GraphicsSettings,
    pub audio: AudioSettings,
    pub controls: ControlSettings,
    pub player: PlayerSettings,
    pub hosting: HostingSettings,
    pub browser: BrowserSettings,
}

impl ClientSettings {
    pub fn user_config_dir() -> Option<PathBuf> {
        if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(x).join("corrosion"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("corrosion"))
    }

    pub fn user_path() -> Option<PathBuf> {
        Self::user_config_dir().map(|d| d.join("client.toml"))
    }

    /// Loads settings, falling back to the repository default file and then built-in defaults.
    pub fn load() -> Self {
        let candidates = [Self::user_path(), Some(PathBuf::from("config/client.toml"))];
        for path in candidates.into_iter().flatten() {
            match std::fs::read_to_string(&path) {
                Ok(text) => match toml::from_str::<ClientSettings>(&text) {
                    Ok(s) => {
                        info!("Loaded settings from {}", path.display());
                        return s.sanitized();
                    }
                    Err(e) => warn!("Ignoring invalid settings file {}: {e}", path.display()),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => warn!("Could not read {}: {e}", path.display()),
            }
        }
        Self::default()
    }

    /// Clamps values into supported ranges.
    pub fn sanitized(mut self) -> Self {
        let d = &mut self.display;
        d.resolution[0] = d.resolution[0].clamp(640, 7680);
        d.resolution[1] = d.resolution[1].clamp(360, 4320);
        if d.fps_limit != 0 {
            d.fps_limit = d.fps_limit.clamp(20, 1000);
        }
        let g = &mut self.graphics;
        g.render_distance = g.render_distance.clamp(192.0, 2048.0);
        g.fov_degrees = g.fov_degrees.clamp(60.0, 110.0);
        let a = &mut self.audio;
        for v in [&mut a.master_volume, &mut a.effects_volume, &mut a.ambient_volume, &mut a.ui_volume] {
            *v = v.clamp(0.0, 1.0);
        }
        self.controls.mouse_sensitivity = self.controls.mouse_sensitivity.clamp(0.05, 10.0);
        if self.hosting.port < 1024 {
            self.hosting.port = HostingSettings::default().port;
        }
        self.player.name = sanitize_name(&self.player.name);
        self
    }

    /// Writes the user settings file atomically (write to temp file, then rename).
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::user_path() else {
            return Err(std::io::Error::other("no HOME or XDG_CONFIG_HOME"));
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

/// Player names: printable, 1-24 characters.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).take(24).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { "Survivor".to_string() } else { trimmed.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_toml() {
        let mut s = ClientSettings::default();
        s.graphics.quality = Quality::Low;
        s.display.fps_limit = 60;
        s.player.name = "Rust Bucket".into();
        let text = toml::to_string_pretty(&s).unwrap();
        let back: ClientSettings = toml::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn partial_files_use_defaults() {
        let s: ClientSettings = toml::from_str("[graphics]\nquality = \"high\"\n").unwrap();
        assert_eq!(s.graphics.quality, Quality::High);
        assert_eq!(s.display, DisplaySettings::default());
    }

    #[test]
    fn sanitize_clamps_values() {
        let mut s = ClientSettings::default();
        s.graphics.render_distance = 1e9;
        s.controls.mouse_sensitivity = -3.0;
        s.player.name = "   ".into();
        let s = s.sanitized();
        assert_eq!(s.graphics.render_distance, 2048.0);
        assert_eq!(s.controls.mouse_sensitivity, 0.05);
        assert_eq!(s.player.name, "Survivor");
    }
}
