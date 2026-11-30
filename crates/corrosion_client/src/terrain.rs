//! Terrain chunk streaming: background mesh generation, LOD selection and
//! unloading of chunks that leave the view distance.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use corrosion_shared::{CHUNK_SIZE, ChunkCoord};
use corrosion_world::terrain::{TerrainMeshData, build_terrain_mesh};

use crate::AppState;
use crate::settings::{ClientSettings, Quality};
use crate::world::GameWorld;

pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/terrain.wesl");
        app.add_plugins(MaterialPlugin::<TerrainMaterialType>::default())
            .add_systems(Startup, create_terrain_material)
            .add_systems(OnEnter(AppState::InGame), reset_streamer)
            .add_systems(OnExit(AppState::InGame), reset_streamer)
            .add_systems(
                Update,
                (schedule_chunks, receive_chunks).chain().run_if(in_state(AppState::InGame)),
            );
    }
}

/// Point around which terrain is streamed (normally the camera).
#[derive(Component)]
pub struct StreamingAnchor;

#[derive(Resource)]
pub struct TerrainMaterial(pub Handle<TerrainMaterialType>);

/// The terrain material: `StandardMaterial` lit by Bevy's PBR pipeline, with a
/// custom fragment stage adding multi-scale detail and cliff strata.
pub type TerrainMaterialType = ExtendedMaterial<StandardMaterial, TerrainExtension>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TerrainExtension {
    /// z: macro variation scale (1/metres), w: normal map strength.
    #[uniform(100)]
    pub scales: Vec4,
    #[texture(101)]
    #[sampler(102)]
    pub noise: Handle<Image>,
    /// Photographic colour maps, one array layer per ground type.
    #[texture(103, dimension = "2d_array")]
    #[sampler(104)]
    pub albedo: Handle<Image>,
    #[texture(105, dimension = "2d_array")]
    #[sampler(106)]
    pub normals: Handle<Image>,
}

/// CC0 textures from ambientCG (see CREDITS.md), in layer order:
/// grass, forest floor, sand, rock, snow, mud.
const LAYER_COLOR: [&[u8]; 6] = [
    include_bytes!("../../../assets/textures/terrain/grass_color.jpg"),
    include_bytes!("../../../assets/textures/terrain/forest_color.jpg"),
    include_bytes!("../../../assets/textures/terrain/sand_color.jpg"),
    include_bytes!("../../../assets/textures/terrain/rock_color.jpg"),
    include_bytes!("../../../assets/textures/terrain/snow_color.jpg"),
    include_bytes!("../../../assets/textures/terrain/mud_color.jpg"),
];
const LAYER_NORMAL: [&[u8]; 6] = [
    include_bytes!("../../../assets/textures/terrain/grass_normal.jpg"),
    include_bytes!("../../../assets/textures/terrain/forest_normal.jpg"),
    include_bytes!("../../../assets/textures/terrain/sand_normal.jpg"),
    include_bytes!("../../../assets/textures/terrain/rock_normal.jpg"),
    include_bytes!("../../../assets/textures/terrain/snow_normal.jpg"),
    include_bytes!("../../../assets/textures/terrain/mud_normal.jpg"),
];

