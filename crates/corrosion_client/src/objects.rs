//! Streams merged, LOD'd meshes of natural objects per chunk.
//!
//! All objects of a chunk at a given LOD are merged into a single vertex
//! coloured mesh, so a whole forest chunk is one draw call. When an object is
//! removed (e.g. a tree is felled) only its chunk is rebuilt.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use corrosion_shared::{CHUNK_SIZE, ChunkCoord};

use crate::AppState;
use crate::models::{MeshBuilder, ModelLibrary, Surface};
use crate::settings::{ClientSettings, Quality};
use crate::terrain::StreamingAnchor;
use crate::world::{GameWorld, RemovedObjects};

pub struct ObjectRenderPlugin;

impl Plugin for ObjectRenderPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/surface.wesl");
        bevy::asset::embedded_asset!(app, "shaders/sway.wesl");
        app.add_plugins(MaterialPlugin::<ObjectMat>::default())
            .add_systems(Startup, setup_models)
            .add_systems(OnEnter(AppState::InGame), reset)
            .add_systems(OnExit(AppState::InGame), reset)
            .add_systems(Update, (schedule, receive).chain().run_if(in_state(AppState::InGame)));
    }
}

#[derive(Resource, Clone)]
pub struct Models(pub Arc<ModelLibrary>);

/// Photographic detail and normal maps for `Surface`s (see `surface.wesl`).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SurfaceExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub detail: Handle<Image>,
    #[texture(102, dimension = "2d_array")]
    #[sampler(103)]
    pub normals: Handle<Image>,
    /// x: rain wetness 0..1, y: normal maps on, z: wind strength 0..1, w: wind direction.
    #[uniform(104)]
    pub params: Vec4,
}

impl MaterialExtension for SurfaceExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://corrosion_client/shaders/surface.wesl".into()
    }

    /// Wind sway for vegetation (shadows stay still: the shadow pass uses the default vertex shader).
    fn vertex_shader() -> ShaderRef {
        "embedded://corrosion_client/shaders/sway.wesl".into()
    }
}

/// The shared material of every procedurally modelled mesh.
pub type ObjectMat = ExtendedMaterial<StandardMaterial, SurfaceExtension>;

#[derive(Resource, Clone)]
pub struct ObjectMaterial(pub Handle<ObjectMat>);

/// CC0 textures from ambientCG (see CREDITS.md), in `Surface::TEXTURED` order.
const SURFACE_DETAIL: [&[u8]; 7] = [
    include_bytes!("../../../assets/textures/surfaces/bark_detail.jpg"),
    include_bytes!("../../../assets/textures/surfaces/wood_detail.jpg"),
    include_bytes!("../../../assets/textures/surfaces/stone_detail.jpg"),
    include_bytes!("../../../assets/textures/surfaces/metal_detail.jpg"),
    include_bytes!("../../../assets/textures/surfaces/foliage_detail.jpg"),
    include_bytes!("../../../assets/textures/surfaces/cloth_detail.jpg"),
    include_bytes!("../../../assets/textures/surfaces/hide_detail.jpg"),
];
const SURFACE_NORMAL: [&[u8]; 7] = [
    include_bytes!("../../../assets/textures/surfaces/bark_normal.jpg"),
    include_bytes!("../../../assets/textures/surfaces/wood_normal.jpg"),
    include_bytes!("../../../assets/textures/surfaces/stone_normal.jpg"),
    include_bytes!("../../../assets/textures/surfaces/metal_normal.jpg"),
    include_bytes!("../../../assets/textures/surfaces/foliage_normal.jpg"),
    include_bytes!("../../../assets/textures/surfaces/cloth_normal.jpg"),
    include_bytes!("../../../assets/textures/surfaces/hide_normal.jpg"),
];
const _: () = assert!(Surface::TEXTURED.len() == SURFACE_DETAIL.len());

struct Loaded {
    entity: Option<Entity>,
    lod: u8,
    revision: u64,
}

#[derive(Resource, Default)]
pub struct ObjectStreamer {
    loaded: HashMap<ChunkCoord, Loaded>,
    pending: HashMap<ChunkCoord, (u8, u64, Task<MeshBuilder>)>,
    pub vertices: usize,
}

impl ObjectStreamer {
    pub fn loaded_count(&self) -> usize {
        self.loaded.len()
    }
}

fn setup_models(mut commands: Commands, mut materials: ResMut<Assets<ObjectMat>>, mut images: ResMut<Assets<Image>>) {
    let started = std::time::Instant::now();
    let lib = ModelLibrary::build();
    info!("Built object model library in {:?}", started.elapsed());
    commands.insert_resource(Models(Arc::new(lib)));
    let started = std::time::Instant::now();
    let detail = crate::terrain::build_texture_array(&SURFACE_DETAIL, true).expect("embedded surface detail maps are valid");
    let normals = crate::terrain::build_texture_array(&SURFACE_NORMAL, false).expect("embedded surface normal maps are valid");
    info!("Built surface texture arrays in {:?}", started.elapsed());
    commands.insert_resource(ObjectMaterial(materials.add(ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.88, reflectance: 0.12, ..default() },
        extension: SurfaceExtension { detail: images.add(detail), normals: images.add(normals), params: Vec4::new(0.0, 1.0, 0.0, 0.0) },
    })));
}

fn reset(mut commands: Commands, streamer: Option<ResMut<ObjectStreamer>>) {
    if let Some(mut s) = streamer {
        for (_, l) in s.loaded.drain() {
            if let Some(e) = l.entity {
                commands.entity(e).try_despawn();
            }
        }
        s.pending.clear();
    }
    commands.insert_resource(ObjectStreamer::default());
}

