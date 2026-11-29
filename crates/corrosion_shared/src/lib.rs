//! Code shared by every CORROSION crate: world constants, deterministic random
//! numbers and small math helpers.
//!
//! This crate must stay free of engine (Bevy) dependencies so that the world
//! generator and gameplay rules can be unit tested and run on a headless
//! server without pulling in rendering code.

pub mod math;
pub mod rng;

pub use glam::{IVec2, Quat, Vec2, Vec3};

/// Edge length of a terrain chunk in metres.
pub const CHUNK_SIZE: f32 = 64.0;
/// Number of 1 m terrain cells along a chunk edge.
pub const CHUNK_CELLS: i32 = 64;
/// Height of the sea surface in world units (metres).
pub const WATER_LEVEL: f32 = 0.0;
/// Game version string reported to servers and shown in menus.
pub const GAME_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Integer coordinate of a terrain chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct ChunkCoord {
    pub x: i32,
    pub z: i32,
}

impl ChunkCoord {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Chunk that contains the given world-space XZ position.
    pub fn from_world(x: f32, z: f32) -> Self {
        Self {
            x: (x / CHUNK_SIZE).floor() as i32,
            z: (z / CHUNK_SIZE).floor() as i32,
        }
    }

    /// World-space XZ position of the chunk's minimum corner.
    pub fn origin(self) -> Vec2 {
        Vec2::new(self.x as f32 * CHUNK_SIZE, self.z as f32 * CHUNK_SIZE)
    }

    /// World-space XZ position of the chunk's centre.
    pub fn center(self) -> Vec2 {
        self.origin() + Vec2::splat(CHUNK_SIZE * 0.5)
    }

    /// Chebyshev (ring) distance between two chunks.
    pub fn ring_distance(self, other: ChunkCoord) -> i32 {
        (self.x - other.x).abs().max((self.z - other.z).abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_coord_handles_negative_positions() {
        assert_eq!(ChunkCoord::from_world(0.0, 0.0), ChunkCoord::new(0, 0));
        assert_eq!(ChunkCoord::from_world(63.9, 64.0), ChunkCoord::new(0, 1));
        assert_eq!(ChunkCoord::from_world(-0.1, -64.0), ChunkCoord::new(-1, -1));
        assert_eq!(ChunkCoord::from_world(-64.1, 0.0), ChunkCoord::new(-2, 0));
    }

    #[test]
    fn chunk_center_round_trips() {
        let c = ChunkCoord::new(-3, 7);
        let center = c.center();
        assert_eq!(ChunkCoord::from_world(center.x, center.y), c);
    }
}
