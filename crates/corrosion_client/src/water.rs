//! The sea: an `ExtendedMaterial` over `StandardMaterial` so it keeps PBR sun
//! glints, shadows and fog, plus animated waves and a sky reflection driven by
//! the sky colours and the wind (`shaders/water.wesl`).

use bevy::light::NotShadowCaster;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use corrosion_shared::WATER_LEVEL;

use crate::AppState;
use crate::environment::WaterSurface;

pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/water.wesl");
        app.add_plugins(MaterialPlugin::<WaterMat>::default())
            .add_systems(OnEnter(AppState::InGame), spawn_sea)
            .add_systems(Update, update_sea.after(crate::environment::update_sky).run_if(in_state(AppState::InGame)));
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
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct WaterExtension {
    #[uniform(100)]
    pub params: WaterParams,
    #[texture(101)]
    #[sampler(102)]
    pub noise: Handle<Image>,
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
    let material = materials.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::srgba(0.05, 0.18, 0.21, 0.8),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.07,
            reflectance: 0.5,
            ..default()
        },
        extension: WaterExtension { params: WaterParams { deep: Vec4::new(0.012, 0.05, 0.06, 0.78), ..default() }, noise },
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
    m.extension.params = WaterParams {
        zenith: lin(look.zenith),
        horizon: lin(look.horizon),
        wind: Vec4::new(dir.x, dir.y, chop, reflect),
        deep: deep.extend(0.78),
    };
}
