//! Grass blades near the camera: one merged, shadowless mesh per chunk,
//! generated on worker threads and only within a short radius.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use corrosion_shared::rng::{Pcg32, hash_coords};
use corrosion_shared::{CHUNK_SIZE, ChunkCoord, WATER_LEVEL};
use corrosion_world::{Biome, WorldGen};

use crate::AppState;
use crate::objects::ObjectMaterial;
use crate::settings::{ClientSettings, Quality};
use crate::structures::ClientStructures;
use crate::terrain::StreamingAnchor;
use crate::world::GameWorld;

pub struct GrassPlugin;

impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GrassStreamer>()
            .add_systems(OnEnter(AppState::InGame), |mut c: Commands| c.insert_resource(GrassStreamer::default()))
            .add_systems(Update, stream_grass.run_if(in_state(AppState::InGame)));
    }
}

#[derive(Resource, Default)]
struct GrassStreamer {
    loaded: HashMap<ChunkCoord, (Option<Entity>, u64)>,
    pending: HashMap<ChunkCoord, (u64, Task<Option<Mesh>>)>,
    revision: u64,
    structure_count: usize,
}

/// Grass radius for a quality preset (0 = disabled).
pub fn grass_radius(q: Quality) -> f32 {
    match q {
        Quality::Low => 0.0,
        Quality::Medium => 48.0,
        Quality::High => 72.0,
        Quality::Ultra => 100.0,
    }
}

fn density(b: Biome) -> f32 {
    match b {
        Biome::Grassland => 1.0,
        Biome::TemperateForest => 0.65,
        Biome::DenseWoodland => 0.4,
        Biome::Swamp => 0.7,
        Biome::Coastal => 0.08,
        Biome::RockyMountains => 0.12,
        Biome::Desert => 0.04,
        Biome::Snow | Biome::Ocean => 0.0,
        Biome::Tundra => 0.35,
        Biome::AutumnWoodland => 0.45,
    }
}

fn srgb(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Builds the grass mesh for a chunk (positions relative to the chunk origin).
/// `blocked` are XZ circles (centre, radius) where no grass grows (buildings).
fn build_grass(wg: &WorldGen, coord: ChunkCoord, blocked: &[(Vec2, f32)]) -> Option<Mesh> {
    let origin = coord.origin();
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut nor: Vec<[f32; 3]> = Vec::new();
    let mut col: Vec<[f32; 4]> = Vec::new();
    // Plain surface; blade tips sway in the wind (see shaders/sway.wesl).
    let mut sway: Vec<[f32; 2]> = Vec::new();
    let spacing = 0.8;
    let cells = (CHUNK_SIZE / spacing) as i32;
    for cz in 0..cells {
        for cx in 0..cells {
            let mut rng = Pcg32::new(hash_coords(wg.seed(), coord.x * cells + cx, coord.z * cells + cz, 0x6A55));
            let x = origin.x + (cx as f32 + rng.next_f32()) * spacing;
            let z = origin.y + (cz as f32 + rng.next_f32()) * spacing;
            // Cheap rejection first: patchy distribution.
            let patch = wg.color_variation(x * 0.7, z * 0.7);
            let s = wg.sample(x, z);
            let d = density(s.biome) * (0.4 + patch * 1.2);
            if rng.next_f32() > d || s.height < WATER_LEVEL + 0.3 {
                continue;
            }
            if blocked.iter().any(|(c, r)| c.distance(Vec2::new(x, z)) < *r) || wg.ruins().clear_ground(x, z) {
                continue;
            }
            let n = wg.ground_normal(x, z);
            if n.y < 0.8 {
                continue;
            }
            let y = wg.ground_height(x, z);
            let g = s.biome.ground_color();
            let dry = matches!(s.biome, Biome::Desert | Biome::Coastal | Biome::RockyMountains);
            // Matched to the photographic ground textures: darker roots, muted tips.
            let base = if dry { [g[0] * 0.8, g[1] * 0.75, g[2] * 0.6] } else { [g[0] * 0.6, g[1] * 0.68, g[2] * 0.5] };
            let tip = if dry { [g[0] * 1.15, g[1] * 1.05, g[2] * 0.8] } else { [g[0] * 0.95, g[1] * 1.0, g[2] * 0.72] };
            let lin = |c: [f32; 3], k: f32| [srgb(c[0] * k).min(1.0), srgb(c[1] * k).min(1.0), srgb(c[2] * k).min(1.0), 1.0];
            let k = 0.85 + 0.3 * rng.next_f32();
            for b in 0..3 {
                let a = rng.range(0.0, std::f32::consts::TAU) + b as f32 * 2.1;
                let (dx, dz) = (a.cos() * 0.06, a.sin() * 0.06);
                let h = rng.range(0.25, 0.6) * if dry { 0.6 } else { 1.0 };
                let lean = Vec2::new(rng.range(-0.15, 0.15), rng.range(-0.15, 0.15));
                let p0 = [x - origin.x - dx, y, z - origin.y - dz];
                let p1 = [x - origin.x + dx, y, z - origin.y + dz];
                let p2 = [x - origin.x + lean.x, y + h, z - origin.y + lean.y];
                // Upward-facing normals light grass like the ground beneath it.
                for (p, c, w) in [(p0, lin(base, k), 0.0), (p1, lin(base, k), 0.0), (p2, lin(tip, k), 0.5 + h)] {
                    pos.push(p);
                    nor.push([n.x, n.y, n.z]);
                    col.push(c);
                    sway.push([0.0, w]);
                }
            }
        }
    }
    if pos.is_empty() {
        return None;
    }
    let count = pos.len() as u32;
    // Both windings so blades are visible from either side.
    let mut idx = Vec::with_capacity(count as usize * 2);
    for t in (0..count).step_by(3) {
        idx.extend_from_slice(&[t, t + 1, t + 2, t, t + 2, t + 1]);
    }
    Some(
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
            // Bevy's standard material code expects UV_0 whenever UV_1 exists.
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32, 0.0]; sway.len()])
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, sway)
            .with_inserted_indices(Indices::U32(idx)),
    )
}

