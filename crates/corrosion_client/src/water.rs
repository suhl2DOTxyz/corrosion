//! The sea: an `ExtendedMaterial` over `StandardMaterial` so it keeps PBR sun
//! glints, shadows and fog, plus animated waves and a sky reflection driven by
//! the sky colours and the wind (`shaders/water.wesl`). A water-depth map of
//! the island, baked in the background, gives shallow turquoise water and
//! surf foam along the shores.

use bevy::light::NotShadowCaster;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use std::sync::{Arc, Mutex};

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use corrosion_shared::WATER_LEVEL;
use corrosion_world::WorldGen;

use crate::AppState;
use crate::environment::WaterSurface;

pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/water.wesl");
        app.add_plugins(MaterialPlugin::<WaterMat>::default())
            .add_systems(OnEnter(AppState::InGame), spawn_sea)
            .add_systems(Update, (update_sea.after(crate::environment::update_sky), bake_shore).run_if(in_state(AppState::InGame)));
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct WaterParams {
    pub zenith: Vec4,
    pub horizon: Vec4,
    /// xy: wind direction, z: choppiness, w: reflection strength.
    pub wind: Vec4,
    /// rgb: deep colour (linear), a: opacity looking straight down.
    pub deep: Vec4,
    /// x: 1 / world size (depth-map uv scale), y: metres of depth the map encodes
    /// (0 = no map yet: everything is deep water).
    pub shore: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct WaterExtension {
    #[uniform(100)]
    pub params: WaterParams,
    #[texture(101)]
    #[sampler(102)]
    pub noise: Handle<Image>,
    /// Water depth below the surface across the island (R, 0..`SHORE_DEPTH` m).
    #[texture(103)]
    #[sampler(104)]
    pub depth: Handle<Image>,
}

impl MaterialExtension for WaterExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://corrosion_client/shaders/water.wesl".into()
    }
}

pub type WaterMat = ExtendedMaterial<StandardMaterial, WaterExtension>;

#[derive(Resource, Clone)]
pub struct SeaMaterial(pub Handle<WaterMat>);

fn spawn_sea(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<WaterMat>>, mut images: ResMut<Assets<Image>>) {
    if std::env::var_os("CORROSION_PERF_NO_WATER").is_some() {
        return;
    }
    let noise = images.add(crate::terrain::generate_detail_texture(256, 0x5EA_5EA));
    let depth = images.add(depth_image(1, vec![255; 4]));
    let material = materials.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::srgba(0.05, 0.18, 0.21, 0.8),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.07,
            reflectance: 0.5,
            ..default()
        },
        extension: WaterExtension { params: WaterParams { deep: Vec4::new(0.012, 0.05, 0.06, 0.78), ..default() }, noise, depth },
    });
    commands.insert_resource(SeaMaterial(material.clone()));
    commands.spawn((
        WaterSurface,
        Mesh3d(meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(4000.0)))),
        MeshMaterial3d(material),
        Transform::from_xyz(0.0, WATER_LEVEL, 0.0),
        NotShadowCaster,
        DespawnOnExit(AppState::InGame),
        Name::new("Sea"),
    ));
}

fn lin(c: Vec3) -> Vec4 {
    let l = Color::srgb(c.x, c.y, c.z).to_linear();
    Vec4::new(l.red, l.green, l.blue, 1.0)
}

fn update_sea(
    look: Res<crate::sky::SkyLook>,
    weather: Res<crate::weather::WeatherState>,
    sea: Option<Res<SeaMaterial>>,
    mut materials: ResMut<Assets<WaterMat>>,
) {
    let Some(sea) = sea else { return };
    let Some(mut m) = materials.get_mut(&sea.0) else { return };
    let w = weather.current;
    let (wx, wz) = w.wind_vector();
    let dir = Vec2::new(wx, wz).normalize_or(Vec2::X);
    // Calm water is glassy; storms whip it up and dull the reflection.
    let chop = ((w.wind - 2.0) / 12.0).clamp(0.0, 1.0);
    let reflect = 0.9 - 0.4 * w.rain;
    // Overcast seas turn grey-green.
    let deep = Vec3::new(0.012, 0.05, 0.06).lerp(Vec3::new(0.03, 0.045, 0.05), w.clouds * 0.6);
    let shore = m.extension.params.shore;
    m.extension.params = WaterParams {
        zenith: lin(look.zenith),
        horizon: lin(look.horizon),
        wind: Vec4::new(dir.x, dir.y, chop, reflect),
        deep: deep.extend(0.78),
        shore,
    };
}