/// Object LOD for a chunk at `dist` metres.
pub fn object_lod(dist: f32, render_distance: f32, quality: Quality) -> Option<u8> {
    let s: f32 = match quality {
        Quality::Low => 0.7,
        Quality::Medium => 1.0,
        Quality::High => 1.4,
        Quality::Ultra => 1.9,
    };
    let max = render_distance.min(if quality == Quality::Low { 400.0 } else { f32::MAX });
    if dist > max + CHUNK_SIZE * 0.5 {
        None
    } else if dist < 110.0 * s {
        Some(0)
    } else if dist < 260.0 * s {
        Some(1)
    } else {
        Some(2)
    }
}

fn schedule(
    mut commands: Commands,
    mut streamer: ResMut<ObjectStreamer>,
    world: Option<Res<GameWorld>>,
    models: Res<Models>,
    removed: Res<RemovedObjects>,
    settings: Res<ClientSettings>,
    anchor: Query<&GlobalTransform, With<StreamingAnchor>>,
) {
    let Some(world) = world else { return };
    let Ok(anchor) = anchor.single() else { return };
    let pos = anchor.translation();
    let p2 = Vec2::new(pos.x, pos.z);
    let rd = settings.graphics.render_distance;
    let q = settings.graphics.quality;

    let unload: Vec<ChunkCoord> = streamer
        .loaded
        .keys()
        .copied()
        .filter(|c| object_lod(c.center().distance(p2) - CHUNK_SIZE, rd, q).is_none())
        .collect();
    for c in unload {
        if let Some(l) = streamer.loaded.remove(&c)
            && let Some(e) = l.entity
        {
            commands.entity(e).despawn();
        }
    }
    streamer.pending.retain(|c, _| object_lod(c.center().distance(p2) - CHUNK_SIZE, rd, q).is_some());

    let radius = (rd / CHUNK_SIZE).ceil() as i32 + 1;
    let center = ChunkCoord::from_world(pos.x, pos.z);
    let max_chunk = (world.generator.size() / CHUNK_SIZE).ceil() as i32;
    let mut wanted = Vec::new();
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let c = ChunkCoord::new(center.x + dx, center.z + dz);
            if c.x < 0 || c.z < 0 || c.x >= max_chunk || c.z >= max_chunk {
                continue;
            }
            let dist = c.center().distance(p2);
            let Some(lod) = object_lod(dist, rd, q) else { continue };
            let rev = removed.revision(c);
            let up_to_date = streamer.loaded.get(&c).is_some_and(|l| l.lod == lod && l.revision == rev);
            let in_flight = streamer.pending.get(&c).is_some_and(|p| p.0 == lod && p.1 == rev);
            if !up_to_date && !in_flight {
                // Rebuilds of nearby chunks (felled trees) jump the queue.
                let urgency = if streamer.loaded.contains_key(&c) && dist < 80.0 { -1.0 } else { dist };
                wanted.push((urgency, c, lod, rev));
            }
        }
    }
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let max_inflight = 6;
    let pool = AsyncComputeTaskPool::get();
    for (_, coord, lod, rev) in wanted {
        if streamer.pending.len() >= max_inflight {
            break;
        }
        let objects = Arc::clone(&world.objects);
        let lib = Arc::clone(&models.0);
        let hidden = removed.ids_in(coord);
        let task = pool.spawn(async move {
            let list = objects.chunk(coord);
            let origin = coord.origin();
            lib.merge_chunk(list.iter().filter(|o| !hidden.contains(&o.id)), Vec3::new(origin.x, 0.0, origin.y), lod)
        });
        streamer.pending.insert(coord, (lod, rev, task));
    }
}

fn receive(
    mut commands: Commands,
    mut streamer: ResMut<ObjectStreamer>,
    mut meshes: ResMut<Assets<Mesh>>,
    material: Res<ObjectMaterial>,
) {
    let mut done = Vec::new();
    for (c, (lod, rev, task)) in streamer.pending.iter_mut() {
        if let Some(m) = check_ready(task) {
            done.push((*c, *lod, *rev, m));
        }
    }
    for (coord, lod, revision, m) in done {
        streamer.pending.remove(&coord);
        let entity = if m.indices.is_empty() {
            None
        } else {
            streamer.vertices += m.positions.len();
            let origin = coord.origin();
            let mut e = commands.spawn((
                Mesh3d(meshes.add(to_mesh(m))),
                MeshMaterial3d(material.0.clone()),
                Transform::from_xyz(origin.x, 0.0, origin.y),
                DespawnOnExit(AppState::InGame),
                Name::new(format!("Objects {},{} lod{lod}", coord.x, coord.z)),
            ));
            // Distant object layers are outside every shadow cascade anyway.
            if lod >= 1 {
                e.insert(NotShadowCaster);
            }
            Some(e.id())
        };
        if let Some(old) = streamer.loaded.insert(coord, Loaded { entity, lod, revision })
            && let Some(e) = old.entity
        {
            commands.entity(e).despawn();
        }
    }
}

pub fn to_mesh(m: MeshBuilder) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, m.colors)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, m.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, m.surfaces)
        .with_inserted_indices(Indices::U32(m.indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_textures_decode() {
        let d = crate::terrain::build_texture_array(&SURFACE_DETAIL, true).unwrap();
        assert_eq!(d.texture_descriptor.size.depth_or_array_layers, Surface::TEXTURED.len() as u32);
        let n = crate::terrain::build_texture_array(&SURFACE_NORMAL, false).unwrap();
        assert_eq!(n.texture_descriptor.size.width, d.texture_descriptor.size.width);
    }

    #[test]
    fn meshes_carry_surface_attributes() {
        let lib = ModelLibrary::build();
        let mesh = to_mesh(lib.get(corrosion_world::objects::ObjectKind::PineTree, 0, 0).clone());
        assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_some());
        assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_1).is_some());
    }
}
