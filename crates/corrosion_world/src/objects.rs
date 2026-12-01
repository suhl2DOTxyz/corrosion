//! Deterministic placement of natural world objects (trees, bushes, rocks,
//! ore nodes, plants) per chunk.
//!
//! Objects are never sent over the network: both server and clients generate
//! the same list for a chunk from the world seed. Each object has a stable
//! [`ObjectId`] so the server only has to replicate *changes* (e.g. which
//! nodes are depleted).

use corrosion_shared::rng::{Pcg32, hash_coords};
use corrosion_shared::{CHUNK_SIZE, ChunkCoord, Vec3, WATER_LEVEL};
use serde::{Deserialize, Serialize};

use crate::biome::Biome;
use crate::collision::Shape;
use crate::generator::WorldGen;

/// Stable identifier of a generated world object: chunk + index within chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObjectId(pub u64);

impl ObjectId {
    pub fn new(chunk: ChunkCoord, index: u32) -> Self {
        let x = chunk.x as i16 as u16 as u64;
        let z = chunk.z as i16 as u16 as u64;
        Self((x << 48) | (z << 32) | index as u64)
    }

    pub fn chunk(self) -> ChunkCoord {
        ChunkCoord::new((self.0 >> 48) as u16 as i16 as i32, (self.0 >> 32) as u16 as i16 as i32)
    }

    pub fn index(self) -> u32 {
        self.0 as u32
    }
}

/// Every kind of natural object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ObjectKind {
    PineTree,
    OakTree,
    BirchTree,
    DeadTree,
    SnowPine,
    SwampTree,
    Cactus,
    PalmTree,
    Bush,
    BerryBush,
    DryShrub,
    Hemp,
    Boulder,
    StoneNode,
    MetalNode,
    SulfurNode,
    AutumnOak,
    AutumnBirch,
    Mushroom,
}

/// Broad category, used for tool effectiveness and interaction prompts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjectClass {
    Tree,
    Plant,
    Rock,
}

impl ObjectKind {
    pub const ALL: [ObjectKind; 19] = [
        ObjectKind::PineTree,
        ObjectKind::OakTree,
        ObjectKind::BirchTree,
        ObjectKind::DeadTree,
        ObjectKind::SnowPine,
        ObjectKind::SwampTree,
        ObjectKind::Cactus,
        ObjectKind::PalmTree,
        ObjectKind::Bush,
        ObjectKind::BerryBush,
        ObjectKind::DryShrub,
        ObjectKind::Hemp,
        ObjectKind::Boulder,
        ObjectKind::StoneNode,
        ObjectKind::MetalNode,
        ObjectKind::SulfurNode,
        ObjectKind::AutumnOak,
        ObjectKind::AutumnBirch,
        ObjectKind::Mushroom,
    ];

    pub fn class(self) -> ObjectClass {
        use ObjectKind::*;
        match self {
            PineTree | OakTree | BirchTree | DeadTree | SnowPine | SwampTree | Cactus | PalmTree | AutumnOak | AutumnBirch => ObjectClass::Tree,
            Bush | BerryBush | DryShrub | Hemp | Mushroom => ObjectClass::Plant,
            Boulder | StoneNode | MetalNode | SulfurNode => ObjectClass::Rock,
        }
    }

    pub fn display_name(self) -> &'static str {
        use ObjectKind::*;
        match self {
            PineTree => "Pine",
            OakTree => "Oak",
            BirchTree => "Birch",
            DeadTree => "Dead Tree",
            SnowPine => "Frosted Pine",
            SwampTree => "Bog Tree",
            Cactus => "Cactus",
            PalmTree => "Palm",
            Bush => "Shrub",
            BerryBush => "Berry Bush",
            DryShrub => "Dry Shrub",
            Hemp => "Wild Hemp",
            Boulder => "Boulder",
            StoneNode => "Stone Deposit",
            MetalNode => "Metal Ore Deposit",
            SulfurNode => "Sulfur Deposit",
            AutumnOak => "Autumn Oak",
            AutumnBirch => "Autumn Birch",
            Mushroom => "Mushrooms",
        }
    }

    /// Collision shape for an instance, or `None` for walk-through plants.
    pub fn collider(self, position: Vec3, scale: f32) -> Option<Shape> {
        use ObjectKind::*;
        let cyl = |r: f32, h: f32| Some(Shape::Cylinder { base: position - Vec3::Y * 0.5, radius: r * scale, height: h * scale + 0.5 });
        let sphere = |r: f32, lift: f32| Some(Shape::Sphere { center: position + Vec3::Y * (lift * scale), radius: r * scale });
        match self {
            PineTree | SnowPine => cyl(0.32, 10.0),
            OakTree | AutumnOak => cyl(0.42, 8.0),
            BirchTree | AutumnBirch => cyl(0.22, 9.0),
            DeadTree => cyl(0.28, 6.0),
            SwampTree => cyl(0.5, 7.0),
            Cactus => cyl(0.3, 3.0),
            PalmTree => cyl(0.25, 7.0),
            Bush | BerryBush | DryShrub | Hemp | Mushroom => None,
            Boulder => sphere(1.7, 0.4),
            StoneNode | MetalNode | SulfurNode => sphere(0.95, 0.25),
        }
    }

    /// Approximate interaction centre height above the base.
    pub fn interact_height(self, scale: f32) -> f32 {
        match self.class() {
            ObjectClass::Tree => 1.2,
            ObjectClass::Plant => 0.5 * scale,
            ObjectClass::Rock => 0.5 * scale,
        }
    }
}

