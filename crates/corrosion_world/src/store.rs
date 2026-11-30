//! Thread-safe lazy cache of generated chunk objects, and the combined
//! collision world (terrain + natural objects + any extra shapes such as
//! buildings).

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use corrosion_shared::{CHUNK_SIZE, ChunkCoord, Vec3};

use crate::collision::{CollisionWorld, RayHit, Shape, ray_shape, ray_terrain};
use crate::generator::WorldGen;
use crate::objects::{ObjectId, WorldObject, generate_chunk_objects};

/// Lazily generated, shared object lists per chunk.
pub struct ObjectStore {
    generator: Arc<WorldGen>,
    chunks: RwLock<HashMap<ChunkCoord, Arc<Vec<WorldObject>>>>,
}

impl ObjectStore {
    pub fn new(generator: Arc<WorldGen>) -> Self {
        Self { generator, chunks: RwLock::new(HashMap::new()) }
    }

    pub fn generator(&self) -> &Arc<WorldGen> {
        &self.generator
    }

    /// Objects of a chunk, generating them on first access.
    pub fn chunk(&self, coord: ChunkCoord) -> Arc<Vec<WorldObject>> {
        if let Some(c) = self.chunks.read().expect("object store poisoned").get(&coord) {
            return Arc::clone(c);
        }
        let generated = Arc::new(generate_chunk_objects(&self.generator, coord));
        let mut w = self.chunks.write().expect("object store poisoned");
        Arc::clone(w.entry(coord).or_insert(generated))
    }

    /// Looks up a single object by id.
    pub fn get(&self, id: ObjectId) -> Option<WorldObject> {
        self.chunk(id.chunk()).get(id.index() as usize).copied().filter(|o| o.id == id)
    }

    /// Number of cached chunks.
    pub fn cached_chunks(&self) -> usize {
        self.chunks.read().expect("object store poisoned").len()
    }

    /// Calls `f` for every object in chunks overlapping the XZ rectangle.
    pub fn for_each_in(&self, min: Vec3, max: Vec3, mut f: impl FnMut(&WorldObject)) {
        // Objects may extend ~2.5 m outside their chunk.
        let pad = 2.5;
        let c0 = ChunkCoord::from_world(min.x - pad, min.z - pad);
        let c1 = ChunkCoord::from_world(max.x + pad, max.z + pad);
        for cz in c0.z..=c1.z {
            for cx in c0.x..=c1.x {
                for o in self.chunk(ChunkCoord::new(cx, cz)).iter() {
                    f(o);
                }
            }
        }
    }
}

/// Source of additional static shapes (e.g. player buildings).
pub trait ShapeSource {
    fn collect(&self, min: Vec3, max: Vec3, out: &mut Vec<Shape>);
}

/// What a ray hit in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HitTarget {
    Terrain,
    Object(ObjectId),
    Extra,
}

/// Terrain + objects (minus removed ones) + extra shapes.
pub struct WorldCollision<'a> {
    pub generator: &'a WorldGen,
    pub objects: &'a ObjectStore,
    pub is_removed: &'a dyn Fn(ObjectId) -> bool,
    pub extra: Option<&'a dyn ShapeSource>,
}

impl CollisionWorld for WorldCollision<'_> {
    fn ground_height(&self, x: f32, z: f32) -> f32 {
        self.generator.ground_height(x, z)
    }

    fn collect_shapes(&self, min: Vec3, max: Vec3, out: &mut Vec<Shape>) {
        self.objects.for_each_in(min, max, |o| {
            if let Some(shape) = o.collider() {
                let (a, b) = shape.aabb();
                if a.x <= max.x && b.x >= min.x && a.z <= max.z && b.z >= min.z && a.y <= max.y && b.y >= min.y && !(self.is_removed)(o.id) {
                    out.push(shape);
                }
            }
        });
        self.generator.ruins().shapes_in(min, max, out);
        if let Some(extra) = self.extra {
            extra.collect(min, max, out);
        }
    }
}

impl WorldCollision<'_> {
    /// Ray cast against terrain, objects (using interaction shapes) and extra shapes.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(RayHit, HitTarget)> {
        let mut best: Option<(RayHit, HitTarget)> = ray_terrain(self, origin, dir, max).map(|h| (h, HitTarget::Terrain));
        let limit = |best: &Option<(RayHit, HitTarget)>| best.map_or(max, |b| b.0.distance);
        let end = origin + dir * max;
        let (min, maxp) = (origin.min(end), origin.max(end));
        self.objects.for_each_in(min, maxp, |o| {
            if (self.is_removed)(o.id) {
                return;
            }
            if let Some(hit) = ray_shape(origin, dir, limit(&best), &o.interaction_shape())
                && hit.distance < limit(&best)
            {
                best = Some((hit, HitTarget::Object(o.id)));
            }
        });
        // Ruin walls and player structures both count as `Extra`.
        let mut shapes = Vec::new();
        self.generator.ruins().shapes_in(min - Vec3::splat(1.0), maxp + Vec3::splat(1.0), &mut shapes);
        if let Some(extra) = self.extra {
            extra.collect(min - Vec3::splat(1.0), maxp + Vec3::splat(1.0), &mut shapes);
        }
        for s in shapes {
            if let Some(hit) = ray_shape(origin, dir, limit(&best), &s)
                && hit.distance < limit(&best)
            {
                best = Some((hit, HitTarget::Extra));
            }
        }
        best
    }
}

/// Chunk size re-exported for callers that work with object grids.
pub const OBJECT_CHUNK_SIZE: f32 = CHUNK_SIZE;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::WorldSettings;
    use crate::objects::ObjectClass;

    #[test]
    fn store_returns_same_objects_as_generator_and_lookup_works() {
        let wg = Arc::new(WorldGen::new(WorldSettings::default()));
        let store = ObjectStore::new(Arc::clone(&wg));
        let c = ChunkCoord::new(16, 12);
        let objs = store.chunk(c);
        assert_eq!(*objs, generate_chunk_objects(&wg, c));
        for o in objs.iter() {
            assert_eq!(store.get(o.id), Some(*o));
        }
        assert_eq!(store.cached_chunks(), 1);
    }

    #[test]
    fn raycast_hits_a_tree_and_ignores_removed_ones() {
        let wg = Arc::new(WorldGen::new(WorldSettings::default()));
        let store = ObjectStore::new(Arc::clone(&wg));
        // Find any tree on the map.
        let tree = (8..24)
            .flat_map(|z| (8..24).map(move |x| ChunkCoord::new(x, z)))
            .flat_map(|c| store.chunk(c).iter().copied().collect::<Vec<_>>())
            .find(|o| o.kind.class() == ObjectClass::Tree)
            .expect("a tree");
        let origin = tree.position + Vec3::new(-3.0, 1.2, 0.0);
        let none = |_: ObjectId| false;
        let world = WorldCollision { generator: &wg, objects: &store, is_removed: &none, extra: None };
        let (hit, target) = world.raycast(origin, Vec3::X, 5.0).expect("hit");
        assert_eq!(target, HitTarget::Object(tree.id));
        assert!(hit.distance < 3.0);

        let id = tree.id;
        let removed = move |o: ObjectId| o == id;
        let world = WorldCollision { generator: &wg, objects: &store, is_removed: &removed, extra: None };
        let result = world.raycast(origin, Vec3::X, 5.0);
        assert!(result.is_none_or(|(_, t)| t != HitTarget::Object(id)));
    }
}
