//! In-game HUD: crosshair, vitals, hotbar, prompts, feeds and the F3 debug overlay.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use corrosion_gameplay::survival::{COMFORT_MAX_C, COMFORT_MIN_C};
use corrosion_items::{ContainerId, SlotRef};
use corrosion_shared::ChunkCoord;

use crate::AppState;
use crate::environment::TimeOfDay;
use crate::game_state::LocalState;
use crate::interaction::{LookTarget, SwingState};
use crate::net::{Data, Session};
use crate::objects::ObjectStreamer;
use crate::player::{LocalPlayer, Motor};
use crate::slots::spawn_slot;
use crate::terrain::TerrainStreamer;
use crate::ui::{text, theme};
use crate::world::GameWorld;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DebugOverlay>()
            .add_systems(OnEnter(AppState::InGame), spawn_hud)
            .add_systems(Update, (toggle_debug, update_debug, update_vitals, update_prompts, update_feeds, hide_hotbar_in_inventory, update_feedback).run_if(in_state(AppState::InGame)));
    }
}

#[derive(Resource, Default)]
pub struct DebugOverlay {
    pub visible: bool,
}

#[derive(Component)]
struct DebugText;

#[derive(Component, Clone, Copy)]
enum VitalBar {
    Health,
    Food,
    Water,
    Stamina,
}

#[derive(Component)]
struct VitalValue(VitalBar);

#[derive(Component)]
struct TemperatureText;

#[derive(Component)]
struct StatusText;

#[derive(Component)]
struct PromptText;

#[derive(Component)]
struct NodeBar;

#[derive(Component)]
struct NodeBarFill;

#[derive(Component)]
struct GainFeed;

#[derive(Component)]
struct NoticeFeed;

#[derive(Component)]
struct CraftIndicator;

#[derive(Component)]
struct Crosshair;

#[derive(Component)]
struct HitMarker;

#[derive(Component, Clone, Copy)]
enum DamageEdge {
    Left,
    Right,
    Full,
}

/// The HUD hotbar (hidden while the inventory screen shows its own copy).
#[derive(Component)]
struct HudHotbar;

fn hide_hotbar_in_inventory(menu: Res<State<crate::InGameMenu>>, mut q: Query<&mut Visibility, With<HudHotbar>>) {
    if !menu.is_changed() {
        return;
    }
    for mut v in &mut q {
        *v = if *menu.get() == crate::InGameMenu::Inventory { Visibility::Hidden } else { Visibility::Inherited };
    }
}

fn vital_row(parent: &mut ChildSpawnerCommands, bar: VitalBar, label: &str, color: Color) {
    parent
        .spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, height: px(20), margin: UiRect::bottom(px(3)), ..default() })
        .with_children(|row| {
            row.spawn((text(label, 12.0, theme::TEXT_DIM), Node { width: px(58), ..default() }));
            row.spawn((Node { width: px(170), height: px(14), ..default() }, BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55))))
                .with_children(|b| {
                    b.spawn((Node { width: percent(50), height: percent(100), ..default() }, BackgroundColor(color), bar));
                });
            row.spawn((text("", 12.0, theme::TEXT), Node { width: px(34), margin: UiRect::left(px(6)), ..default() }, VitalValue(bar)));
        });
}