/// One generated object instance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldObject {
    pub id: ObjectId,
    pub kind: ObjectKind,
    /// Base position on the terrain.
    pub position: Vec3,
    pub yaw: f32,
    pub scale: f32,
    /// Visual variant selector (0..=255).
    pub variant: u8,
}

/// Number of stable weakpoint locations available on hit-gatherable objects.
pub const WEAKPOINT_COUNT: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectWeakpoint {
    /// Hit target on the authoritative collision surface.
    pub position: Vec3,
    /// Visual anchor on the rendered model surface.
    pub visual_position: Vec3,
    pub normal: Vec3,
}

pub fn default_weakpoint_index(id: ObjectId) -> u8 {
    ((id.0 ^ (id.0 >> 29) ^ (id.0 >> 47)) % WEAKPOINT_COUNT as u64) as u8
}

impl WorldObject {
    pub fn collider(&self) -> Option<Shape> {
        self.kind.collider(self.position, self.scale)
    }

    /// Stable marker position on this object's collision surface.
    pub fn weakpoint(&self, index: u8) -> Option<ObjectWeakpoint> {
        let phase = (self.id.0.rotate_left(19) as u32 as f32 / u32::MAX as f32) * std::f32::consts::TAU;
        match self.collider()? {
            Shape::Cylinder { base, radius, height } => {
                let i = index % WEAKPOINT_COUNT;
                let angle = phase + (i % 4) as f32 * std::f32::consts::FRAC_PI_2;
                let normal = Vec3::new(angle.cos(), 0.0, angle.sin());
                let level = match self.kind {
                    // Cactus meshes start at the object origin, while their collider base is offset down.
                    ObjectKind::Cactus if i < 4 => 0.25,
                    ObjectKind::Cactus => 0.45,
                    _ if i < 4 => 0.12,
                    _ => 0.22,
                };
                let center = base + Vec3::Y * (height * level);
                let local_y = ((center.y - self.position.y) / self.scale.max(0.01)).max(0.0);
                let scale = self.scale;
                let visible_radius = match self.kind {
                    ObjectKind::PineTree | ObjectKind::SnowPine => (0.32 - 0.1 * (local_y / 3.0).clamp(0.0, 1.0)) * scale,
                    ObjectKind::OakTree | ObjectKind::AutumnOak => (0.45 - 0.15 * (local_y / 3.8).clamp(0.0, 1.0)) * scale,
                    ObjectKind::BirchTree | ObjectKind::AutumnBirch => (0.2 - 0.1 * (local_y / 7.5).clamp(0.0, 1.0)) * scale,
                    ObjectKind::DeadTree => (0.3 - 0.18 * (local_y / 6.0).clamp(0.0, 1.0)) * scale,
                    ObjectKind::SwampTree => (0.6 - 0.22 * (local_y / 4.5).clamp(0.0, 1.0)) * scale,
                    ObjectKind::Cactus => (0.3 - 0.03 * (local_y / 3.2).clamp(0.0, 1.0)) * scale,
                    ObjectKind::PalmTree => (0.28 - 0.1 * (local_y / 7.0).clamp(0.0, 1.0)) * scale,
                    _ => radius,
                };
                Some(ObjectWeakpoint {
                    position: center + normal * (radius + 0.025),
                    visual_position: center + normal * (visible_radius + 0.06),
                    normal,
                })
            }
            Shape::Sphere { center, radius } => {
                // Keep mineable-rock glints on the visible upper hemisphere, not underneath buried stones.
                const HEIGHTS: [f32; WEAKPOINT_COUNT as usize] = [0.72, 0.85, 0.66, 0.93, 0.78, 0.88, 0.69, 0.96];
                let i = index % WEAKPOINT_COUNT;
                let y = HEIGHTS[i as usize];
                let angle = phase + i as f32 * 2.399_963_1;
                let horizontal = (1.0 - y * y).sqrt();
                let normal = Vec3::new(angle.cos() * horizontal, y, angle.sin() * horizontal);
                let position = center + normal * (radius + 0.025);
                Some(ObjectWeakpoint { position, visual_position: position, normal })
            }
            _ => None,
        }
    }

