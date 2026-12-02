//! The CORROSION game client.
//!
//! Plugins:
//! * [`settings`] / [`display`] — persistent configuration and window handling.
//! * [`menu`] / [`hud`] / [`ui`] — interface.
//! * [`world`] / [`terrain`] / [`environment`] — world view, streaming and atmosphere.
//! * [`player`] — local first-person controller.

pub mod audio;
pub mod autotest;
pub mod actor_models;
pub mod browser;
pub mod building_tool;
pub mod chat;
pub mod container_ui;
pub mod display;
pub mod game_state;
pub mod grass;
pub mod explosives;
pub mod nametags;
pub mod environment;
pub mod hud;
pub mod icons;
pub mod item_models;
pub mod interaction;
pub mod inventory_ui;
pub mod keys;
pub mod map_ui;
pub mod menu;
pub mod models;
pub mod net;
pub mod objects;
pub mod player;
pub mod remote;
pub mod ruins_view;
pub mod settings;
pub mod settings_menu;
pub mod sky;
pub mod slots;
pub mod structure_models;
pub mod structures;
pub mod terrain;
pub mod trade_ui;
pub mod ui;
pub mod viewmodel;
pub mod water;
pub mod weakpoints;
pub mod weather;
pub mod world;

use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::*;

use settings::ClientSettings;

/// Top-level application flow.
#[derive(States, Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppState {
    #[default]
    MainMenu,
    /// Waiting for the server's welcome and initial world state.
    Connecting,
    InGame,
}

/// Overlay menus while in game. Mouse look only runs in `None`.
#[derive(SubStates, Default, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[source(AppState = AppState::InGame)]
pub enum InGameMenu {
    #[default]
    None,
    Paused,
    Inventory,
    Dead,
    /// Looking into a storage box / furnace / campfire.
    Container,
    /// Choosing which building piece to place.
    BuildMenu,
    /// Hammer actions on a building piece.
    Hammer,
    /// Typing a chat message.
    Chat,
    /// Trading with a village trader.
    Trade,
    /// Looking at the island map.
    Map,
}

/// Builds and runs the game client.
pub fn run() {
    if std::env::args().any(|a| a == "--eos-setup") {
        eos_setup();
        return;
    }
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
            keys::KeysPlugin,
            settings_menu::SettingsMenuPlugin,
            display::DisplayPlugin,
            ui::UiThemePlugin,
            menu::MenuPlugin,
            hud::HudPlugin,
            net::NetPlugin,
            game_state::GameStatePlugin,
            terrain::TerrainPlugin,
            objects::ObjectRenderPlugin,
            environment::EnvironmentPlugin,
            player::PlayerPlugin,
            autotest::AutotestPlugin,
        ))
        .add_plugins((
            icons::IconPlugin,
            slots::SlotsPlugin,
            interaction::InteractionPlugin,
            remote::RemotePlugin,
            inventory_ui::InventoryUiPlugin,
            structures::StructuresPlugin,
            building_tool::BuildingToolPlugin,
            container_ui::ContainerUiPlugin,
            chat::ChatPlugin,
            viewmodel::ViewModelPlugin,
            grass::GrassPlugin,
            audio::AudioPlugin,
        ))
        .add_plugins((weather::WeatherPlugin, sky::SkyPlugin, water::WaterPlugin, browser::BrowserPlugin, ruins_view::RuinsViewPlugin, trade_ui::TradeUiPlugin, map_ui::MapPlugin, explosives::ExplosivesPlugin, nametags::NameTagPlugin, weakpoints::WeakpointsPlugin))
        .add_systems(OnEnter(AppState::InGame), spawn_local_player)
        .init_resource::<QuitAfterMenu>()
        .add_systems(OnEnter(AppState::MainMenu), (end_session, quit_if_requested).chain().after(net::NetPlugin::end_connection_set()))
        .run();
}

/// Spawns our character where the server told us to be.
fn spawn_local_player(mut commands: Commands, session: Res<net::Session>, world: Option<Res<world::GameWorld>>) {
    let spawn = session.spawn.unwrap_or(Vec3::new(1024.0, 10.0, 1024.0));
    let yaw = world.map_or(0.0, |w| {
        let center = w.generator.size() * 0.5;
        (-(center - spawn.x)).atan2(-(center - spawn.z))
    });
    player::spawn_local_player(&mut commands, spawn, yaw);
}

/// Set by "Quit game" in the pause menu: leave the session (saving a
/// single-player world) and then exit.
#[derive(Resource, Default)]
pub struct QuitAfterMenu(pub bool);

fn quit_if_requested(quit: Res<QuitAfterMenu>, mut exit: MessageWriter<AppExit>) {
    if quit.0 {
        exit.write(AppExit::Success);
    }
}

fn end_session(mut commands: Commands) {
    commands.remove_resource::<world::GameWorld>();
}

/// `corrosion --eos-setup`: creates the private EOS credentials file (if
/// missing) and reports what is still needed.
fn eos_setup() {
    let Some(path) = corrosion_eos::Credentials::config_path() else {
        eprintln!("Cannot find the config directory (HOME is not set).");
        return;
    };
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(&path, corrosion_eos::CREDENTIALS_TEMPLATE) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                }
                println!("Created {}", path.display());
            }
            Err(e) => {
                eprintln!("Cannot write {}: {e}", path.display());
                return;
            }
        }
    }
    match corrosion_eos::check_available() {
        Ok(_) => println!("EOS is ready: credentials found and the SDK library is present."),
        Err(e) => println!("Not ready yet: {e}\nFill in {} (see docs/EOS.md).", path.display()),
    }
}
