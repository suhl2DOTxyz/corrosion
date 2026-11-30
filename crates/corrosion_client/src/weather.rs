//! Client side of the weather: follows the server's weather, decides what
//! falls where the player stands (rain, snow or nothing), draws precipitation,
//! wets surfaces, drifts clouds with the wind and throws lightning.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;
use corrosion_gameplay::weather::{Precipitation, Weather, precipitation};
use corrosion_network::ServerMessage;
use corrosion_shared::WATER_LEVEL;
use corrosion_shared::rng::Pcg32;

use crate::AppState;
use crate::audio::{PlaySfx, Sfx};
use crate::net::NetMessage;
use crate::player::PlayerCamera;
use crate::settings::{ClientSettings, Quality};
use crate::structures::ClientStructures;
use crate::world::GameWorld;

pub struct WeatherPlugin;

/// Runs before lighting, sky and audio read the weather.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WeatherUpdate;

impl Plugin for WeatherPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/rain.wesl");
        app.add_plugins(MaterialPlugin::<RainMaterial>::default())
            .init_resource::<WeatherState>()
            .add_systems(OnEnter(AppState::InGame), (reset, spawn_rain))
            .add_systems(
                Update,
                (receive, simulate, lightning, update_rain, wet_surfaces)
                    .chain()
                    .in_set(WeatherUpdate)
                    .run_if(in_state(AppState::InGame)),
            );
    }
}

/// Weather as experienced by the local player.
#[derive(Resource, Clone, Debug)]
pub struct WeatherState {
    /// Latest weather from the server.
    pub target: Weather,
    /// Smoothed weather used for visuals and sound.
    pub current: Weather,
    /// What falls at the camera's position.
    pub precipitation: Precipitation,
    /// Something built is overhead.
    pub sheltered: bool,
    /// Camera below the sea surface.
    pub underwater: bool,
    /// 0..1 how wet surfaces look (lags behind the rain, dries slowly).
    pub wetness: f32,
    /// Accumulated cloud drift (texture units).
    pub cloud_offset: Vec2,
    /// 0..1 brightness of the current lightning flash.
    pub flash: f32,
    /// Seconds until the next lightning strike may happen.
    next_strike: f32,
    /// Flicker pulses still to come in the current strike (time, strength).
    flicker: Vec<(f32, f32)>,
    /// Thunder waiting for its sound to arrive (seconds left, volume).
    thunder: Vec<(f32, f32)>,
    rng: Pcg32,
    /// Number of lightning strikes seen (diagnostics and tests).
    pub strikes: u32,
    /// Snap to the target on the next update (after joining).
    snap: bool,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            target: Weather::default(),
            current: Weather::default(),
            precipitation: Precipitation::Rain,
            sheltered: false,
            underwater: false,
            wetness: 0.0,
            cloud_offset: Vec2::ZERO,
            flash: 0.0,
            next_strike: 2.5,
            flicker: Vec::new(),
            thunder: Vec::new(),
            rng: Pcg32::new(0x7_4A11),
            strikes: 0,
            snap: true,
        }
    }
}

impl WeatherState {
    /// Precipitation intensity actually falling on the player (0 under a roof or in deserts).
    pub fn falling(&self) -> f32 {
        if self.precipitation == Precipitation::None || self.underwater {
            0.0
        } else {
            self.current.rain
        }
    }
}

fn reset(mut state: ResMut<WeatherState>) {
    *state = WeatherState::default();
}

fn receive(mut messages: MessageReader<NetMessage>, mut state: ResMut<WeatherState>) {
    for NetMessage(m) in messages.read() {
        match m {
            ServerMessage::WorldState { weather, .. } => {
                state.target = *weather;
                state.snap = true;
            }
            ServerMessage::Snapshot { weather, .. } => state.target = *weather,
            _ => {}
        }
    }
}

fn simulate(
    time: Res<Time>,
    mut state: ResMut<WeatherState>,
    world: Option<Res<GameWorld>>,
    structures: Res<ClientStructures>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
) {
    let dt = time.delta_secs();
    let target = state.target;
    if std::mem::take(&mut state.snap) {
        state.current = target;
        state.wetness = target.rain;
    } else {
        state.current.approach(&target, dt, 2.0);
    }
    let Ok(cam) = cam.single() else { return };
    let p = cam.translation();
    state.underwater = p.y < WATER_LEVEL;
    if let Some(world) = world {
        state.precipitation = precipitation(world.generator.biome_at(p.x, p.z), p.y);
    }
    state.sheltered = structures.index.raycast(p + Vec3::Y * 0.1, Vec3::Y, 30.0).is_some();
    // Surfaces soak up quickly and dry over a few minutes.
    let wet_goal = if state.precipitation == Precipitation::Rain { state.current.rain } else { 0.0 };
    let rate = if wet_goal > state.wetness { 0.15 } else { 0.006 };
    state.wetness += (wet_goal - state.wetness).clamp(-rate * dt, rate * dt);
    // Clouds drift with the wind (a texture unit is a few kilometres).
    let (wx, wz) = state.current.wind_vector();
    state.cloud_offset += Vec2::new(wx, wz) * dt * 0.0006;
}