fn stream_grass(
    mut commands: Commands,
    mut streamer: ResMut<GrassStreamer>,
    world: Option<Res<GameWorld>>,
    settings: Res<ClientSettings>,
    structures: Res<ClientStructures>,
    material: Option<Res<ObjectMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    anchor: Query<&GlobalTransform, With<StreamingAnchor>>,
) {
    let (Some(world), Some(material)) = (world, material) else { return };
    let Ok(anchor) = anchor.single() else { return };
    let p = anchor.translation();
    let radius = grass_radius(settings.graphics.quality);
    // Rebuild nearby grass when buildings appear or disappear.
    let pieces = structures.buildings.piece_count();
    if pieces != streamer.structure_count {
        streamer.structure_count = pieces;
        streamer.revision += 1;
    }
    let rev = streamer.revision;
    let in_range = |c: ChunkCoord| c.center().distance(Vec2::new(p.x, p.z)) < radius + CHUNK_SIZE * 0.75;

    let stale: Vec<ChunkCoord> = streamer.loaded.keys().copied().filter(|c| !in_range(*c)).collect();
    for c in stale {
        if let Some((Some(e), _)) = streamer.loaded.remove(&c) {
            commands.entity(e).despawn();
        }
    }
    streamer.pending.retain(|c, _| in_range(*c));

    let center = ChunkCoord::from_world(p.x, p.z);
    let r = (radius / CHUNK_SIZE).ceil() as i32 + 1;
    for dz in -r..=r {
        for dx in -r..=r {
            let c = ChunkCoord::new(center.x + dx, center.z + dz);
            if radius <= 0.0 || !in_range(c) || streamer.pending.len() >= 2 {
                continue;
            }
            let fresh = streamer.loaded.get(&c).is_some_and(|l| l.1 == rev);
            if fresh || streamer.pending.contains_key(&c) {
                continue;
            }
            let wg = Arc::clone(&world.generator);
            let o = c.center();
            let blocked: Vec<(Vec2, f32)> = structures
                .buildings
                .near(Vec3::new(o.x, 0.0, o.y), CHUNK_SIZE)
                .flat_map(|b| {
                    b.pieces
                        .iter()
                        .filter(|q| q.slot.level() == 0)
                        .map(|q| {
                            let w = b.to_world(q.slot.local_base());
                            (Vec2::new(w.x, w.z), 2.3)
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            let task = AsyncComputeTaskPool::get().spawn(async move { build_grass(&wg, c, &blocked) });
            streamer.pending.insert(c, (rev, task));
        }
    }
    let mut done = Vec::new();
    for (c, (r, task)) in streamer.pending.iter_mut() {
        if let Some(mesh) = check_ready(task) {
            done.push((*c, *r, mesh));
        }
    }
    for (c, r, mesh) in done {
        streamer.pending.remove(&c);
        let entity = mesh.map(|m| {
            let o = c.origin();
            commands
                .spawn((
                    Mesh3d(meshes.add(m)),
                    MeshMaterial3d(material.0.clone()),
                    Transform::from_xyz(o.x, 0.0, o.y),
                    NotShadowCaster,
                    DespawnOnExit(AppState::InGame),
                ))
                .id()
        });
        if let Some((Some(old), _)) = streamer.loaded.insert(c, (entity, r)) {
            commands.entity(old).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grassland_grows_grass_and_snow_does_not() {
        let wg = WorldGen::new(corrosion_world::WorldSettings::default());
        let size = wg.size();
        let mut grass_chunk = None;
        let mut snow_chunk = None;
        for cz in 4..(size / CHUNK_SIZE) as i32 - 4 {
            for cx in 4..(size / CHUNK_SIZE) as i32 - 4 {
                let c = ChunkCoord::new(cx, cz);
                let b = wg.biome_at(c.center().x, c.center().y);
                if b == Biome::Grassland && grass_chunk.is_none() {
                    grass_chunk = Some(c);
                }
                if b == Biome::Snow && snow_chunk.is_none() {
                    snow_chunk = Some(c);
                }
            }
        }
        let g = build_grass(&wg, grass_chunk.unwrap(), &[]).expect("grass in grassland");
        assert!(g.count_vertices() > 3000, "only {} vertices", g.count_vertices());
        let blocked = build_grass(&wg, grass_chunk.unwrap(), &[(grass_chunk.unwrap().center(), 100.0)]);
        assert!(blocked.is_none(), "buildings must clear grass");
        let s = build_grass(&wg, snow_chunk.unwrap(), &[]);
        assert!(s.is_none_or(|m| m.count_vertices() < 300));
    }
}