    /// Bounding volume used for interaction ray casts (slightly generous).
    pub fn interaction_shape(&self) -> Shape {
        match self.collider() {
            Some(Shape::Cylinder { base, radius, height }) => {
                Shape::Cylinder { base, radius: radius + 0.15, height: height.min(4.0) }
            }
            Some(s) => s,
            None => Shape::Sphere {
                center: self.position + Vec3::Y * self.kind.interact_height(self.scale),
                radius: 0.6 * self.scale.max(0.6),
            },
        }
    }
}

/// Size of a placement cell in metres.
const CELL: f32 = 4.0;
const CELLS: i32 = (CHUNK_SIZE / CELL) as i32;

struct Weighted(&'static [(ObjectKind, f32)]);

impl Weighted {
    fn pick(&self, rng: &mut Pcg32) -> ObjectKind {
        let total: f32 = self.0.iter().map(|w| w.1).sum();
        let mut r = rng.next_f32() * total;
        for &(k, w) in self.0 {
            if r < w {
                return k;
            }
            r -= w;
        }
        self.0[self.0.len() - 1].0
    }
}

/// Per-biome placement probabilities (per 4 m cell).
struct BiomeFlora {
    tree_chance: f32,
    trees: Weighted,
    plant_chance: f32,
    plants: Weighted,
    rock_chance: f32,
    rocks: Weighted,
}

fn flora(biome: Biome, warm: bool) -> BiomeFlora {
    use ObjectKind::*;
    const NODES: &[(ObjectKind, f32)] = &[(StoneNode, 5.0), (MetalNode, 2.5), (SulfurNode, 1.2), (Boulder, 2.0)];
    const MOUNTAIN_NODES: &[(ObjectKind, f32)] = &[(StoneNode, 4.0), (MetalNode, 4.0), (SulfurNode, 2.0), (Boulder, 3.0)];
    const DESERT_NODES: &[(ObjectKind, f32)] = &[(StoneNode, 3.0), (MetalNode, 2.0), (SulfurNode, 4.0), (Boulder, 2.0)];
    match biome {
        Biome::Ocean => BiomeFlora {
            tree_chance: 0.0,
            trees: Weighted(&[(PineTree, 1.0)]),
            plant_chance: 0.0,
            plants: Weighted(&[(Bush, 1.0)]),
            rock_chance: 0.0,
            rocks: Weighted(NODES),
        },
        Biome::Coastal => BiomeFlora {
            tree_chance: if warm { 0.02 } else { 0.004 },
            trees: if warm { Weighted(&[(PalmTree, 1.0)]) } else { Weighted(&[(DeadTree, 1.0)]) },
            plant_chance: 0.03,
            plants: Weighted(&[(DryShrub, 2.0), (Hemp, 1.0)]),
            rock_chance: 0.012,
            rocks: Weighted(&[(StoneNode, 3.0), (Boulder, 2.0), (MetalNode, 0.5)]),
        },
        Biome::Grassland => BiomeFlora {
            tree_chance: 0.018,
            trees: Weighted(&[(OakTree, 3.0), (BirchTree, 1.0)]),
            plant_chance: 0.09,
            plants: Weighted(&[(Bush, 2.0), (BerryBush, 1.0), (Hemp, 2.5), (DryShrub, 1.0)]),
            rock_chance: 0.01,
            rocks: Weighted(NODES),
        },
        Biome::TemperateForest => BiomeFlora {
            tree_chance: 0.24,
            trees: Weighted(&[(OakTree, 4.0), (PineTree, 3.0), (BirchTree, 2.0)]),
            plant_chance: 0.12,
            plants: Weighted(&[(Bush, 3.0), (BerryBush, 1.5), (Hemp, 1.5)]),
            rock_chance: 0.012,
            rocks: Weighted(NODES),
        },
        Biome::DenseWoodland => BiomeFlora {
            tree_chance: 0.42,
            trees: Weighted(&[(PineTree, 6.0), (OakTree, 3.0), (DeadTree, 0.5)]),
            plant_chance: 0.14,
            plants: Weighted(&[(Bush, 4.0), (BerryBush, 1.0), (Hemp, 0.6), (Mushroom, 1.2)]),
            rock_chance: 0.01,
            rocks: Weighted(NODES),
        },
        Biome::Swamp => BiomeFlora {
            tree_chance: 0.12,
            trees: Weighted(&[(SwampTree, 4.0), (DeadTree, 2.0)]),
            plant_chance: 0.12,
            plants: Weighted(&[(Bush, 2.0), (Hemp, 2.0), (DryShrub, 1.0), (Mushroom, 1.5)]),
            rock_chance: 0.004,
            rocks: Weighted(&[(StoneNode, 2.0), (SulfurNode, 1.0)]),
        },
        Biome::Desert => BiomeFlora {
            tree_chance: 0.012,
            trees: Weighted(&[(Cactus, 4.0), (DeadTree, 1.0)]),
            plant_chance: 0.03,
            plants: Weighted(&[(DryShrub, 1.0)]),
            rock_chance: 0.025,
            rocks: Weighted(DESERT_NODES),
        },
        Biome::RockyMountains => BiomeFlora {
            tree_chance: 0.025,
            trees: Weighted(&[(PineTree, 3.0), (DeadTree, 1.0)]),
            plant_chance: 0.015,
            plants: Weighted(&[(DryShrub, 1.0)]),
            rock_chance: 0.05,
            rocks: Weighted(MOUNTAIN_NODES),
        },
        Biome::Tundra => BiomeFlora {
            tree_chance: 0.025,
            trees: Weighted(&[(SnowPine, 2.0), (DeadTree, 2.0), (BirchTree, 1.0)]),
            plant_chance: 0.05,
            plants: Weighted(&[(DryShrub, 4.0), (BerryBush, 0.8), (Mushroom, 0.4)]),
            rock_chance: 0.03,
            rocks: Weighted(MOUNTAIN_NODES),
        },
        Biome::AutumnWoodland => BiomeFlora {
            tree_chance: 0.26,
            trees: Weighted(&[(AutumnOak, 4.0), (AutumnBirch, 3.0), (PineTree, 1.5)]),
            plant_chance: 0.12,
            plants: Weighted(&[(Bush, 2.0), (BerryBush, 1.5), (Mushroom, 2.0), (Hemp, 0.8)]),
            rock_chance: 0.012,
            rocks: Weighted(NODES),
        },
        Biome::Snow => BiomeFlora {
            tree_chance: 0.1,
            trees: Weighted(&[(SnowPine, 6.0), (DeadTree, 1.0)]),
            plant_chance: 0.008,
            plants: Weighted(&[(DryShrub, 1.0)]),
            rock_chance: 0.02,
            rocks: Weighted(MOUNTAIN_NODES),
        },
    }
}

/// Generates all natural objects of a chunk. Pure and deterministic.
pub fn generate_chunk_objects(wg: &WorldGen, coord: ChunkCoord) -> Vec<WorldObject> {
    let mut out = Vec::new();
    let origin = coord.origin();
    let seed = wg.seed();
    if !wg.in_bounds(origin.x + CHUNK_SIZE * 0.5, origin.y + CHUNK_SIZE * 0.5) {
        return out;
    }
    let mut index = 0u32;
    for cz in 0..CELLS {
        for cx in 0..CELLS {
            let mut rng = Pcg32::new(hash_coords(seed, coord.x * CELLS + cx, coord.z * CELLS + cz, 0x000B_1EC7));
            let x = origin.x + (cx as f32 + rng.range(0.15, 0.85)) * CELL;
            let z = origin.y + (cz as f32 + rng.range(0.15, 0.85)) * CELL;
            let s = wg.sample(x, z);
            if s.height < WATER_LEVEL + 0.35 || wg.ruins().clear_ground(x, z) {
                continue;
            }
            let warm = s.temperature > 0.55;
            let f = flora(s.biome, warm);
            // Forest density varies in patches (clearings and thickets).
            let patch = wg.color_variation(x * 0.5, z * 0.5);
            let tree_chance = f.tree_chance * (0.45 + patch * 1.1);
            let roll = rng.next_f32();
            let normal = wg.ground_normal(x, z);
            let (kind, scale) = if roll < tree_chance {
                if normal.y < 0.82 {
                    continue;
                }
                (f.trees.pick(&mut rng), rng.range(0.8, 1.25))
            } else if roll < tree_chance + f.rock_chance {
                (f.rocks.pick(&mut rng), rng.range(0.8, 1.2))
            } else if roll < tree_chance + f.rock_chance + f.plant_chance {
                if normal.y < 0.75 {
                    continue;
                }
                (f.plants.pick(&mut rng), rng.range(0.75, 1.2))
            } else {
                continue;
            };
            // Sit rocks slightly into the ground so they do not float on slopes.
            let sink = match kind.class() {
                ObjectClass::Rock => 0.25 * scale,
                _ => 0.05,
            };
            out.push(WorldObject {
                id: ObjectId::new(coord, index),
                kind,
                position: Vec3::new(x, wg.ground_height(x, z) - sink, z),
                yaw: rng.range(0.0, std::f32::consts::TAU),
                scale,
                variant: (rng.next_u32() & 0xFF) as u8,
            });
            index += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::WorldSettings;

    #[test]
    fn object_id_round_trips_negative_chunks() {
        for (x, z, i) in [(0, 0, 0), (-1, 5, 17), (31, -2, 255), (-300, -400, 9999)] {
            let id = ObjectId::new(ChunkCoord::new(x, z), i);
            assert_eq!(id.chunk(), ChunkCoord::new(x, z));
            assert_eq!(id.index(), i);
        }
    }

    #[test]
    fn weakpoints_are_stable_and_lie_on_object_surfaces() {
        let tree = WorldObject {
            id: ObjectId::new(ChunkCoord::new(2, 3), 9),
            kind: ObjectKind::BirchTree,
            position: Vec3::new(10.0, 4.0, -5.0),
            yaw: 0.0,
            scale: 1.1,
            variant: 0,
        };
        let first = tree.weakpoint(0).unwrap();
        assert_eq!(first, tree.weakpoint(0).unwrap());
        let second = tree.weakpoint(1).unwrap();
        assert!(first.position.distance(second.position) > 0.3);
        assert!(tree.collider().unwrap().distance_to(first.position) < 0.04);
        assert!(first.position.distance(first.visual_position) < 0.1, "visual marker should sit against the narrow birch trunk");
        assert!((first.normal.length() - 1.0).abs() < 1e-5);

        let rock = WorldObject { kind: ObjectKind::StoneNode, ..tree };
        let spot = rock.weakpoint(5).unwrap();
        assert!(rock.collider().unwrap().distance_to(spot.position) < 0.04);

        let cactus = WorldObject { kind: ObjectKind::Cactus, ..tree };
        let cactus_spot = cactus.weakpoint(0).unwrap();
        assert!(cactus_spot.visual_position.y > cactus.position.y, "cactus marker should remain above the model base");
    }

    #[test]
    fn chunk_objects_are_deterministic_and_unique() {
        let wg = WorldGen::new(WorldSettings::default());
        let c = ChunkCoord::new(15, 9);
        let a = generate_chunk_objects(&wg, c);
        let b = generate_chunk_objects(&wg, c);
        assert_eq!(a, b);
        let mut ids: Vec<_> = a.iter().map(|o| o.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), a.len());
        assert!(a.iter().all(|o| ChunkCoord::from_world(o.position.x, o.position.z) == c));
    }

    #[test]
    fn forests_have_trees_and_water_has_none() {
        let wg = WorldGen::new(WorldSettings::default());
        let size = wg.size();
        let chunks = (size / CHUNK_SIZE) as i32;
        let mut trees_in_forest = 0;
        let mut forest_cells = 0;
        let mut kinds = std::collections::HashSet::new();
        for cz in 0..chunks {
            for cx in 0..chunks {
                for o in generate_chunk_objects(&wg, ChunkCoord::new(cx, cz)) {
                    assert!(o.position.y > WATER_LEVEL - 0.5, "object {o:?} under water");
                    kinds.insert(o.kind);
                    let b = wg.biome_at(o.position.x, o.position.z);
                    if b == Biome::TemperateForest || b == Biome::DenseWoodland {
                        forest_cells += 1;
                        if o.kind.class() == ObjectClass::Tree {
                            trees_in_forest += 1;
                        }
                    }
                }
            }
        }
        assert!(forest_cells > 1000 && trees_in_forest * 2 > forest_cells, "{trees_in_forest}/{forest_cells}");
        // Every resource node type must exist somewhere on a default map.
        for k in [ObjectKind::StoneNode, ObjectKind::MetalNode, ObjectKind::SulfurNode, ObjectKind::Hemp, ObjectKind::BerryBush] {
            assert!(kinds.contains(&k), "no {k:?} generated");
        }
    }
}
