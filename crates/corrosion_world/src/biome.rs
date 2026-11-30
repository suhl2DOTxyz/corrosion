//! Biome identifiers and their static properties.

use serde::{Deserialize, Serialize};

/// The distinct environments of a CORROSION world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Biome {
    /// Sea floor or the bottom of deep lakes.
    Ocean = 0,
    /// Beaches and shorelines.
    Coastal = 1,
    /// Open, dry-ish meadows.
    Grassland = 2,
    /// Mixed deciduous / conifer forest.
    TemperateForest = 3,
    /// Thick, dark woodland with dense canopy.
    DenseWoodland = 4,
    /// Flat, wet, barely above sea level.
    Swamp = 5,
    /// Hot, dry sand and scrub.
    Desert = 6,
    /// High, steep rocky terrain.
    RockyMountains = 7,
    /// Cold northern tundra and snow-capped peaks.
    Snow = 8,
    /// Cold, sparse land between the meadows and the snowfields.
    Tundra = 9,
    /// Cool forests in autumn colours.
    AutumnWoodland = 10,
}

impl Biome {
    pub const ALL: [Biome; 11] = [
        Biome::Ocean,
        Biome::Coastal,
        Biome::Grassland,
        Biome::TemperateForest,
        Biome::DenseWoodland,
        Biome::Swamp,
        Biome::Desert,
        Biome::RockyMountains,
        Biome::Snow,
        Biome::Tundra,
        Biome::AutumnWoodland,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Biome::Ocean => "Open Water",
            Biome::Coastal => "Coast",
            Biome::Grassland => "Grassland",
            Biome::TemperateForest => "Temperate Forest",
            Biome::DenseWoodland => "Dense Woodland",
            Biome::Swamp => "Swamp",
            Biome::Desert => "Desert",
            Biome::RockyMountains => "Rocky Mountains",
            Biome::Snow => "Snowfields",
            Biome::Tundra => "Tundra",
            Biome::AutumnWoodland => "Autumn Woodland",
        }
    }

    /// Ground colour in sRGB `[0, 1]`.
    pub fn ground_color(self) -> [f32; 3] {
        let c = match self {
            Biome::Ocean => [118, 108, 84],
            Biome::Coastal => [196, 180, 132],
            Biome::Grassland => [126, 140, 68],
            Biome::TemperateForest => [80, 106, 46],
            Biome::DenseWoodland => [58, 76, 36],
            Biome::Swamp => [72, 78, 46],
            Biome::Desert => [210, 172, 112],
            Biome::RockyMountains => [116, 110, 101],
            Biome::Snow => [228, 233, 238],
            Biome::Tundra => [118, 122, 96],
            Biome::AutumnWoodland => [128, 104, 58],
        };
        [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]
    }

    /// Colour used on slopes too steep to hold soil.
    pub fn cliff_color(self) -> [f32; 3] {
        let c = match self {
            Biome::Desert => [168, 128, 88],
            Biome::Snow => [128, 130, 136],
            Biome::Coastal | Biome::Ocean => [130, 122, 104],
            _ => [98, 94, 88],
        };
        [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]
    }

    /// Ambient temperature offset in degrees Celsius relative to the climate baseline.
    pub fn temperature_offset_c(self) -> f32 {
        match self {
            Biome::Desert => 8.0,
            Biome::Snow => -8.0,
            Biome::RockyMountains => -3.0,
            Biome::Swamp => 2.0,
            Biome::DenseWoodland => -1.0,
            Biome::Tundra => -5.0,
            Biome::AutumnWoodland => -1.5,
            _ => 0.0,
        }
    }
}
