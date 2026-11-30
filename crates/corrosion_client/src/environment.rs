//! Sky, sun, fog, water and the camera rig. Visual quality settings are
//! applied here (shadows, anti-aliasing, view distance).

use bevy::anti_alias::fxaa::Fxaa;
use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, NotShadowCaster};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy::render::view::Msaa;
use corrosion_shared::WATER_LEVEL;

use crate::AppState;
use crate::player::PlayerCamera;
use crate::settings::{ClientSettings, Quality, ShadowQuality};
use crate::terrain::StreamingAnchor;

pub struct EnvironmentPlugin;

impl Plugin for EnvironmentPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(Color::srgb(0.06, 0.06, 0.07)))
            .insert_resource(GlobalAmbientLight { color: Color::WHITE, brightness: 250.0, ..default() })
            .init_resource::<TimeOfDay>()
            .add_systems(OnEnter(AppState::InGame), spawn_environment)
            .add_systems(OnExit(AppState::InGame), restore_menu_clear_color)
            .add_systems(
                Update,
                (advance_time, update_sky, sync_view_sun, follow_water, apply_graphics_settings)
                    .chain()
                    .run_if(in_state(AppState::InGame)),
            );
    }
}

/// In-game clock. `hours` runs 0..24.
#[derive(Resource, Clone, Copy, Debug)]
pub struct TimeOfDay {
    pub hours: f32,
    /// Real seconds per in-game day.
    pub day_length_secs: f32,
    pub paused: bool,
}

impl Default for TimeOfDay {
    fn default() -> Self {
        Self { hours: 9.0, day_length_secs: 45.0 * 60.0, paused: false }
    }
}

impl TimeOfDay {
    /// Sun direction (pointing from the sun towards the world).
    pub fn sun_direction(&self) -> Vec3 {
        corrosion_gameplay::environment::sun_direction(self.hours)
    }

    /// Sun elevation in `[-1, 1]` (sine of the angle above the horizon).
    pub fn sun_height(&self) -> f32 {
        corrosion_gameplay::environment::sun_height(self.hours)
    }
}

#[derive(Component)]
pub struct Sun;

#[derive(Component)]
pub struct Moon;

/// Shadowless sun copy that lights only the first-person view model.
#[derive(Component)]
pub struct ViewSun;

#[derive(Component)]
pub struct WaterSurface;

#[derive(Resource, Clone)]
pub struct WaterMaterial(pub Handle<StandardMaterial>);

fn spawn_environment(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    settings: Res<ClientSettings>,
) {
    let g = &settings.graphics;
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: g.fov_degrees.to_radians(),
            near: 0.05,
            far: g.render_distance + 400.0,
            ..default()
        }),
        DistanceFog {
            color: Color::srgb(0.7, 0.76, 0.82),
            directional_light_color: Color::srgba(1.0, 0.85, 0.6, 0.5),
            directional_light_exponent: 24.0,
            falloff: FogFalloff::Linear { start: g.render_distance * 0.35, end: g.render_distance },
        },
        PlayerCamera::default(),
        StreamingAnchor,
        Transform::from_xyz(0.0, 50.0, 0.0),
        DespawnOnExit(AppState::InGame),
        Name::new("Player Camera"),
    ));

    commands.spawn((
        Sun,
        DirectionalLight { illuminance: 10_000.0, shadow_maps_enabled: true, ..default() },
        Transform::default(),
        DespawnOnExit(AppState::InGame),
        Name::new("Sun"),
    ));
    // The held-item camera gets its own shadowless copy of the sun: lights on
    // a camera's layers cast shadow cascades for that camera, and rendering the
    // whole scene's cascades twice halved the frame rate on integrated GPUs.
    commands.spawn((
        ViewSun,
        DirectionalLight { illuminance: 10_000.0, shadow_maps_enabled: false, ..default() },
        Transform::default(),
        bevy::camera::visibility::RenderLayers::layer(crate::viewmodel::VIEW_LAYER),
        DespawnOnExit(AppState::InGame),
        Name::new("View-model sun"),
    ));
    commands.spawn((
        Moon,
        DirectionalLight {
            illuminance: 0.0,
            color: Color::srgb(0.62, 0.7, 1.0),
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::default(),
        bevy::camera::visibility::RenderLayers::from_layers(&[0, crate::viewmodel::VIEW_LAYER]),
        DespawnOnExit(AppState::InGame),
        Name::new("Moon"),
    ));

    let water_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.07, 0.22, 0.26, 0.78),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 0.06,
        reflectance: 0.6,
        ..default()
    });
    commands.insert_resource(WaterMaterial(water_mat.clone()));
    commands.spawn((
        WaterSurface,
        Mesh3d(meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(4000.0)))),
        MeshMaterial3d(water_mat),
        Transform::from_xyz(0.0, WATER_LEVEL, 0.0),
        NotShadowCaster,
        DespawnOnExit(AppState::InGame),
        Name::new("Sea"),
    ));
}

