//! Weather shared by the server (authoritative state, temperature, wetness)
//! and the client (sky, clouds, rain, fog, wind and wet surfaces).
//!
//! Natural weather is a pure function of the world seed, the world's age and
//! the hour, so it survives restarts without being saved and every server
//! with the same world produces the same fronts. Admins can override it.

use corrosion_shared::math::smoothstep;
use corrosion_shared::rng::hash_coords;
use corrosion_world::Biome;
use serde::{Deserialize, Serialize};

/// Real seconds between independent weather "cells" (a front lasts roughly this long).
pub const FRONT_SECONDS: f64 = 900.0;

/// Current weather conditions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weather {
    /// 0..1 sky coverage.
    pub clouds: f32,
    /// 0..1 precipitation intensity (rain, or snow in cold places).
    pub rain: f32,
    /// 0..1 ground fog density.
    pub fog: f32,
    /// Wind speed in metres per second.
    pub wind: f32,
    /// Direction the wind blows towards, in radians (0 = +X, π/2 = +Z).
    pub wind_dir: f32,
    /// 0..1 thunderstorm activity (lightning frequency).
    pub storm: f32,
}

impl Default for Weather {
    fn default() -> Self {
        WeatherPreset::Clear.weather()
    }
}

/// Named weather for admin commands and tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeatherPreset {
    Clear,
    Cloudy,
    Overcast,
    Rain,
    Storm,
    Fog,
}

impl WeatherPreset {
    pub const ALL: [WeatherPreset; 6] = [Self::Clear, Self::Cloudy, Self::Overcast, Self::Rain, Self::Storm, Self::Fog];

    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Cloudy => "cloudy",
            Self::Overcast => "overcast",
            Self::Rain => "rain",
            Self::Storm => "storm",
            Self::Fog => "fog",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(s.trim()))
    }

    pub fn weather(self) -> Weather {
        let w = |clouds, rain, fog, wind, storm| Weather { clouds, rain, fog, wind, wind_dir: 0.6, storm };
        match self {
            Self::Clear => w(0.05, 0.0, 0.0, 2.5, 0.0),
            Self::Cloudy => w(0.5, 0.0, 0.0, 4.5, 0.0),
            Self::Overcast => w(0.9, 0.0, 0.05, 6.0, 0.0),
            Self::Rain => w(0.95, 0.7, 0.1, 7.0, 0.0),
            Self::Storm => w(1.0, 1.0, 0.15, 13.0, 1.0),
            Self::Fog => w(0.55, 0.0, 1.0, 0.8, 0.0),
        }
    }
}

impl Weather {
    /// Linear blend towards `other` (wind direction along the shortest arc).
    pub fn lerp(&self, other: &Weather, t: f32) -> Weather {
        let t = t.clamp(0.0, 1.0);
        let l = |a: f32, b: f32| a + (b - a) * t;
        let tau = std::f32::consts::TAU;
        let mut d = (other.wind_dir - self.wind_dir).rem_euclid(tau);
        if d > std::f32::consts::PI {
            d -= tau;
        }
        Weather {
            clouds: l(self.clouds, other.clouds),
            rain: l(self.rain, other.rain),
            fog: l(self.fog, other.fog),
            wind: l(self.wind, other.wind),
            wind_dir: (self.wind_dir + d * t).rem_euclid(tau),
            storm: l(self.storm, other.storm),
        }
    }

    /// Moves smoothly towards `target`; `seconds` is the time constant.
    pub fn approach(&mut self, target: &Weather, dt: f32, seconds: f32) {
        *self = self.lerp(target, 1.0 - (-dt / seconds.max(1e-3)).exp());
    }

    /// Human-readable summary.
    pub fn describe(&self) -> &'static str {
        if self.storm > 0.5 {
            "Thunderstorm"
        } else if self.rain > 0.15 {
            "Rain"
        } else if self.fog > 0.5 {
            "Fog"
        } else if self.clouds > 0.75 {
            "Overcast"
        } else if self.clouds > 0.35 {
            "Cloudy"
        } else {
            "Clear"
        }
    }

    /// Degrees Celsius by which clouds, rain and wind cool the air.
    pub fn cooling_c(&self) -> f32 {
        self.clouds * 2.0 + self.rain * 4.0 + (self.wind - 4.0).max(0.0) * 0.25
    }

    /// Wind as a horizontal vector (x, z) in metres per second.
    pub fn wind_vector(&self) -> (f32, f32) {
        (self.wind_dir.cos() * self.wind, self.wind_dir.sin() * self.wind)
    }
}

/// What falls from the sky at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precipitation {
    None,
    Rain,
    Snow,
}

/// Height above which precipitation falls as snow (matches the terrain snow line).
pub const SNOW_LINE: f32 = 105.0;

pub fn precipitation(biome: Biome, height: f32) -> Precipitation {
    match biome {
        Biome::Desert => Precipitation::None,
        Biome::Snow | Biome::Tundra => Precipitation::Snow,
        _ if height > SNOW_LINE => Precipitation::Snow,
        _ => Precipitation::Rain,
    }
}

/// How hard rain soaks a player (0..1): none in deserts or under a roof,
/// less from snow.
pub fn rain_exposure(w: &Weather, biome: Biome, height: f32, sheltered: bool) -> f32 {
    if sheltered {
        return 0.0;
    }
    match precipitation(biome, height) {
        Precipitation::None => 0.0,
        Precipitation::Rain => w.rain,
        Precipitation::Snow => w.rain * 0.3,
    }
}

