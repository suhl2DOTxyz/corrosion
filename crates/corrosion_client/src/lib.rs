//! The CORROSION game client.
//!
//! Plugins:
//! * [`settings`] / [`display`] — persistent configuration and window handling.
//! * [`menu`] / [`hud`] / [`ui`] — interface.
//! * [`world`] / [`terrain`] / [`environment`] — world view, streaming and atmosphere.
//! * [`player`] — local first-person controller.

pub mod autotest;
pub mod display;
pub mod environment;
pub mod hud;
pub mod menu;
pub mod models;
pub mod objects;
pub mod player;
pub mod settings;
pub mod terrain;
pub mod ui;
pub mod world;

use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::*;
use corrosion_world::WorldSettings;

use settings::ClientSettings;

/// Top-level application flow.
#[derive(States, Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppState {
    #[default]
    MainMenu,
    InGame,
}

/// Overlay menus while in game. Gameplay input only runs in `None`.
#[derive(SubStates, Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[source(AppState = AppState::InGame)]
pub enum InGameMenu {
    #[default]
    None,
    Paused,
}

/// Builds and runs the game client.
pub fn run() {
    let settings = ClientSettings::load();
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin { primary_window: Some(display::initial_window(&settings)), ..default() })
                .set(bevy::log::LogPlugin {
                    filter: "wgpu=error,naga=warn,bevy_render=info,corrosion=info".into(),
                    ..default()
                }),
        )
        .add_plugins(FrameTimeDiagnosticsPlugin::default())
        .insert_resource(settings)
        .init_state::<AppState>()
        .add_sub_state::<InGameMenu>()
        .add_plugins((
            display::DisplayPlugin,
            ui::UiThemePlugin,
            menu::MenuPlugin,
            hud::HudPlugin,
            terrain::TerrainPlugin,
            objects::ObjectRenderPlugin,
            environment::EnvironmentPlugin,
            player::PlayerPlugin,
            autotest::AutotestPlugin,
        ))
        .add_systems(OnEnter(AppState::InGame), start_session)
        .add_systems(OnExit(AppState::InGame), end_session)
        .run();
}

/// Starts a local session: creates the world and spawns the player.
fn start_session(mut commands: Commands) {
    let world = world::GameWorld::new(WorldSettings::default());
    let spawn = world.generator.find_spawn_point(0);
    info!(
        "Starting session: seed {} size {} m, spawn at {spawn}",
        world.generator.seed(),
        world.generator.size()
    );
    // Face the island centre.
    let center = world.generator.size() * 0.5;
    let to_center = Vec2::new(center - spawn.x, center - spawn.z);
    let yaw = (-to_center.x).atan2(-to_center.y);
    player::spawn_local_player(&mut commands, spawn + Vec3::Y * 0.5, yaw);
    commands.insert_resource(world);
}

fn end_session(mut commands: Commands) {
    commands.remove_resource::<world::GameWorld>();
}
