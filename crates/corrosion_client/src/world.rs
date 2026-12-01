//! The client's view of the game world: generator, natural objects, removed
//! (depleted) objects and the collision interface used for local movement.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy::prelude::*;
use corrosion_shared::ChunkCoord;
use corrosion_world::objects::ObjectId;
use corrosion_world::store::{ObjectStore, ShapeSource, WorldCollision};
use corrosion_world::{WorldGen, WorldSettings};

/// The active world. Inserted when a session starts, removed when it ends.
#[derive(Resource, Clone)]
pub struct GameWorld {
    pub generator: Arc<WorldGen>,
    pub objects: Arc<ObjectStore>,
}

impl GameWorld {
    pub fn new(settings: WorldSettings) -> Self {
        let generator = Arc::new(WorldGen::new(settings));
        Self { objects: Arc::new(ObjectStore::new(Arc::clone(&generator))), generator }
    }

    /// Runs `f` with a collision view of the world as this client knows it.
    pub fn with_collision<R>(
        &self,
        removed: &RemovedObjects,
        extra: Option<&dyn ShapeSource>,
        f: impl FnOnce(&WorldCollision) -> R,
    ) -> R {
        let is_removed = |id: ObjectId| removed.contains(id);
        let col = WorldCollision { generator: &self.generator, objects: &self.objects, is_removed: &is_removed, extra };
        f(&col)
    }
}

/// Natural objects currently removed from the world (depleted resource nodes),
/// with a per-chunk revision counter so renderers know what to rebuild.
#[derive(Resource, Default)]
pub struct RemovedObjects {
    set: HashSet<ObjectId>,
    revisions: HashMap<ChunkCoord, u64>,
}

/// Shared weakpoint marker index for partially damaged natural resource nodes.
#[derive(Resource, Default)]
pub struct NodeWeakpoints(pub HashMap<ObjectId, u8>);

impl RemovedObjects {
    pub fn contains(&self, id: ObjectId) -> bool {
        self.set.contains(&id)
    }

    pub fn set_removed(&mut self, id: ObjectId, removed: bool) {
        let changed = if removed { self.set.insert(id) } else { self.set.remove(&id) };
        if changed {
            *self.revisions.entry(id.chunk()).or_default() += 1;
        }
    }

    pub fn clear(&mut self) {
        for id in self.set.drain() {
            *self.revisions.entry(id.chunk()).or_default() += 1;
        }
    }

    pub fn revision(&self, chunk: ChunkCoord) -> u64 {
        self.revisions.get(&chunk).copied().unwrap_or(0)
    }

    pub fn ids_in(&self, chunk: ChunkCoord) -> HashSet<ObjectId> {
        self.set.iter().copied().filter(|id| id.chunk() == chunk).collect()
    }

    pub fn len(&self) -> usize {
        self.set.len()
    }

    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }
}