fn restore_menu_clear_color(mut clear: ResMut<ClearColor>) {
    clear.0 = Color::srgb(0.06, 0.06, 0.07);
}

fn advance_time(time: Res<Time>, mut tod: ResMut<TimeOfDay>) {
    if tod.paused {
        return;
    }
    tod.hours = (tod.hours + time.delta_secs() * 24.0 / tod.day_length_secs).rem_euclid(24.0);
}

fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn rgb(v: Vec3) -> Color {
    Color::srgb(v.x, v.y, v.z)
}

fn update_sky(
    tod: Res<TimeOfDay>,
    settings: Res<ClientSettings>,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut sun: Query<(&mut DirectionalLight, &mut Transform), (With<Sun>, Without<Moon>)>,
    mut moon: Query<(&mut DirectionalLight, &mut Transform), (With<Moon>, Without<Sun>)>,
    mut cam: Query<(&GlobalTransform, &mut DistanceFog), With<PlayerCamera>>,
) {
    let h = tod.sun_height();
    let day = smooth(-0.08, 0.25, h);
    let dusk = smooth(-0.15, 0.05, h) * (1.0 - smooth(0.05, 0.35, h));

    let night_sky = Vec3::new(0.018, 0.024, 0.045);
    let day_sky = Vec3::new(0.62, 0.72, 0.82);
    let dusk_sky = Vec3::new(0.86, 0.52, 0.32);
    let mut horizon = mix(night_sky, day_sky, day);
    horizon = mix(horizon, dusk_sky, dusk * 0.75);

    let dir = tod.sun_direction();
    if let Ok((mut light, mut tf)) = sun.single_mut() {
        light.illuminance = 11_000.0 * smooth(-0.02, 0.3, h);
        light.color = rgb(mix(Vec3::new(1.0, 0.98, 0.95), Vec3::new(1.0, 0.62, 0.36), dusk));
        *tf = Transform::IDENTITY.looking_to(dir, Vec3::Y);
    }
    if let Ok((mut light, mut tf)) = moon.single_mut() {
        light.illuminance = 900.0 * (1.0 - day);
        *tf = Transform::IDENTITY.looking_to(Vec3::new(-dir.x, dir.y.min(-0.4), -dir.z).normalize(), Vec3::Y);
    }
    ambient.brightness = 70.0 + 205.0 * day;
    ambient.color = rgb(mix(Vec3::new(0.5, 0.58, 0.85), Vec3::new(0.86, 0.9, 1.0), day));

    if let Ok((cam_tf, mut fog)) = cam.single_mut() {
        let rd = settings.graphics.render_distance;
        if cam_tf.translation().y < WATER_LEVEL {
            let water = Vec3::new(0.04, 0.16, 0.18) * (0.25 + 0.75 * day);
            fog.color = rgb(water);
            fog.falloff = FogFalloff::Linear { start: 0.0, end: 28.0 };
            clear.0 = rgb(water);
        } else {
            fog.color = rgb(horizon);
            fog.directional_light_color = rgb(mix(Vec3::new(1.0, 0.9, 0.7), Vec3::new(1.0, 0.55, 0.3), dusk))
                .with_alpha(0.35 * day);
            fog.falloff = FogFalloff::Linear { start: rd * 0.35, end: rd };
            clear.0 = rgb(horizon);
        }
    }
}

