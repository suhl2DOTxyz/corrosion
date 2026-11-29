//! Procedural world generation for CORROSION.
//!
//! * [`generator`] — deterministic terrain height, climate and biomes.
//! * [`terrain`] — chunk mesh data with LODs (engine agnostic).
//! * [`collision`] — static collision shapes and ray casts.
//! * [`noise`] — seeded simplex noise.

pub mod biome;
pub mod collision;
pub mod generator;
pub mod noise;
pub mod terrain;

pub use biome::Biome;
pub use generator::{ColumnSample, WorldGen, WorldSettings};
