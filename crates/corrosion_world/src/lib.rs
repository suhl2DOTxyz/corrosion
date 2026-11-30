//! Procedural world generation for CORROSION.
//!
//! * [`generator`] — deterministic terrain height, climate and biomes.
//! * [`terrain`] — chunk mesh data with LODs (engine agnostic).
//! * [`objects`] — deterministic trees, plants, rocks and ore nodes.
//! * [`store`] — shared object cache and combined collision world.
//! * [`collision`] — static collision shapes and ray casts.
//! * [`noise`] — seeded simplex noise.

/// Version of the world generator. Bump whenever generation changes where
/// natural objects end up (their ids are stored in saves).
/// 1: original; 2: ruins and roads clear objects from their ground;
/// 3: tundra and autumn woodland biomes, mushrooms; 4: every fourth ruin is a village.
pub const WORLDGEN_VERSION: u32 = 4;

pub mod biome;
pub mod collision;
pub mod generator;
pub mod noise;
pub mod objects;
pub mod roads;
pub mod ruins;
pub mod store;
pub mod terrain;

pub use biome::Biome;
pub use generator::{ColumnSample, WorldGen, WorldSettings};
