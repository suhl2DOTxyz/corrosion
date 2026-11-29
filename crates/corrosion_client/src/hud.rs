//! In-game HUD: crosshair and the F3 debug overlay.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use corrosion_shared::ChunkCoord;

use crate::AppState;
use crate::environment::TimeOfDay;
use crate::player::{LocalPlayer, Motor};
use crate::objects::ObjectStreamer;
use crate::terrain::TerrainStreamer;
use crate::ui::{text, theme};
use crate::world::GameWorld;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DebugOverlay>()
            .add_systems(OnEnter(AppState::InGame), spawn_hud)
            .add_systems(Update, (toggle_debug, update_debug).run_if(in_state(AppState::InGame)));
    }
}

#[derive(Resource)]
pub struct DebugOverlay {
    pub visible: bool,
}

impl Default for DebugOverlay {
    fn default() -> Self {
        Self { visible: true }
    }
}

#[derive(Component)]
struct DebugText;

fn spawn_hud(mut commands: Commands) {
    // Crosshair.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        DespawnOnExit(AppState::InGame),
        children![(
            Node { width: px(4), height: px(4), border_radius: BorderRadius::MAX, ..default() },
            BackgroundColor(Color::srgba(0.95, 0.92, 0.88, 0.85)),
        )],
    ));
    commands.spawn((
        text("", 13.0, theme::TEXT),
        Node {
            position_type: PositionType::Absolute,
            top: px(8),
            left: px(8),
            padding: UiRect::axes(px(8), px(5)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
        DebugText,
        DespawnOnExit(AppState::InGame),
    ));
}

fn toggle_debug(keys: Res<ButtonInput<KeyCode>>, mut overlay: ResMut<DebugOverlay>) {
    if keys.just_pressed(KeyCode::F3) {
        overlay.visible = !overlay.visible;
    }
}

fn update_debug(
    overlay: Res<DebugOverlay>,
    diagnostics: Res<DiagnosticsStore>,
    world: Option<Res<GameWorld>>,
    streamer: Option<Res<TerrainStreamer>>,
    objects: Option<Res<ObjectStreamer>>,
    tod: Res<TimeOfDay>,
    player: Query<&Motor, With<LocalPlayer>>,
    mut q: Query<(&mut Text, &mut Visibility), With<DebugText>>,
    mut timer: Local<f32>,
    time: Res<Time>,
) {
    let Ok((mut t, mut vis)) = q.single_mut() else { return };
    *vis = if overlay.visible { Visibility::Inherited } else { Visibility::Hidden };
    *timer -= time.delta_secs();
    if !overlay.visible || *timer > 0.0 {
        return;
    }
    *timer = 0.2;
    let fps = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|d| d.smoothed())
        .unwrap_or(0.0);
    let frame_ms = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FRAME_TIME)
        .and_then(|d| d.smoothed())
        .unwrap_or(0.0);
    let mut s = format!("CORROSION {}  |  {fps:.0} FPS ({frame_ms:.1} ms)\n", corrosion_shared::GAME_VERSION);
    if let (Ok(m), Some(w)) = (player.single(), world.as_ref()) {
        let p = m.state.position;
        let c = ChunkCoord::from_world(p.x, p.z);
        let sample = w.generator.sample(p.x, p.z);
        s += &format!(
            "pos {:.1} {:.1} {:.1}  chunk {},{}  {:?}\nbiome {}  temp {:.1} C  speed {:.1} m/s\n",
            p.x,
            p.y,
            p.z,
            c.x,
            c.z,
            m.state.mode,
            sample.biome.name(),
            w.generator.base_temperature_c(p.x, p.z),
            m.state.horizontal_speed(),
        );
    }
    if let Some(st) = streamer {
        s += &format!("terrain chunks {} (+{} building)", st.stats.loaded, st.stats.pending);
        if let Some(o) = objects {
            s += &format!("  object chunks {}", o.loaded_count());
        }
        s += "\n";
    }
    let h = tod.hours;
    s += &format!("time {:02}:{:02}  [F3] toggle", h as u32, ((h.fract()) * 60.0) as u32);
    t.0 = s;
}
