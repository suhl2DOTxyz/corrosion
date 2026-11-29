//! The client's view of the game world: generator, static colliders and
//! the collision interface used for local movement prediction.

use std::sync::Arc;

use bevy::prelude::*;
use corrosion_shared::Vec3 as SVec3;
use corrosion_world::collision::{CollisionWorld, Shape};
use corrosion_world::{WorldGen, WorldSettings};

/// The active world. Inserted when a session starts, removed when it ends.
#[derive(Resource, Clone)]
pub struct GameWorld {
    pub generator: Arc<WorldGen>,
}

impl GameWorld {
    pub fn new(settings: WorldSettings) -> Self {
        Self { generator: Arc::new(WorldGen::new(settings)) }
    }

    pub fn collision(&self) -> ClientCollision<'_> {
        ClientCollision { generator: &self.generator }
    }
}

/// Collision view over the locally known world.
pub struct ClientCollision<'a> {
    generator: &'a WorldGen,
}

impl CollisionWorld for ClientCollision<'_> {
    fn ground_height(&self, x: f32, z: f32) -> f32 {
        self.generator.ground_height(x, z)
    }

    fn collect_shapes(&self, _min: SVec3, _max: SVec3, _out: &mut Vec<Shape>) {}
}