fn spawn_hud(mut commands: Commands) {
    // Crosshair, interaction prompt and resource-node health bar.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_direction: FlexDirection::Column,
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(AppState::InGame),
        children![
            (
                Node { width: px(4), height: px(4), border_radius: BorderRadius::MAX, ..default() },
                BackgroundColor(Color::srgba(0.95, 0.92, 0.88, 0.85)),
                Crosshair,
            ),
            (
                Node {
                    position_type: PositionType::Absolute,
                    width: px(22),
                    height: px(22),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BorderColor::all(Color::NONE),
                HitMarker,
            ),
            (
                Node { position_type: PositionType::Absolute, top: percent(54), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() },
                children![
                    (text("", 16.0, theme::TEXT), PromptText),
                    (
                        Node { width: px(160), height: px(6), margin: UiRect::top(px(6)), display: Display::None, ..default() },
                        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
                        NodeBar,
                        children![(Node { width: percent(100), height: percent(100), ..default() }, BackgroundColor(theme::ACCENT), NodeBarFill)],
                    ),
                ],
            ),
        ],
    ));

    // Damage vignette: left, right and whole-screen tints.
    for (edge, node) in [
        (DamageEdge::Left, Node { position_type: PositionType::Absolute, left: px(0), top: px(0), width: percent(18), height: percent(100), ..default() }),
        (DamageEdge::Right, Node { position_type: PositionType::Absolute, right: px(0), top: px(0), width: percent(18), height: percent(100), ..default() }),
        (DamageEdge::Full, Node { position_type: PositionType::Absolute, left: px(0), top: px(0), width: percent(100), height: percent(100), ..default() }),
    ] {
        commands.spawn((Node { display: Display::None, ..node }, BackgroundColor(Color::NONE), edge, Pickable::IGNORE, DespawnOnExit(AppState::InGame)));
    }

    // Vitals, bottom right.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: px(20),
                bottom: px(20),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(10)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.05, 0.05, 0.55)),
            DespawnOnExit(AppState::InGame),
        ))
        .with_children(|p| {
            vital_row(p, VitalBar::Health, "HEALTH", Color::srgb(0.72, 0.2, 0.16));
            vital_row(p, VitalBar::Food, "FOOD", Color::srgb(0.78, 0.55, 0.18));
            vital_row(p, VitalBar::Water, "WATER", Color::srgb(0.2, 0.5, 0.78));
            vital_row(p, VitalBar::Stamina, "STAMINA", Color::srgb(0.62, 0.62, 0.5));
            p.spawn((text("", 13.0, theme::TEXT), TemperatureText, Node { margin: UiRect::top(px(4)), ..default() }));
            p.spawn((text("", 13.0, theme::BAD), StatusText));
        });

    // Hotbar, bottom centre.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: px(18),
                width: percent(100),
                justify_content: JustifyContent::Center,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::IGNORE,
            HudHotbar,
            DespawnOnExit(AppState::InGame),
        ))
        .with_children(|p| {
            p.spawn((text("", 13.0, theme::TEXT_DIM), CraftIndicator, Node { margin: UiRect::bottom(px(6)), ..default() }));
            p.spawn(Node { flex_direction: FlexDirection::Row, ..default() }).with_children(|row| {
                for i in 0..6 {
                    spawn_slot(row, SlotRef::new(ContainerId::Hotbar, i), true, Some(&format!("{}", i + 1)));
                }
            });
        });

    // Gains (left of the vitals) and notices (left side).
    commands.spawn((
        text("", 15.0, theme::GOOD),
        TextLayout::justify(Justify::Right),
        Node { position_type: PositionType::Absolute, right: px(24), bottom: px(190), ..default() },
        GainFeed,
        DespawnOnExit(AppState::InGame),
    ));
    commands.spawn((
        text("", 15.0, theme::TEXT),
        Node { position_type: PositionType::Absolute, left: px(20), bottom: px(120), max_width: px(520), ..default() },
        NoticeFeed,
        DespawnOnExit(AppState::InGame),
    ));

    commands.spawn((
        text("", 13.0, theme::TEXT),
        Node { position_type: PositionType::Absolute, top: px(8), left: px(8), padding: UiRect::axes(px(8), px(5)), ..default() },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
        DebugText,
        DespawnOnExit(AppState::InGame),
    ));
}

