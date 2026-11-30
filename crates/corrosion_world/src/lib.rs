//! Procedural world generation for CORROSION.
//!
//! * [`generator`] — deterministic terrain height, climate and biomes.
//! * [`terrain`] — chunk mesh data with LODs (engine agnostic).
//! * [`objects`] — deterministic trees, plants, rocks and ore nodes.
//! * [`store`] — shared object cache and combined collision world.
//! * [`collision`] — static collision shapes and ray casts.
//! * [`noise`] — seeded simplex noise.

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