/// Lightning flashes during storms, followed by thunder after the sound's travel time.
fn lightning(time: Res<Time>, mut state: ResMut<WeatherState>, mut sfx: MessageWriter<PlaySfx>) {
    let dt = time.delta_secs();
    let s = &mut *state;
    s.flash *= (-dt * 9.0).exp();
    let now = time.elapsed_secs();
    s.flicker.retain(|(at, strength)| {
        if now >= *at {
            s.flash = s.flash.max(*strength);
            false
        } else {
            true
        }
    });
    s.thunder.retain_mut(|(left, volume)| {
        *left -= dt;
        if *left <= 0.0 {
            sfx.write(PlaySfx::local(Sfx::Thunder).volume(*volume));
            false
        } else {
            true
        }
    });
    let storm = s.current.storm;
    if storm < 0.05 {
        return;
    }
    s.next_strike -= dt * storm;
    if s.next_strike > 0.0 {
        return;
    }
    s.next_strike = s.rng.range(6.0, 22.0);
    s.strikes += 1;
    // A main flash with one or two flickers.
    let distance = s.rng.range(300.0, 4000.0);
    let strength = (1.4 - distance / 4000.0).clamp(0.3, 1.0);
    s.flash = strength;
    for k in 1..=s.rng.below(3) {
        let at = now + k as f32 * s.rng.range(0.08, 0.18);
        let pulse = strength * s.rng.range(0.4, 0.9);
        s.flicker.push((at, pulse));
    }
    let volume = (1.2 - distance / 4500.0).clamp(0.25, 1.0);
    s.thunder.push((distance / 343.0, volume));
}

/// Precipitation drawn on camera-centred cylinders.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub struct RainMaterial {
    #[uniform(0)]
    pub params: RainParams,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct RainParams {
    /// x: intensity, y: time, z: 0 rain / 1 snow, w: layer seed.
    pub a: Vec4,
    /// xy: wind (m/s), z: columns per metre, w: visibility.
    pub b: Vec4,
    /// rgb: lit drop colour, a: opacity.
    pub color: Vec4,
}

impl Material for RainMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://corrosion_client/shaders/rain.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Seen from inside.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// One precipitation layer: radius in metres and whether a roof hides it.
#[derive(Component)]
struct RainLayer {
    radius: f32,
    index: u32,
}

const RAIN_RADII: [f32; 3] = [3.0, 7.5, 16.0];
/// Streak columns per metre for each layer: sparse up close, dense far away.
const RAIN_COLUMNS: [f32; 3] = [2.5, 5.0, 9.0];
const RAIN_HALF_HEIGHT: f32 = 12.0;

/// Open cylinder; uv.x = metres around (rounded to whole columns), uv.y = metres from centre.
fn cylinder_mesh(radius: f32, half_height: f32, columns_per_metre: f32) -> Mesh {
    let segments = 48u32;
    let around = (std::f32::consts::TAU * radius * columns_per_metre).round() / columns_per_metre;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    for i in 0..=segments {
        let f = i as f32 / segments as f32;
        let a = f * std::f32::consts::TAU;
        let (x, z) = (a.cos() * radius, a.sin() * radius);
        for y in [-half_height, half_height] {
            positions.push([x, y, z]);
            normals.push([-a.cos(), 0.0, -a.sin()]);
            uvs.push([f * around, y]);
        }
    }
    let mut indices = Vec::new();
    for i in 0..segments {
        let b = i * 2;
        indices.extend_from_slice(&[b, b + 1, b + 2, b + 1, b + 3, b + 2]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices))
}

fn spawn_rain(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<RainMaterial>>) {
    if std::env::var_os("CORROSION_PERF_NO_RAIN").is_some() {
        return;
    }
    for (index, radius) in RAIN_RADII.into_iter().enumerate() {
        commands.spawn((
            RainLayer { radius, index: index as u32 },
            Mesh3d(meshes.add(cylinder_mesh(radius, RAIN_HALF_HEIGHT, RAIN_COLUMNS[index]))),
            MeshMaterial3d(materials.add(RainMaterial { params: RainParams::default() })),
            Transform::default(),
            Visibility::Hidden,
            NoFrustumCulling,
            NotShadowCaster,
            NotShadowReceiver,
            DespawnOnExit(AppState::InGame),
            Name::new(format!("Precipitation {radius} m")),
        ));
    }
}