/// Decodes JPEG layers into one mip-mapped 2D array texture.
pub fn build_texture_array(layers: &[&[u8]], srgb: bool) -> Result<Image, String> {
    use bevy::image::{CompressedImageFormats, ImageType};
    use bevy::render::render_resource::{TextureDataOrder, TextureViewDescriptor, TextureViewDimension};
    let mut size = 0u32;
    let mut data = Vec::new();
    let mut mips = 0u32;
    for bytes in layers {
        let img = Image::from_buffer(bytes, ImageType::Extension("jpg"), CompressedImageFormats::NONE, srgb, ImageSampler::Default, RenderAssetUsages::RENDER_WORLD)
            .map_err(|e| e.to_string())?;
        let w = img.texture_descriptor.size.width;
        if img.texture_descriptor.size.height != w || !w.is_power_of_two() {
            return Err(format!("texture layers must be square powers of two, got {w}"));
        }
        if size == 0 {
            size = w;
        } else if size != w {
            return Err(format!("layer size mismatch: {w} vs {size}"));
        }
        let rgba = img.data.ok_or("decoded image has no data")?;
        // Mip chain by 2x2 box filtering (layer-major order).
        let mut level = rgba;
        let mut s = w;
        mips = 0;
        loop {
            data.extend_from_slice(&level);
            mips += 1;
            if s == 1 {
                break;
            }
            let ns = s / 2;
            let mut next = vec![0u8; (ns * ns * 4) as usize];
            for y in 0..ns {
                for x in 0..ns {
                    for c in 0..4 {
                        let p = |xx: u32, yy: u32| level[((yy * s + xx) * 4 + c) as usize] as u32;
                        let sum = p(2 * x, 2 * y) + p(2 * x + 1, 2 * y) + p(2 * x, 2 * y + 1) + p(2 * x + 1, 2 * y + 1);
                        next[((y * ns + x) * 4 + c) as usize] = (sum / 4) as u8;
                    }
                }
            }
            level = next;
            s = ns;
        }
    }
    let format = if srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm };
    let mut image = Image::new_uninit(
        Extent3d { width: size, height: size, depth_or_array_layers: layers.len() as u32 },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.data_order = TextureDataOrder::LayerMajor;
    image.texture_descriptor.mip_level_count = mips;
    image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    Ok(image)
}

impl MaterialExtension for TerrainExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://corrosion_client/shaders/terrain.wesl".into()
    }
}

struct LoadedChunk {
    entity: Entity,
    lod: u32,
}

/// Bookkeeping for streamed terrain chunks.
#[derive(Resource, Default)]
pub struct TerrainStreamer {
    loaded: HashMap<ChunkCoord, LoadedChunk>,
    pending: HashMap<ChunkCoord, (u32, Task<TerrainMeshData>)>,
    pub stats: StreamStats,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct StreamStats {
    pub loaded: usize,
    pub pending: usize,
    pub triangles: usize,
}

/// Desired LOD for a chunk at `dist` metres (centre to camera) or `None` if out of range.
pub fn desired_lod(dist: f32, render_distance: f32, quality: Quality) -> Option<u32> {
    if dist > render_distance + CHUNK_SIZE * 0.75 {
        return None;
    }
    // Higher presets keep detail further out.
    let scale: f32 = match quality {
        Quality::Low => 0.75,
        Quality::Medium => 1.0,
        Quality::High => 1.35,
        Quality::Ultra => 1.8,
    };
    Some(if dist < 100.0 * scale.max(1.0) {
        0
    } else if dist < 210.0 * scale {
        1
    } else if dist < 420.0 * scale {
        2
    } else {
        3
    })
}

fn reset_streamer(mut commands: Commands, streamer: Option<ResMut<TerrainStreamer>>) {
    if let Some(mut s) = streamer {
        for (_, chunk) in s.loaded.drain() {
            commands.entity(chunk.entity).try_despawn();
        }
        s.pending.clear();
    }
    commands.insert_resource(TerrainStreamer::default());
}

fn schedule_chunks(
    mut commands: Commands,
    mut streamer: ResMut<TerrainStreamer>,
    world: Option<Res<GameWorld>>,
    settings: Res<ClientSettings>,
    anchor: Query<&GlobalTransform, With<StreamingAnchor>>,
) {
    let Some(world) = world else { return };
    let Ok(anchor) = anchor.single() else { return };
    let pos = anchor.translation();
    let render_distance = settings.graphics.render_distance;
    let quality = settings.graphics.quality;
    let size = world.generator.size();

    // Unload chunks that are out of range (with hysteresis).
    let to_unload: Vec<ChunkCoord> = streamer
        .loaded
        .keys()
        .copied()
        .filter(|c| c.center().distance(Vec2::new(pos.x, pos.z)) > render_distance + CHUNK_SIZE * 1.75)
        .collect();
    for c in to_unload {
        if let Some(chunk) = streamer.loaded.remove(&c) {
            commands.entity(chunk.entity).despawn();
        }
    }
    streamer.pending.retain(|c, _| c.center().distance(Vec2::new(pos.x, pos.z)) <= render_distance + CHUNK_SIZE * 1.75);

    // Find chunks that need (re)building, nearest first.
    let radius = (render_distance / CHUNK_SIZE).ceil() as i32 + 1;
    let center = ChunkCoord::from_world(pos.x, pos.z);
    let max_chunk = (size / CHUNK_SIZE).ceil() as i32;
    let mut wanted: Vec<(f32, ChunkCoord, u32)> = Vec::new();
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let c = ChunkCoord::new(center.x + dx, center.z + dz);
            // One ring of ocean chunks beyond the map edge is enough; water hides the rest.
            if c.x < -1 || c.z < -1 || c.x > max_chunk || c.z > max_chunk {
                continue;
            }
            let dist = c.center().distance(Vec2::new(pos.x, pos.z));
            let Some(lod) = desired_lod(dist, render_distance, quality) else { continue };
            let current = streamer.loaded.get(&c).map(|l| l.lod);
            let pending = streamer.pending.get(&c).map(|p| p.0);
            if current != Some(lod) && pending != Some(lod) {
                wanted.push((dist, c, lod));
            }
        }
    }
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));

    let max_inflight = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    let pool = AsyncComputeTaskPool::get();
    for (_, coord, lod) in wanted {
        if streamer.pending.len() >= max_inflight {
            break;
        }
        let generator = Arc::clone(&world.generator);
        let task = pool.spawn(async move { build_terrain_mesh(&generator, coord, lod) });
        streamer.pending.insert(coord, (lod, task));
    }
    streamer.stats.pending = streamer.pending.len();
}