fn update_vitals(
    local: Res<LocalState>,
    mut bars: Query<(&VitalBar, &mut Node)>,
    mut values: Query<(&VitalValue, &mut Text), (Without<TemperatureText>, Without<StatusText>)>,
    mut temp: Query<(&mut Text, &mut TextColor), (With<TemperatureText>, Without<VitalValue>, Without<StatusText>)>,
    mut status: Query<&mut Text, (With<StatusText>, Without<VitalValue>, Without<TemperatureText>)>,
) {
    let v = &local.vitals;
    let get = |b: VitalBar| match b {
        VitalBar::Health => v.health,
        VitalBar::Food => v.food,
        VitalBar::Water => v.water,
        VitalBar::Stamina => v.stamina,
    };
    for (b, mut n) in &mut bars {
        n.width = percent(get(*b).clamp(0.0, 100.0));
    }
    for (b, mut t) in &mut values {
        t.0 = format!("{:.0}", get(b.0).max(0.0));
    }
    if let Ok((mut t, mut c)) = temp.single_mut() {
        t.0 = format!("TEMP {:+.0} °C", v.feels_like_c);
        c.0 = if v.feels_like_c < COMFORT_MIN_C {
            Color::srgb(0.5, 0.7, 1.0)
        } else if v.feels_like_c > COMFORT_MAX_C {
            Color::srgb(1.0, 0.55, 0.2)
        } else {
            theme::TEXT
        };
    }
    if let Ok(mut t) = status.single_mut() {
        let mut s = Vec::new();
        if v.bleeding > 0.0 {
            s.push("BLEEDING");
        }
        if v.feels_like_c < COMFORT_MIN_C - 3.0 {
            s.push("COLD");
        }
        if v.feels_like_c > COMFORT_MAX_C + 4.0 {
            s.push("OVERHEATING");
        }
        if v.wetness > 0.3 {
            s.push("WET");
        }
        if v.food < 10.0 {
            s.push("STARVING");
        }
        if v.water < 10.0 {
            s.push("DEHYDRATED");
        }
        if v.exhausted {
            s.push("EXHAUSTED");
        }
        t.0 = s.join("  ");
    }
}

fn update_prompts(
    time: Res<Time>,
    target: Res<LookTarget>,
    local: Res<LocalState>,
    data: Res<Data>,
    swing: Res<SwingState>,
    mut prompt: Query<&mut Text, (With<PromptText>, Without<CraftIndicator>)>,
    mut bar: Query<&mut Node, (With<NodeBar>, Without<NodeBarFill>)>,
    mut fill: Query<&mut Node, (With<NodeBarFill>, Without<NodeBar>)>,
    mut craft: Query<&mut Text, (With<CraftIndicator>, Without<PromptText>)>,
    mut crosshair: Query<&mut Node, (With<Crosshair>, Without<NodeBar>, Without<NodeBarFill>)>,
) {
    let now = time.elapsed_secs_f64();
    let recent_hit = local.last_hit.filter(|(_, t)| now - t < 2.5);
    if let Ok(mut t) = prompt.single_mut() {
        t.0 = match (&target.prompt, &target.node) {
            (Some(p), _) => p.clone(),
            (None, Some(n)) => n.clone(),
            _ => String::new(),
        };
    }
    if let (Ok(mut b), Ok(mut f)) = (bar.single_mut(), fill.single_mut()) {
        match recent_hit {
            Some((frac, _)) if target.node.is_some() || frac <= 0.0 => {
                b.display = Display::Flex;
                f.width = percent(frac * 100.0);
            }
            _ => b.display = Display::None,
        }
    }
    if let Ok(mut c) = crosshair.single_mut() {
        // The crosshair pulses during a swing.
        let s = if swing.anim < 1.0 { 4.0 + (swing.anim * std::f32::consts::PI).sin() * 6.0 } else { 4.0 };
        c.width = px(s);
        c.height = px(s);
    }
    if let Ok(mut t) = craft.single_mut() {
        t.0 = match local.crafting.first() {
            Some(job) => {
                let recipe = data.0.recipes.get(job.recipe);
                let total = recipe.map_or(1.0, |r| r.time).max(0.01);
                let name = recipe.map_or("?", |r| data.0.items.get(r.output).name.as_str());
                let pct = (local.craft_progress / total * 100.0).clamp(0.0, 99.0);
                let queued: u32 = local.crafting.iter().map(|j| j.remaining as u32).sum();
                format!("CRAFTING {name}  {pct:.0}%  ({queued} queued)")
            }
            None => String::new(),
        };
    }
}