fn value_noise(seed: u64, channel: i32, t: f64) -> f32 {
    let i = t.floor();
    let f = (t - i) as f32;
    let h = |k: f64| (hash_coords(seed, k as i32, channel, 0x57EA) >> 40) as f32 / (1u64 << 24) as f32;
    let (a, b) = (h(i), h(i + 1.0));
    let s = f * f * (3.0 - 2.0 * f);
    a + (b - a) * s
}

fn fbm(seed: u64, channel: i32, t: f64) -> f32 {
    0.6 * value_noise(seed, channel, t) + 0.3 * value_noise(seed, channel + 100, t * 2.17 + 13.1) + 0.1 * value_noise(seed, channel + 200, t * 4.9 + 71.3)
}

/// The weather nature would produce at `world_time` seconds and in-game hour `hours`.
pub fn natural(seed: u64, world_time: f64, hours: f32) -> Weather {
    let t = world_time.max(0.0) / FRONT_SECONDS;
    let wet = fbm(seed, 1, t);
    let fog_n = fbm(seed, 2, t * 1.3);
    let wind_n = fbm(seed, 3, t * 0.8);
    let dir_n = fbm(seed, 4, t * 0.25);
    let clouds = smoothstep(0.38, 0.62, wet);
    let rain = smoothstep(0.58, 0.72, wet);
    let storm = smoothstep(0.7, 0.8, wet);
    // Fog likes calm, damp mornings and lifts during the day.
    let morning = 1.0 - smoothstep(1.5, 4.5, (hours - 6.5).abs());
    let fog = smoothstep(0.6, 0.75, fog_n) * (0.3 + 0.7 * morning) * (1.0 - storm);
    let wind = 1.5 + wind_n * 6.0 + rain * 4.0 + storm * 6.0;
    Weather { clouds, rain, fog, wind, wind_dir: dir_n * std::f32::consts::TAU * 2.0, storm }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_weather_is_deterministic_and_varied() {
        let a = natural(7, 12_345.0, 9.0);
        assert_eq!(a, natural(7, 12_345.0, 9.0));
        assert_ne!(a, natural(8, 12_345.0, 9.0));
        // Sample a long stretch of time and check the climate is plausible.
        let n = 20_000;
        let (mut clear, mut raining, mut storm, mut foggy) = (0, 0, 0, 0);
        for i in 0..n {
            let t = i as f64 * 97.0;
            let w = natural(42, t, (i % 24) as f32);
            assert!((0.0..=1.0).contains(&w.clouds) && (0.0..=1.0).contains(&w.rain) && (0.0..=1.0).contains(&w.fog));
            assert!(w.wind >= 1.0 && w.wind < 25.0);
            clear += (w.clouds < 0.3) as u32;
            raining += (w.rain > 0.5) as u32;
            storm += (w.storm > 0.5) as u32;
            foggy += (w.fog > 0.5) as u32;
        }
        let pct = |c: u32| c as f32 / n as f32 * 100.0;
        let (clear, raining, storm, foggy) = (pct(clear), pct(raining), pct(storm), pct(foggy));
        assert!((30.0..75.0).contains(&clear), "clear {clear}%");
        assert!((5.0..25.0).contains(&raining), "raining {raining}%");
        assert!((0.5..8.0).contains(&storm), "storms {storm}%");
        assert!((2.0..20.0).contains(&foggy), "fog {foggy}%");
    }

    #[test]
    fn weather_changes_gradually() {
        let mut max_step = 0.0f32;
        let mut prev = natural(3, 0.0, 12.0);
        for i in 1..5_000 {
            let w = natural(3, i as f64 * 10.0, 12.0);
            max_step = max_step.max((w.rain - prev.rain).abs()).max((w.clouds - prev.clouds).abs());
            prev = w;
        }
        // Rain may start within a minute or two, but ten seconds never flips the
        // sky (the server smooths further with a ~30 s time constant).
        assert!(max_step < 0.2, "weather jumped by {max_step} in 10 s");
    }

    #[test]
    fn approach_converges_and_wind_turns_the_short_way() {
        let mut w = WeatherPreset::Clear.weather();
        let target = WeatherPreset::Storm.weather();
        for _ in 0..600 {
            w.approach(&target, 0.1, 5.0);
        }
        assert!((w.rain - 1.0).abs() < 0.01 && (w.clouds - 1.0).abs() < 0.01);
        let a = Weather { wind_dir: 6.2, ..Default::default() };
        let b = Weather { wind_dir: 0.1, ..Default::default() };
        let mid = a.lerp(&b, 0.5);
        assert!(!(1.0..5.0).contains(&mid.wind_dir), "turned the long way: {}", mid.wind_dir);
    }

    #[test]
    fn shelter_and_climate_control_wetting() {
        let rain = WeatherPreset::Rain.weather();
        assert!(rain_exposure(&rain, Biome::Grassland, 20.0, false) > 0.5);
        assert_eq!(rain_exposure(&rain, Biome::Grassland, 20.0, true), 0.0);
        assert_eq!(rain_exposure(&rain, Biome::Desert, 20.0, false), 0.0);
        assert!(rain_exposure(&rain, Biome::Snow, 20.0, false) < rain.rain);
        assert_eq!(precipitation(Biome::TemperateForest, 130.0), Precipitation::Snow);
        for p in WeatherPreset::ALL {
            assert_eq!(WeatherPreset::parse(p.name()), Some(p));
        }
        assert!(WeatherPreset::Storm.weather().cooling_c() > WeatherPreset::Clear.weather().cooling_c());
    }
}