fn receive_chunks(
    mut commands: Commands,
    mut streamer: ResMut<TerrainStreamer>,
    mut meshes: ResMut<Assets<Mesh>>,
    material: Res<TerrainMaterial>,
) {
    let mut finished = Vec::new();
    for (coord, (lod, task)) in streamer.pending.iter_mut() {
        if let Some(data) = check_ready(task) {
            finished.push((*coord, *lod, data));
        }
    }
    for (coord, lod, data) in finished {
        streamer.pending.remove(&coord);
        let aabb = Aabb::from_min_max(
            Vec3::new(0.0, data.min_height, 0.0),
            Vec3::new(CHUNK_SIZE, data.max_height.max(data.min_height + 0.1), CHUNK_SIZE),
        );
        streamer.stats.triangles += data.indices.len() / 3;
        let mesh = meshes.add(to_bevy_mesh(data));
        let origin = coord.origin();
        let entity = commands
            .spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material.0.clone()),
                Transform::from_xyz(origin.x, 0.0, origin.y),
                aabb,
                DespawnOnExit(AppState::InGame),
                Name::new(format!("Terrain {},{} lod{}", coord.x, coord.z, lod)),
            ))
            .id();
        if let Some(old) = streamer.loaded.insert(coord, LoadedChunk { entity, lod }) {
            commands.entity(old.entity).despawn();
        }
    }
    streamer.stats.loaded = streamer.loaded.len();
}

fn to_bevy_mesh(d: TerrainMeshData) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, d.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, d.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, d.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, d.uv1)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, d.colors)
        .with_inserted_indices(Indices::U32(d.indices))
}

fn create_terrain_material(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<TerrainMaterialType>>,
) {
    let started = std::time::Instant::now();
    let noise = images.add(generate_detail_texture(256, 0xC0FF_EE11));
    let albedo = build_texture_array(&LAYER_COLOR, true).expect("embedded terrain colour maps are valid");
    let normals = build_texture_array(&LAYER_NORMAL, false).expect("embedded terrain normal maps are valid");
    info!("Built terrain texture arrays in {:?}", started.elapsed());
    let material = materials.add(ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.93, reflectance: 0.2, ..default() },
        // Macro tonal patches every 140 m; normal map strength 0.9.
        extension: TerrainExtension { scales: Vec4::new(0.0, 0.0, 1.0 / 140.0, 0.9), noise, albedo: images.add(albedo), normals: images.add(normals) },
    });
    commands.insert_resource(TerrainMaterial(material));
}