fn update_feeds(local: Res<LocalState>, mut gains: Query<&mut Text, (With<GainFeed>, Without<NoticeFeed>)>, mut notices: Query<&mut Text, (With<NoticeFeed>, Without<GainFeed>)>) {
    if !local.is_changed() {
        return;
    }
    if let Ok(mut t) = gains.single_mut() {
        t.0 = local.gains.iter().map(|g| g.text.clone()).collect::<Vec<_>>().join("\n");
    }
    if let Ok(mut t) = notices.single_mut() {
        t.0 = local.feed.iter().map(|g| g.text.clone()).collect::<Vec<_>>().join("\n");
    }
}

fn update_feedback(
    fb: Res<crate::viewmodel::Feedback>,
    mut marker: Query<&mut BorderColor, With<HitMarker>>,
    mut edges: Query<(&DamageEdge, &mut BackgroundColor, &mut Node)>,
) {
    if let Ok(mut b) = marker.single_mut() {
        let a = (fb.hit / 0.25).clamp(0.0, 1.0);
        let c = if fb.kill { Color::srgba(0.95, 0.2, 0.15, a) } else { Color::srgba(1.0, 1.0, 1.0, a * 0.9) };
        b.set_all(c);
    }
    for (edge, mut bg, mut node) in &mut edges {
        let strength = match edge {
            DamageEdge::Left => fb.damage * (-fb.damage_dir).max(0.0),
            DamageEdge::Right => fb.damage * fb.damage_dir.max(0.0),
            DamageEdge::Full => fb.damage * 0.25,
        };
        // Do not blend invisible full-screen quads every frame.
        let display = if strength > 0.01 { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        bg.0 = Color::srgba(0.7, 0.05, 0.02, (strength * 0.5).min(0.5));
    }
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
    session: Option<Res<Session>>,
    client: Option<Res<bevy_renet::RenetClient>>,
    tod: Res<TimeOfDay>,
    player: Query<&Motor, With<LocalPlayer>>,
    mut q: Query<(&mut Text, &mut Node), With<DebugText>>,
    mut timer: Local<f32>,
    time: Res<Time>,
) {
    let Ok((mut t, mut node)) = q.single_mut() else { return };
    node.display = if overlay.visible { Display::Flex } else { Display::None };
    *timer -= time.delta_secs();
    if !overlay.visible || *timer > 0.0 {
        return;
    }
    *timer = 0.2;
    let fps = diagnostics.get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|d| d.smoothed()).unwrap_or(0.0);
    let frame_ms = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME).and_then(|d| d.smoothed()).unwrap_or(0.0);
    let mut s = format!("CORROSION {}  |  {fps:.0} FPS ({frame_ms:.1} ms)\n", corrosion_shared::GAME_VERSION);
    if let (Ok(m), Some(w)) = (player.single(), world.as_ref()) {
        let p = m.state.position;
        let c = ChunkCoord::from_world(p.x, p.z);
        let sample = w.generator.sample(p.x, p.z);
        s += &format!(
            "pos {:.1} {:.1} {:.1}  chunk {},{}  {:?}\nbiome {}  air {:.1} C  speed {:.1} m/s\n",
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
    if let (Some(sess), Some(c)) = (session, client) {
        s += &format!(
            "server {} {}  rtt {:.0} ms  loss {:.1}%\n",
            sess.addr,
            if sess.is_single_player() { "(local)" } else { "" },
            c.rtt() * 1000.0,
            c.packet_loss() * 100.0
        );
    }
    let h = tod.hours;
    s += &format!("time {:02}:{:02}  [F3] toggle", h as u32, (h.fract() * 60.0) as u32);
    t.0 = s;
}