/// Depth-map resolution (square, over the whole world).
const SHORE_PX: usize = 1024;
/// Depths from 0 to this many metres are encoded; deeper water reads as deep.
pub const SHORE_DEPTH: f32 = 8.0;

/// Water depth below the sea surface for every texel (0 on land), as RGBA bytes.
pub fn bake_depth(wg: &WorldGen, px: usize) -> Vec<u8> {
    let scale = wg.size() / px as f32;
    let mut out = vec![0u8; px * px * 4];
    for y in 0..px {
        for x in 0..px {
            let h = wg.ground_height((x as f32 + 0.5) * scale, (y as f32 + 0.5) * scale);
            let d = ((WATER_LEVEL - h) / SHORE_DEPTH).clamp(0.0, 1.0);
            let i = (y * px + x) * 4;
            out[i] = (d * 255.0).round() as u8;
            out[i + 3] = 255;
        }
    }
    out
}

fn depth_image(px: usize, bytes: Vec<u8>) -> Image {
    let mut img = Image::new(
        Extent3d { width: px as u32, height: px as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    img
}

/// Bakes the depth map once per world on a background thread.
#[derive(Default)]
struct ShoreBake {
    seed: Option<(u64, u32)>,
    pending: Option<Arc<Mutex<Option<Vec<u8>>>>>,
    depth: Option<Handle<Image>>,
    material: Option<Handle<WaterMat>>,
}

fn bake_shore(
    world: Option<Res<crate::world::GameWorld>>,
    sea: Option<Res<SeaMaterial>>,
    mut materials: ResMut<Assets<WaterMat>>,
    mut images: ResMut<Assets<Image>>,
    mut bake: Local<ShoreBake>,
) {
    let (Some(world), Some(sea)) = (world, sea) else { return };
    let key = (world.generator.seed(), world.generator.size() as u32);
    if bake.seed != Some(key) {
        bake.seed = Some(key);
        bake.depth = None;
        bake.material = Some(sea.0.clone());
        let generator = Arc::clone(&world.generator);
        let slot = Arc::new(Mutex::new(None));
        bake.pending = Some(Arc::clone(&slot));
        std::thread::spawn(move || {
            let bytes = bake_depth(&generator, SHORE_PX);
            if let Ok(mut s) = slot.lock() {
                *s = Some(bytes);
            }
        });
        // Until it is ready the old map would be wrong: show deep water everywhere.
        if let Some(mut m) = materials.get_mut(&sea.0) {
            m.extension.params.shore = Vec4::ZERO;
        }
        return;
    }
    if bake.material.as_ref() != Some(&sea.0) {
        bake.material = Some(sea.0.clone());
        if let Some(depth) = &bake.depth
            && let Some(mut m) = materials.get_mut(&sea.0)
        {
            m.extension.depth = depth.clone();
            m.extension.params.shore = Vec4::new(1.0 / world.generator.size(), SHORE_DEPTH, 0.0, 0.0);
        }
    }
    let Some(slot) = &bake.pending else { return };
    let Some(bytes) = slot.lock().ok().and_then(|mut s| s.take()) else { return };
    bake.pending = None;
    let handle = images.add(depth_image(SHORE_PX, bytes));
    bake.depth = Some(handle.clone());
    if let Some(mut m) = materials.get_mut(&sea.0) {
        m.extension.depth = handle;
        m.extension.params.shore = Vec4::new(1.0 / world.generator.size(), SHORE_DEPTH, 0.0, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrosion_world::WorldSettings;

    #[test]
    fn depth_map_is_deep_offshore_and_dry_inland() {
        let wg = WorldGen::new(WorldSettings::default());
        let px = 64;
        let d = bake_depth(&wg, px);
        let at = |x: usize, y: usize| d[(y * px + x) * 4];
        assert_eq!(at(0, 0), 255, "map corner should be deep sea");
        let spawn = wg.size() / 2.0;
        let c = (spawn / wg.size() * px as f32) as usize;
        let land = wg.ground_height(spawn, spawn) > WATER_LEVEL;
        assert_eq!(at(c, c) == 0, land, "centre texel vs terrain");
        assert!(d.iter().step_by(4).any(|v| (1..255).contains(v)), "no shallow water anywhere");
    }
}