/// Tileable grayscale ground-detail texture with a full mip chain.
pub fn generate_detail_texture(size: u32, seed: u64) -> Image {
    let base = tileable_value_noise(size, seed);
    // Build mip chain by 2x2 box filtering.
    let mut levels: Vec<Vec<f32>> = vec![base];
    let mut s = size;
    while s > 1 {
        let prev = levels.last().expect("at least one level");
        let ns = s / 2;
        let mut next = vec![0.0; (ns * ns) as usize];
        for y in 0..ns {
            for x in 0..ns {
                let i = |xx: u32, yy: u32| prev[(yy * s + xx) as usize];
                next[(y * ns + x) as usize] =
                    0.25 * (i(2 * x, 2 * y) + i(2 * x + 1, 2 * y) + i(2 * x, 2 * y + 1) + i(2 * x + 1, 2 * y + 1));
            }
        }
        levels.push(next);
        s = ns;
    }
    let mip_count = levels.len() as u32;
    let mut data = Vec::new();
    for level in &levels {
        for &v in level {
            let b = (v.clamp(0.0, 1.0) * 255.0) as u8;
            data.extend_from_slice(&[b, b, b, 255]);
        }
    }
    let base_len = (size * size * 4) as usize;
    let mut image = Image::new(
        Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data[..base_len].to_vec(),
        // Linear: the shader treats it as data, not colour.
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = mip_count;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 4,
        ..default()
    });
    image
}

/// Multi-octave periodic value noise stretched to the full 0..1 range; the
/// terrain shader remaps it per layer.
fn tileable_value_noise(size: u32, seed: u64) -> Vec<f32> {
    use corrosion_shared::rng::Pcg32;
    let mut out = vec![0.0f32; (size * size) as usize];
    let mut rng = Pcg32::new(seed);
    let mut amp = 1.0;
    let mut total = 0.0;
    for cells in [8u32, 16, 32, 64, 128] {
        let grid: Vec<f32> = (0..cells * cells).map(|_| rng.next_f32()).collect();
        let g = |x: u32, y: u32| grid[((y % cells) * cells + (x % cells)) as usize];
        for y in 0..size {
            for x in 0..size {
                let fx = x as f32 * cells as f32 / size as f32;
                let fy = y as f32 * cells as f32 / size as f32;
                let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
                let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
                let sx = tx * tx * (3.0 - 2.0 * tx);
                let sy = ty * ty * (3.0 - 2.0 * ty);
                let a = g(x0, y0) + (g(x0 + 1, y0) - g(x0, y0)) * sx;
                let b = g(x0, y0 + 1) + (g(x0 + 1, y0 + 1) - g(x0, y0 + 1)) * sx;
                out[(y * size + x) as usize] += (a + (b - a) * sy) * amp;
            }
        }
        total += amp;
        amp *= 0.8;
    }
    for v in &mut out {
        let n = *v / total; // ~0.5 average
        *v = ((n - 0.25) / 0.5).clamp(0.0, 1.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lod_increases_with_distance() {
        let q = Quality::Medium;
        let mut last = 0;
        for d in [0.0, 50.0, 150.0, 300.0, 600.0] {
            let lod = desired_lod(d, 1000.0, q).unwrap();
            assert!(lod >= last);
            last = lod;
        }
        assert_eq!(desired_lod(5000.0, 600.0, q), None);
    }

    #[test]
    fn embedded_terrain_textures_decode_into_arrays() {
        let img = build_texture_array(&LAYER_COLOR, true).unwrap();
        assert_eq!(img.texture_descriptor.size.depth_or_array_layers, 6);
        assert_eq!(img.texture_descriptor.size.width, 1024);
        assert_eq!(img.texture_descriptor.mip_level_count, 11);
        let n = build_texture_array(&LAYER_NORMAL, false).unwrap();
        assert_eq!(n.texture_descriptor.size.width, 512);
        assert_eq!(n.texture_descriptor.format, TextureFormat::Rgba8Unorm);
    }

    #[test]
    fn detail_texture_has_full_mip_chain() {
        let img = generate_detail_texture(64, 1);
        assert_eq!(img.texture_descriptor.mip_level_count, 7);
        let expected: usize = (0..7).map(|l| (64usize >> l).pow(2) * 4).sum();
        assert_eq!(img.data.as_ref().unwrap().len(), expected);
    }
}
