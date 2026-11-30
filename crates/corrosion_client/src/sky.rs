//! Sky dome: a large sphere around the camera with a custom shader that draws
//! the colour gradient, sun, moon, stars and weather-driven clouds. Colours
//! come from `SkyLook`, which the environment computes together with the fog
//! and lights so everything stays consistent.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

use crate::AppState;
use crate::player::PlayerCamera;
use crate::settings::ClientSettings;

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/sky.wesl");
        app.add_plugins(MaterialPlugin::<SkyMaterial>::default())
            .init_resource::<SkyLook>()
            .add_systems(OnEnter(AppState::InGame), spawn_sky)
            .add_systems(Update, update_sky_dome.after(crate::environment::update_sky).run_if(in_state(AppState::InGame)));
    }
}

/// What the sky should look like this frame (colours are sRGB-authored).
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct SkyLook {
    pub zenith: Vec3,
    /// Equals the fog colour.
    pub horizon: Vec3,
    /// Unit vector towards the sun.
    pub sun_dir: Vec3,
    pub sun_visible: f32,
    pub sun_glow: Vec3,
    pub glow_strength: f32,
    /// Unit vector towards the moon.
    pub moon_dir: Vec3,
    pub moon_visible: f32,
    pub cloud_lit: Vec3,
    pub cloud_shade: Vec3,
    pub coverage: f32,
    /// How dark thick cloud cores get (rain clouds).
    pub darkness: f32,
    pub stars: f32,
    pub flash: f32,
    pub cloud_offset: Vec2,
    /// 0..1 fog or rain haze that washes the whole sky out.
    pub haze: f32,
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct SkyParams {
    pub zenith: Vec4,
    pub horizon: Vec4,
    pub sun_dir: Vec4,
    pub sun_color: Vec4,
    pub moon_dir: Vec4,
    pub cloud_lit: Vec4,
    pub cloud_shade: Vec4,
    pub misc: Vec4,
}

#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub struct SkyMaterial {
    #[uniform(0)]
    pub params: SkyParams,
    #[texture(1)]
    #[sampler(2)]
    pub noise: Handle<Image>,
}

impl Material for SkyMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://corrosion_client/shaders/sky.wesl".into()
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

#[derive(Component)]
pub struct SkyDome;

fn spawn_sky(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<SkyMaterial>>, mut images: ResMut<Assets<Image>>) {
    // Performance A/B switch (the clear colour then shows the horizon colour).
    if std::env::var_os("CORROSION_PERF_NO_SKY").is_some() {
        return;
    }
    let noise = images.add(crate::terrain::generate_detail_texture(256, 0x5C1_0D5));
    commands.spawn((
        SkyDome,
        Mesh3d(meshes.add(Sphere::new(1.0).mesh().uv(48, 24))),
        MeshMaterial3d(materials.add(SkyMaterial { params: SkyParams::default(), noise })),
        Transform::default(),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
        DespawnOnExit(AppState::InGame),
        Name::new("Sky dome"),
    ));
}

fn lin(c: Vec3) -> Vec3 {
    let l = Color::srgb(c.x, c.y, c.z).to_linear();
    Vec3::new(l.red, l.green, l.blue)
}

/// Distance of the dome: inside the far plane, beyond all terrain.
pub fn dome_radius(render_distance: f32) -> f32 {
    render_distance + 250.0
}

fn update_sky_dome(
    look: Res<SkyLook>,
    settings: Res<ClientSettings>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut dome: Query<(&mut Transform, &MeshMaterial3d<SkyMaterial>), With<SkyDome>>,
    mut materials: ResMut<Assets<SkyMaterial>>,
) {
    let (Ok(cam), Ok((mut tf, mat))) = (cam.single(), dome.single_mut()) else { return };
    tf.translation = cam.translation();
    tf.scale = Vec3::splat(dome_radius(settings.graphics.render_distance));
    let Some(mut m) = materials.get_mut(&mat.0) else { return };
    let l = &*look;
    m.params = SkyParams {
        zenith: lin(l.zenith).extend(l.haze),
        horizon: lin(l.horizon).extend(1.0),
        sun_dir: l.sun_dir.extend(l.sun_visible),
        sun_color: lin(l.sun_glow).extend(l.glow_strength),
        moon_dir: l.moon_dir.extend(l.moon_visible),
        cloud_lit: lin(l.cloud_lit).extend(l.coverage),
        cloud_shade: lin(l.cloud_shade).extend(l.darkness),
        misc: Vec4::new(l.cloud_offset.x, l.cloud_offset.y, l.stars, l.flash),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dome_sits_inside_the_far_plane() {
        // The camera's far plane is render distance + 400 m.
        for rd in [300.0, 600.0, 1200.0] {
            assert!(dome_radius(rd) > rd && dome_radius(rd) < rd + 400.0);
        }
    }
}