fn update_rain(
    time: Res<Time>,
    state: Res<WeatherState>,
    settings: Res<ClientSettings>,
    ambient: Res<GlobalAmbientLight>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut layers: Query<(&RainLayer, &mut Transform, &mut Visibility, &MeshMaterial3d<RainMaterial>)>,
    mut materials: ResMut<Assets<RainMaterial>>,
) {
    let Ok(cam) = cam.single() else { return };
    let intensity = state.falling();
    let snow = state.precipitation == Precipitation::Snow;
    // Low quality draws only the middle layer.
    let low = settings.graphics.quality == Quality::Low;
    // Drops are lit by the sky light (ambient brightness ~70 at night, ~275 at noon).
    let light = (ambient.brightness / 275.0).clamp(0.12, 1.0) + state.flash * 1.5;
    let (wx, wz) = state.current.wind_vector();
    for (layer, mut tf, mut vis, mat) in &mut layers {
        // A roof hides the nearest layers; walls hide the rest by depth.
        let hidden_by_roof = state.sheltered && layer.radius < 10.0;
        let show = intensity > 0.02 && !hidden_by_roof && (!low || layer.index == 1);
        *vis = if show { Visibility::Visible } else { Visibility::Hidden };
        if !show {
            continue;
        }
        tf.translation = cam.translation();
        if let Some(mut m) = materials.get_mut(&mat.0) {
            let (c, opacity) = if snow { (Vec3::splat(0.95 * light), 0.9) } else { (Vec3::new(0.72, 0.76, 0.82) * light, 0.26) };
            let cols = RAIN_COLUMNS[layer.index as usize];
            m.params = RainParams {
                a: Vec4::new(intensity, time.elapsed_secs() % 3600.0, if snow { 1.0 } else { 0.0 }, layer.index as f32 * 1.37 + 0.2),
                b: Vec4::new(wx, wz, cols, 1.0),
                color: c.extend(opacity),
            };
        }
    }
}

/// Darkens and glosses terrain and objects while they are wet, and applies
/// the texture detail level of the quality preset.
fn wet_surfaces(
    state: Res<WeatherState>,
    settings: Res<ClientSettings>,
    terrain: Option<Res<crate::terrain::TerrainMaterial>>,
    objects: Option<Res<crate::objects::ObjectMaterial>>,
    mut terrain_mats: ResMut<Assets<crate::terrain::TerrainMaterialType>>,
    mut object_mats: ResMut<Assets<crate::objects::ObjectMat>>,
    mut applied: Local<Option<(f32, f32, f32, f32)>>,
) {
    let wet = (state.wetness * 50.0).round() / 50.0;
    let detail = if settings.graphics.quality == Quality::Low { 0.0 } else { 1.0 };
    // Always a little breeze; storms bend trees hard.
    let wind = (state.current.wind / 14.0).clamp(0.08, 1.0);
    let dir = state.current.wind_dir;
    if let Some((w, d, s, a)) = *applied
        && (wet - w).abs() < 0.01
        && d == detail
        && (wind - s).abs() < 0.02
        && (dir - a).abs() < 0.03
    {
        return;
    }
    *applied = Some((wet, detail, wind, dir));
    if let Some(t) = terrain
        && let Some(mut m) = terrain_mats.get_mut(&t.0)
    {
        m.extension.scales.x = wet;
        m.extension.scales.y = detail;
    }
    if let Some(o) = objects
        && let Some(mut m) = object_mats.get_mut(&o.0)
    {
        m.extension.params.x = wet;
        m.extension.params.y = detail;
        m.extension.params.z = wind;
        m.extension.params.w = dir;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cylinder_columns_tile_seamlessly() {
        let m = cylinder_mesh(7.5, 12.0, RAIN_COLUMNS[1]);
        let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) = m.attribute(Mesh::ATTRIBUTE_UV_0) else { panic!("no uvs") };
        let around = uvs.last().unwrap()[0];
        // A whole number of columns fits around the circle, so the seam is invisible.
        let cols = around * RAIN_COLUMNS[1];
        assert!((cols - cols.round()).abs() < 1e-3, "{cols} columns");
    }

    #[test]
    fn nothing_falls_in_deserts_or_underwater() {
        let mut s = WeatherState { current: corrosion_gameplay::weather::WeatherPreset::Rain.weather(), ..Default::default() };
        assert!(s.falling() > 0.5);
        s.precipitation = Precipitation::None;
        assert_eq!(s.falling(), 0.0);
        s.precipitation = Precipitation::Rain;
        s.underwater = true;
        assert_eq!(s.falling(), 0.0);
    }
}