fn sync_view_sun(
    sun: Query<(&DirectionalLight, &Transform), (With<Sun>, Without<ViewSun>)>,
    mut view_sun: Query<(&mut DirectionalLight, &mut Transform), (With<ViewSun>, Without<Sun>)>,
) {
    let (Ok((s, st)), Ok((mut v, mut vt))) = (sun.single(), view_sun.single_mut()) else { return };
    v.illuminance = s.illuminance;
    v.color = s.color;
    *vt = *st;
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    corrosion_shared::math::smoothstep(e0, e1, x)
}

fn follow_water(
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut water: Query<&mut Transform, With<WaterSurface>>,
) {
    let (Ok(cam), Ok(mut tf)) = (cam.single(), water.single_mut()) else { return };
    let p = cam.translation();
    tf.translation.x = (p.x / 64.0).round() * 64.0;
    tf.translation.z = (p.z / 64.0).round() * 64.0;
}

/// Applies graphics settings when they change (and once on entering the game).
fn apply_graphics_settings(
    mut commands: Commands,
    settings: Res<ClientSettings>,
    mut applied: Local<Option<(crate::settings::GraphicsSettings, bool)>>,
    mut shadow_map: ResMut<DirectionalLightShadowMap>,
    cams: Query<Entity, With<PlayerCamera>>,
    view_cams: Query<Entity, With<crate::viewmodel::ViewCamera>>,
    mut projections: Query<&mut Projection, With<PlayerCamera>>,
    mut sun: Query<(Entity, &mut DirectionalLight), With<Sun>>,
) {
    let Ok(cam) = cams.single() else {
        *applied = None;
        return;
    };
    let g = &settings.graphics;
    let view_cam = view_cams.single().ok();
    // Re-apply when the settings change, and once more when the view-model camera appears.
    let key = (g.clone(), view_cam.is_some());
    if applied.as_ref() == Some(&key) {
        return;
    }
    *applied = Some(key);
    let msaa = if matches!(g.quality, Quality::High | Quality::Ultra) { Msaa::Sample4 } else { Msaa::Off };
    if let Some(v) = view_cam {
        commands.entity(v).insert(msaa);
    }

    match g.quality {
        Quality::Low => {
            commands.entity(cam).insert(Msaa::Off).remove::<Fxaa>();
        }
        Quality::Medium => {
            commands.entity(cam).insert((Msaa::Off, Fxaa::default()));
        }
        Quality::High | Quality::Ultra => {
            commands.entity(cam).insert(Msaa::Sample4).remove::<Fxaa>();
        }
    }
    if let Ok(mut p) = projections.single_mut()
        && let Projection::Perspective(pp) = &mut *p
    {
        pp.far = g.render_distance + 400.0;
    }

    if let Ok((sun_entity, mut light)) = sun.single_mut() {
        let (enabled, cascades, distance, first, size) = match g.shadows {
            ShadowQuality::Off => (false, 1, 50.0, 10.0, 512),
            ShadowQuality::Low => (true, 1, 45.0, 45.0, 1024),
            ShadowQuality::Medium => (true, 2, 90.0, 18.0, 2048),
            ShadowQuality::High => (true, 4, 180.0, 12.0, 2048),
        };
        light.shadow_maps_enabled = enabled;
        shadow_map.size = size;
        commands.entity(sun_entity).insert(
            CascadeShadowConfigBuilder {
                num_cascades: cascades,
                maximum_distance: distance,
                first_cascade_far_bound: first,
                ..default()
            }
            .build(),
        );
    }
    info!("Applied graphics settings: {:?}", g);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_is_up_at_noon_and_down_at_midnight() {
        let noon = TimeOfDay { hours: 12.0, ..default() };
        let midnight = TimeOfDay { hours: 0.0, ..default() };
        assert!(noon.sun_height() > 0.9);
        assert!(midnight.sun_height() < -0.9);
        let morning = TimeOfDay { hours: 6.0, ..default() };
        assert!(morning.sun_height().abs() < 0.05);
    }
}
