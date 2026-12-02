//! Automated end-to-end smoke test (`corrosion --autotest [out_dir]`) and F12 screenshots.
//!
//! The autotest starts a real single-player session (embedded server, real
//! UDP connection) in a throwaway save directory, drives the game through
//! simulated input, verifies gameplay results reported by the server, saves
//! screenshots and exits with a non-zero status if any check failed.

use std::path::PathBuf;

use bevy::asset::uuid::Uuid;
use bevy::camera::{NormalizedRenderTarget, RenderTarget};
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;
use corrosion_items::{ContainerId, SlotRef, WearSlot};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy_renet::RenetClient;
use corrosion_network::ClientMessage;
use corrosion_network::NetId;
use corrosion_gameplay::deployables::DeployableKind;
use corrosion_world::Biome;
use corrosion_world::objects::{ObjectClass, WorldObject};

use crate::game_state::LocalState;
use crate::net::{ConnectTarget, Data, PendingConnect, send};
use crate::player::{LocalPlayer, Look, Motor};
use crate::terrain::TerrainStreamer;
use crate::world::{GameWorld, RemovedObjects};
use crate::{AppState, InGameMenu};

pub struct AutotestPlugin;

impl Plugin for AutotestPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, f12_screenshot);
        if std::env::var_os("CORROSION_MENU_SHOT").is_some() {
            app.add_systems(Update, menu_shot.run_if(in_state(AppState::MainMenu)));
        }
        if let Some(out_dir) = autotest_dir() {
            app.insert_resource(Autotest { out_dir, ..default() })
                .add_systems(Startup, |mut commands: Commands| {
                    commands.spawn(TEST_POINTER);
                })
                .add_systems(Update, start_game.run_if(in_state(AppState::MainMenu)))
                .add_systems(Update, drive_ui.run_if(in_state(InGameMenu::Inventory)))
                .add_systems(Update, count_sounds)
                .add_systems(Update, other_player_check.run_if(in_state(AppState::InGame)))
                .add_systems(PostUpdate, log_foundation_preview.run_if(in_state(AppState::InGame)))
                .add_systems(PostUpdate, check_weakpoint_marker.run_if(in_state(AppState::InGame)))
                .add_systems(PostUpdate, check_rock_glint.run_if(in_state(AppState::InGame)))
                .add_systems(
                    PreUpdate,
                    (drive, dropped_item_animation_test)
                        .chain()
                        .after(bevy::input::InputSystems)
                        .run_if(in_state(AppState::InGame)),
                );
        }
    }
}

fn check_weakpoint_marker(mut commands: Commands, mut at: ResMut<Autotest>, markers: Query<&crate::weakpoints::WeakpointMarker>) {
    if at.step != 3 {
        return;
    }
    let Some(tree) = at.tree else { return };
    if at.timer >= 0.2 && at.done & (1 << 30) == 0 {
        at.done |= 1 << 30;
        let visible = markers.iter().any(|marker| marker.id == tree.id);
        at.check(!visible, "untouched tree has no weakpoint marker");
    }
    if at.timer >= 1.8 && at.done & (1 << 31) == 0 {
        at.done |= 1 << 31;
        let visible = markers.iter().any(|marker| marker.id == tree.id);
        at.check(visible, "weakpoint X marker appears after the first tree hit");
        if visible
            && let Some(path) = take_test_screenshot(&mut commands, &mut at, "weakpoint_tree")
        {
            info!("AUTOTEST screenshot {}", path.display());
        }
    }
}

fn check_rock_glint(mut commands: Commands, mut at: ResMut<Autotest>, markers: Query<&crate::weakpoints::WeakpointMarker>) {
    if at.step != 100 {
        return;
    }
    let Some(rock) = at.rock else { return };
    if at.timer >= 0.2 && at.done & (1 << 30) == 0 {
        at.done |= 1 << 30;
        at.check(!markers.iter().any(|marker| marker.id == rock.id), "untouched rock has no glint");
    }
    if at.timer >= 1.8 && at.done & (1 << 31) == 0 {
        at.done |= 1 << 31;
        let visible = markers.iter().any(|marker| marker.id == rock.id && marker.class == ObjectClass::Rock);
        at.check(visible, "mined rock shows a white glint");
        if visible
            && let Some(path) = take_test_screenshot(&mut commands, &mut at, "weakpoint_rock_glint")
        {
            info!("AUTOTEST screenshot {}", path.display());
        }
    }
}

fn log_foundation_preview(
    mut at: ResMut<Autotest>,
    build_tool: Res<crate::building_tool::BuildTool>,
    world: Option<Res<GameWorld>>,
    removed: Res<RemovedObjects>,
    structures: Res<crate::structures::ClientStructures>,
    player: Query<(&Motor, &Look), With<LocalPlayer>>,
    remotes: Query<&crate::remote::RemoteEntity, With<crate::remote::RemotePlayerView>>,
) {
    if at.step != 7 || at.timer < 0.4 || at.done & (1 << 2) != 0 {
        return;
    }
    let Ok((motor, look)) = player.single() else { return };
    at.done |= 1 << 2;
    let aim = build_tool.aim();
    let (player_blocked, object_blocked, object_blocker, deployable_blocked, player_ground, aim_ground) = if let Some(world) = world {
        let half = Vec3::new(corrosion_gameplay::building::CELL * 0.5 - 0.05, 0.6, corrosion_gameplay::building::CELL * 0.5 - 0.05);
        let center = aim + Vec3::Y * 0.2;
        let turn = std::f32::consts::PI / 12.0;
        let yaw = (look.yaw / turn).round() * turn + build_tool.rotation as f32 * std::f32::consts::FRAC_PI_2;
        let player_blocked = corrosion_gameplay::structures::cylinder_overlaps_box(motor.state.position, 0.3, 1.7, center, half, yaw)
            || remotes.iter().any(|r| corrosion_gameplay::structures::cylinder_overlaps_box(r.position, 0.3, 1.7, center, half, yaw));
        let mut object_blocked = false;
        let mut object_blocker = None;
        let r = half.length();
        world.objects.for_each_in(center - Vec3::splat(r), center + Vec3::splat(r), |object| {
            if removed.contains(object.id) {
                return;
            }
            let (base, radius, height) = match object.collider() {
                Some(corrosion_world::collision::Shape::Cylinder { base, radius, height }) => (base, radius, height),
                Some(corrosion_world::collision::Shape::Sphere { center, radius }) => (center - Vec3::Y * radius, radius * 0.8, radius * 2.0),
                _ => return,
            };
            if corrosion_gameplay::structures::cylinder_overlaps_box(base, radius, height, center, half, yaw) {
                object_blocked = true;
                object_blocker = Some(format!("{:?} {:?} at {:?}", object.kind.class(), object.id, object.position));
            }
        });
        let deployable_blocked = structures.deployables.values().any(|d| {
            let h = d.kind.half_extents();
            !d.kind.is_door()
                && d.position.distance(center) < r + h.length()
                && corrosion_gameplay::structures::cylinder_overlaps_box(d.position, h.x.max(h.z), h.y * 2.0, center, half, yaw)
        });
        (
            player_blocked,
            object_blocked,
            object_blocker,
            deployable_blocked,
            world.generator.ground_height(motor.state.position.x, motor.state.position.z),
            world.generator.ground_height(aim.x, aim.z),
        )
    } else {
        (false, false, None, false, f32::NAN, f32::NAN)
    };
    info!(
        "AUTOTEST foundation preview: valid={} reason={:?}, player={:?} (ground {player_ground:.2}), aim={:?} (ground {aim_ground:.2}), horizontal gap={:.2}, yaw={:.2}, pitch={:.2}; blockers: player={player_blocked}, object={object_blocked} {object_blocker:?}, deployable={deployable_blocked}",
        build_tool.valid,
        build_tool.message,
        motor.state.position,
        aim,
        Vec2::new(aim.x - motor.state.position.x, aim.z - motor.state.position.z).length(),
        look.yaw,
        look.pitch,
    );
}

/// A synthetic mouse used to click real UI widgets through Bevy picking.
const TEST_POINTER: PointerId = PointerId::Custom(Uuid::from_u128(0xC0_4405_10A7_0000_0000_0000_0000_0001));

/// Drives the inventory UI with the synthetic pointer: right-click a shirt to
/// wear it, then drag a stack of wood into another slot. Results are checked
/// against the inventory the server sends back.
fn drive_ui(
    mut at: ResMut<Autotest>,
    local: Res<LocalState>,
    data: Res<Data>,
    window: Query<Entity, With<PrimaryWindow>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    slots: Query<(&crate::slots::SlotView, &ComputedNode, &UiGlobalTransform)>,
    mut pointer: MessageWriter<PointerInput>,
) {
    if at.step != 4 {
        return;
    }
    let Ok(win) = window.single() else { return };
    let scale = windows.single().map_or(1.0, |w| w.scale_factor());
    let Some(target) = RenderTarget::Window(bevy::window::WindowRef::Primary).normalize(Some(win)) else { return };
    let center = |slot: SlotRef| -> Option<Vec2> {
        slots.iter().find(|(v, ..)| v.slot == slot).map(|(_, _, t)| t.translation / scale)
    };
    let items = &data.0.items;
    let find = |name: &str| -> Option<SlotRef> {
        let id = items.id(name)?;
        local.inventory.main.slots.iter().position(|s| s.is_some_and(|s| s.item == id)).map(|i| SlotRef::new(ContainerId::Main, i))
    };
    let mut emit = |pos: Vec2, action: PointerAction, target: &NormalizedRenderTarget| {
        pointer.write(PointerInput::new(TEST_POINTER, Location { target: target.clone(), position: pos }, action));
    };
    let t = at.timer;
    let step = |at: &mut Autotest, bit: u32, when: f32| {
        if t >= when && at.done & (1 << bit) == 0 {
            at.done |= 1 << bit;
            true
        } else {
            false
        }
    };
    // Right-click the shirt.
    if let Some(shirt) = find("burlap_shirt").and_then(center) {
        if step(&mut at, 10, 3.3) {
            emit(shirt, PointerAction::Move { delta: Vec2::ZERO }, &target);
        }
        if step(&mut at, 11, 3.45) {
            emit(shirt, PointerAction::Press(PointerButton::Secondary), &target);
        }
        if step(&mut at, 12, 3.6) {
            emit(shirt, PointerAction::Release(PointerButton::Secondary), &target);
        }
    }
    if step(&mut at, 13, 4.4) {
        let worn = local.inventory.wear.get(WearSlot::Torso.index()).is_some_and(|s| items.get(s.item).id == "burlap_shirt");
        at.check(worn, "right-click in the inventory UI equips clothing");
    }
    // Drag the wood stack to main slot 17.
    let dest = SlotRef::new(ContainerId::Main, 17);
    if let (Some(from), Some(to)) = (find("wood").and_then(center), center(dest)) {
        if step(&mut at, 14, 4.6) {
            emit(from, PointerAction::Move { delta: Vec2::ZERO }, &target);
        }
        if step(&mut at, 15, 4.75) {
            emit(from, PointerAction::Press(PointerButton::Primary), &target);
        }
        if step(&mut at, 16, 4.9) {
            let mid = from.lerp(to, 0.5);
            emit(mid, PointerAction::Move { delta: mid - from }, &target);
        }
        if step(&mut at, 17, 5.05) {
            emit(to, PointerAction::Move { delta: to - from.lerp(to, 0.5) }, &target);
        }
        if step(&mut at, 18, 5.2) {
            emit(to, PointerAction::Release(PointerButton::Primary), &target);
        }
    }
    if step(&mut at, 19, 6.2) {
        let moved = local.inventory.get(dest).is_some_and(|s| items.get(s.item).id == "wood");
        at.check(moved, "drag-and-drop in the inventory UI moves a stack");
    }
}

fn count_sounds(mut at: ResMut<Autotest>, mut sfx: MessageReader<crate::audio::PlaySfx>) {
    for s in sfx.read() {
        *at.sounds.entry(format!("{:?}", s.sfx)).or_default() += 1;
    }
}

fn take_test_screenshot(commands: &mut Commands, at: &mut Autotest, name: &str) -> Option<PathBuf> {
    if std::env::var_os("CORROSION_AUTOTEST_NO_SCREENSHOTS").is_some() {
        return None;
    }
    at.shots += 1;
    let path = at.out_dir.join(format!("{:02}_{name}.png", at.shots));
    let _ = std::fs::create_dir_all(&at.out_dir);
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
    Some(path)
}

fn dropped_item_animation_test(
    mut commands: Commands,
    mut at: ResMut<Autotest>,
    time: Res<Time>,
    local: Res<LocalState>,
    data: Res<Data>,
    client: Option<ResMut<RenetClient>>,
    remote_items: Query<(&crate::remote::RemoteEntity, &Transform, &Visibility), With<crate::remote::DroppedItemView>>,
) {
    if at.step != 5 || at.timer < 0.8 {
        return;
    }
    let Some(mut client) = client else { return };
    if at.done & (1 << 1) == 0 {
        at.done |= 1 << 1;
        let wood = data.0.items.expect_id("wood");
        if let Some(slot) = local.inventory.main.slots.iter().position(|s| s.is_some_and(|s| s.item == wood)) {
            send(&mut client, &ClientMessage::Inventory(corrosion_network::InventoryAction::Drop {
                slot: SlotRef::new(ContainerId::Main, slot),
                amount: 1,
            }));
            info!("AUTOTEST requested a one-unit wood drop from main slot {slot}");
        } else {
            at.check(false, "wood available for dropped-item animation");
        }
    }
    if at.done & (1 << 2) == 0
        && at.timer < 2.2
        && let Some((remote, tf, _)) = remote_items.iter().find(|(_, _, visibility)| **visibility == Visibility::Inherited)
    {
        match at.dropped_item_pose {
            Some((id, sampled_at, y, rotation)) if id == remote.id => {
                if time.elapsed_secs() - sampled_at >= 0.45 {
                    let bob_delta = (tf.translation.y - y).abs();
                    let spin_dot = rotation.dot(tf.rotation).abs();
                    let bobbed = bob_delta > 0.01;
                    let spun = spin_dot < 0.999;
                    if bobbed && spun {
                        at.check(true, "dropped items bob and spin");
                        if let Some(path) = take_test_screenshot(&mut commands, &mut at, "dropped_item_animation") {
                            info!("AUTOTEST screenshot {}", path.display());
                        }
                        at.done |= 1 << 2;
                        at.dropped_item_pose = None;
                    } else {
                        info!("AUTOTEST item motion sample: bob delta {bob_delta:.4}, rotation dot {spin_dot:.5}");
                        at.dropped_item_pose = Some((remote.id, time.elapsed_secs(), tf.translation.y, tf.rotation));
                    }
                }
            }
            _ => {
                info!("AUTOTEST observing replicated dropped item {} at {:?}", remote.id.0, tf.translation);
                at.dropped_item_pose = Some((remote.id, time.elapsed_secs(), tf.translation.y, tf.rotation));
            }
        }
    }
    if at.timer > 2.2 {
        if at.done & (1 << 2) == 0 {
            let visible = remote_items.iter().any(|(_, _, visibility)| *visibility == Visibility::Inherited);
            at.check(visible, "dropped wood becomes visible to the client");
            if visible {
                at.check(false, "dropped items bob and spin");
            }
        }
        at.step += 1;
        at.timer = 0.0;
        at.done = 0;
    }
}

/// Returns the output directory when `--autotest` was passed on the command line.
pub fn autotest_dir() -> Option<PathBuf> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == "--autotest")?;
    Some(PathBuf::from(args.get(i + 1).filter(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| "autotest".into())))
}

#[derive(Resource, Default)]
struct Autotest {
    out_dir: PathBuf,
    step: usize,
    timer: f32,
    total: f32,
    fps: Vec<f32>,
    biome_targets: Vec<(Biome, Vec3)>,
    shots: usize,
    started: bool,
    tree: Option<WorldObject>,
    rock: Option<WorldObject>,
    wood_before: u32,
    /// One-shot actions already performed in the current step.
    done: u32,
    sounds: std::collections::HashMap<String, u32>,
    failures: Vec<String>,
    dropped_item_pose: Option<(NetId, f32, f32, Quat)>,
    rock_last_hit_before: Option<(f32, f64)>,
    berries_before_harvest: u32,
    seeds_before_harvest: u32,
    farm_respawn_pending: bool,
    farm_heal_at: f32,
    farm_harvest_finish_at: Option<f32>,
    map_ready_at: Option<f32>,
    map_capture_at: Option<f32>,
    map_closed_at: Option<f32>,
}

impl Autotest {
    fn check(&mut self, ok: bool, what: &str) {
        if ok {
            info!("AUTOTEST PASS: {what}");
        } else {
            error!("AUTOTEST FAIL: {what}");
            self.failures.push(what.to_string());
        }
    }
}

fn start_game(mut commands: Commands, mut at: ResMut<Autotest>, mut next: ResMut<NextState<AppState>>) {
    if at.started {
        // Returned to the menu: the session failed.
        error!("AUTOTEST FAIL: session ended unexpectedly");
        std::process::exit(1);
    }
    at.started = true;
    commands.insert_resource(PendingConnect(ConnectTarget::SinglePlayer));
    next.set(AppState::Connecting);
}

fn f12_screenshot(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>) {
    if keys.just_pressed(KeyCode::F12) {
        let dir = crate::settings::ClientSettings::user_config_dir().map(|d| d.join("screenshots")).unwrap_or_else(|| PathBuf::from("screenshots"));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            warn!("Cannot create screenshot dir: {e}");
            return;
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let path = dir.join(format!("corrosion-{stamp}.png"));
        info!("Saving screenshot to {}", path.display());
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }
}

fn flat_clear_build_site(world: &GameWorld, x: f32, z: f32) -> bool {
    let heights = [(-6.0, -6.0), (6.0, -6.0), (-6.0, 6.0), (6.0, 6.0), (0.0, 0.0)]
        .map(|(dx, dz)| world.generator.ground_height(x + dx, z + dz));
    let highest = heights.iter().copied().fold(f32::MIN, f32::max);
    let lowest = heights.iter().copied().fold(f32::MAX, f32::min);
    (highest - lowest) < 0.35 && clear_build_site(world, x, z)
}

fn clear_build_site(world: &GameWorld, x: f32, z: f32) -> bool {
    let ground = world.generator.ground_height(x, z);
    let center = Vec3::new(x, ground + 0.2, z);
    let half = Vec3::new(corrosion_gameplay::building::CELL * 0.5 - 0.05, 0.6, corrosion_gameplay::building::CELL * 0.5 - 0.05);
    let yaw = -std::f32::consts::FRAC_PI_4;
    let radius = half.length();
    let mut blocked = false;
    world.objects.for_each_in(center - Vec3::splat(radius), center + Vec3::splat(radius), |object| {
        let Some(shape) = object.collider() else { return };
        let (base, object_radius, height) = match shape {
            corrosion_world::collision::Shape::Cylinder { base, radius, height } => (base, radius, height),
            corrosion_world::collision::Shape::Sphere { center, radius } => (center - Vec3::Y * radius, radius * 0.8, radius * 2.0),
            _ => return,
        };
        blocked |= corrosion_gameplay::structures::cylinder_overlaps_box(base, object_radius, height, center, half, yaw);
    });
    !blocked
}

fn find_biome_targets(world: &GameWorld) -> Vec<(Biome, Vec3)> {
    let g = &world.generator;
    let size = g.size();
    let mut out = Vec::new();
    for biome in [Biome::TemperateForest, Biome::Grassland, Biome::DenseWoodland, Biome::AutumnWoodland, Biome::Desert, Biome::Swamp, Biome::RockyMountains, Biome::Tundra, Biome::Snow] {
        let step = 48.0;
        let mut z = step;
        'search: while z < size - step {
            let mut x = step;
            while x < size - step {
                let r = 56.0;
                // Reserve the stricter flat and object-free check for the scripted base site;
                // biome-tour targets only need stable terrain classification.
                let base_site_ok = biome != Biome::Grassland || flat_clear_build_site(world, x, z);
                if base_site_ok
                    && !g.ruins().clear_ground(x, z)
                    && g.ruins().sites.iter().all(|s| s.center.distance(Vec3::new(x, s.center.y, z)) > 40.0)
                    && [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)].iter().all(|(dx, dz)| g.biome_at(x + dx, z + dz) == biome)
                {
                    out.push((biome, Vec3::new(x, g.ground_height(x, z), z)));
                    break 'search;
                }
                x += step;
            }
            z += step;
        }
    }
    // A beach with open sea to the north (-Z), for the shoreline screenshot.
    let water = corrosion_shared::WATER_LEVEL;
    'beach: for zi in 4..(size / 8.0) as i32 - 4 {
        for xi in 4..(size / 8.0) as i32 - 4 {
            let (x, z) = (xi as f32 * 8.0, zi as f32 * 8.0);
            let h = g.ground_height(x, z);
            if (0.4..1.6).contains(&(h - water))
                && g.ground_height(x, z - 10.0) < water - 0.3
                && g.ground_height(x, z - 40.0) < water - 3.0
                && !g.ruins().clear_ground(x, z)
            {
                out.push((Biome::Coastal, Vec3::new(x, h, z)));
                break 'beach;
            }
        }
    }
    out
}

const DIGITS: [KeyCode; 6] = [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6];

/// Moves an item (wherever it is in main) into a hotbar slot and selects that
/// slot by pressing its number key (the real input path).
fn equip_to_hotbar(client: &mut RenetClient, keys: &mut ButtonInput<KeyCode>, local: &LocalState, data: &Data, item: &str, slot: u8) {
    let id = data.0.items.expect_id(item);
    let to = SlotRef::new(ContainerId::Hotbar, slot as usize);
    if let Some(i) = local.inventory.main.slots.iter().position(|s| s.is_some_and(|s| s.item == id)) {
        let from = SlotRef::new(ContainerId::Main, i);
        send(client, &ClientMessage::Inventory(corrosion_network::InventoryAction::Move { from, to, amount: None }));
    }
    keys.press(DIGITS[slot as usize]);
}

fn nearest_tree(world: &GameWorld, from: Vec3) -> Option<WorldObject> {
    let mut best: Option<(f32, WorldObject)> = None;
    world.objects.for_each_in(from - Vec3::splat(160.0), from + Vec3::splat(160.0), |o| {
        let next_marker = (corrosion_world::objects::default_weakpoint_index(o.id) + 1) % corrosion_world::objects::WEAKPOINT_COUNT;
        if o.kind.class() == ObjectClass::Tree
            && o.kind != corrosion_world::objects::ObjectKind::Cactus
            && o.position.y > 1.0
            && next_marker < 4
        {
            let d = o.position.distance(from);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, *o));
            }
        }
    });
    best.map(|b| b.1)
}

fn nearest_rock(world: &GameWorld, from: Vec3) -> Option<WorldObject> {
    let mut best: Option<(f32, WorldObject)> = None;
    world.objects.for_each_in(from - Vec3::splat(160.0), from + Vec3::splat(160.0), |o| {
        if o.kind.class() == ObjectClass::Rock && o.collider().is_some() {
            let d = o.position.distance(from);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, *o));
            }
        }
    });
    best.map(|b| b.1)
}

fn drive(
    mut commands: Commands,
    mut at: ResMut<Autotest>,
    time: Res<Time>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    world: Option<Res<GameWorld>>,
    streamer: Option<Res<TerrainStreamer>>,
    (diagnostics, weather, mut partner, mut next_menu, weakpoints, map_image): (
        Res<DiagnosticsStore>,
        Res<crate::weather::WeatherState>,
        ResMut<crate::trade_ui::TradePartner>,
        ResMut<NextState<InGameMenu>>,
        Res<crate::world::NodeWeakpoints>,
        Res<crate::map_ui::MapImage>,
    ),
    local: Res<LocalState>,
    data: Res<Data>,
    structures: Res<crate::structures::ClientStructures>,
    remote_animals: Query<(&crate::remote::RemoteEntity, &crate::remote::AnimalView)>,
    menu: Res<State<InGameMenu>>,
    client: Option<ResMut<RenetClient>>,
    mut player: Query<(&mut Motor, &mut Look), With<LocalPlayer>>,
    mut exit: MessageWriter<AppExit>,
) {
    let dt = time.delta_secs();
    at.timer += dt;
    at.total += dt;
    let (Some(world), Some(mut client)) = (world, client) else { return };
    let Ok((motor, mut look)) = player.single_mut() else { return };
    if let Some(fps) = diagnostics.get(&FrameTimeDiagnosticsPlugin::FPS).and_then(|d| d.value()) {
        at.fps.push(fps as f32);
    }
    let loaded = streamer.as_ref().is_some_and(|s| s.stats.pending == 0 && s.stats.loaded > 30);
    let out_dir = at.out_dir.clone();
    let mut shot = |at: &mut Autotest, name: &str| {
        if std::env::var_os("CORROSION_AUTOTEST_NO_SCREENSHOTS").is_some() {
            return;
        }
        at.shots += 1;
        let path = out_dir.join(format!("{:02}_{name}.png", at.shots));
        let _ = std::fs::create_dir_all(&out_dir);
        let recent = &at.fps[at.fps.len().saturating_sub(60)..];
        let fps_now = recent.iter().sum::<f32>() / recent.len().max(1) as f32;
        info!("AUTOTEST screenshot {} ({fps_now:.0} FPS)", path.display());
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    };
    let pos = motor.state.position;
    for d in DIGITS {
        keys.release(d);
    }
    let items = &data.0.items;
    let count = |name: &str| local.inventory.count(items.expect_id(name));
    let next_step = |at: &mut Autotest| {
        at.step += 1;
        at.timer = 0.0;
        at.done = 0;
    };
    // Runs an action exactly once when the step timer passes `t`.
    let once = |at: &mut Autotest, bit: u32, t: f32| {
        if at.timer >= t && at.done & (1 << bit) == 0 {
            at.done |= 1 << bit;
            true
        } else {
            false
        }
    };

    match at.step {
        0 => {
            if (loaded && at.timer > 2.0) || at.timer > 25.0 {
                info!("AUTOTEST spawned at {pos}, terrain ready after {:.1}s", at.total);
                let rocks = count("hand_rock");
                if rocks != 1 {
                    warn!("AUTOTEST inventory at spawn: {:?} dead={:?}", local.inventory.hotbar.slots, local.dead);
                }
                at.check(rocks == 1, "starter kit received from server");
                at.biome_targets = find_biome_targets(&world);
                shot(&mut at, "spawn");
                next_step(&mut at);
            }
        }
        // Sprint forward for 4 seconds using the real keyboard path.
        1 => {
            keys.press(KeyCode::KeyW);
            keys.press(KeyCode::ShiftLeft);
            if at.timer > 4.0 {
                keys.release(KeyCode::KeyW);
                keys.release(KeyCode::ShiftLeft);
                info!("AUTOTEST after sprint: pos {pos} mode {:?}", motor.state.mode);
                next_step(&mut at);
            }
        }
        // Teleport (admin command) next to a tree.
        2 => {
            let Some(tree) = nearest_tree(&world, pos) else {
                at.check(false, "found a tree near spawn");
                at.step = 6;
                return;
            };
            at.tree = Some(tree);
            at.rock = nearest_rock(&world, pos);
            let marker_index = (corrosion_world::objects::default_weakpoint_index(tree.id) + 1) % corrosion_world::objects::WEAKPOINT_COUNT;
            let marker = tree.weakpoint(marker_index);
            let dir = marker.map_or_else(
                || Vec3::new(pos.x - tree.position.x, 0.0, pos.z - tree.position.z).normalize_or(Vec3::X),
                |point| point.normal,
            );
            let stand = tree.position + dir * 1.5;
            send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", stand.x, stand.z)));
            send(&mut client, &ClientMessage::Chat("/give stone_hatchet 1".into()));
            at.wood_before = count("wood");
            next_step(&mut at);
        }
        // Aim at the current weakpoint and tap the stone hatchet at its normal cadence.
        3 => {
            let Some(tree) = at.tree else { return };
            if once(&mut at, 0, 0.8) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "stone_hatchet", 3);
            }
            if at.timer < 1.2 {
                return; // wait for the teleport and chunk rebuild
            }
            let eye = pos + Vec3::Y * 1.65;
            let index = weakpoints.0.get(&tree.id).copied().unwrap_or_else(|| corrosion_world::objects::default_weakpoint_index(tree.id));
            let target = tree.weakpoint(index).map_or(tree.position + Vec3::Y * 1.2, |p| p.position);
            let to = target - eye;
            look.yaw = (-to.x).atan2(-to.z);
            look.pitch = (to.y / Vec2::new(to.x, to.z).length()).atan();
            if (at.timer - 1.4).rem_euclid(0.9) < 0.12 {
                mouse.press(MouseButton::Left);
            } else {
                mouse.release(MouseButton::Left);
            }
            if at.timer > 9.0 {
                mouse.release(MouseButton::Left);
                let wood = count("wood");
                info!("AUTOTEST wood {} -> {wood}, active item {:?}, last hit {:?}", at.wood_before, local.active_item().map(|s| data.0.items.get(s.item).id.as_str()), local.last_hit);
                let gained = wood > at.wood_before;
                at.check(gained, "chopping a tree yields wood (server authoritative)");
                shot(&mut at, "gathering");
                if std::env::var_os("CORROSION_AUTOTEST_WEAKPOINTS_ONLY").is_some() {
                    let marker_checked = at.done & (1 << 31) != 0;
                    at.check(marker_checked, "weakpoint marker visibility check completed");
                    if at.rock.is_some() && at.failures.is_empty() {
                        at.step = 100;
                        at.timer = 0.0;
                        at.done = 0;
                        info!("AUTOTEST: beginning real rock weakpoint/glint check");
                        return;
                    }
                    if at.rock.is_none() {
                        at.check(false, "nearby mineable rock exists for glint test");
                    }
                    if !at.failures.is_empty() {
                        error!("AUTOTEST RESULT: {} weakpoint-only check(s) failed: {:?}", at.failures.len(), at.failures);
                        exit.write(AppExit::error());
                    } else {
                        info!("AUTOTEST RESULT: weakpoint-only checks passed");
                        exit.write(AppExit::Success);
                    }
                    return;
                }
                let hatchet = data.0.items.expect_id("stone_hatchet");
                if let Some(slot) = local.inventory.hotbar.slots.iter().position(|s| s.is_some_and(|s| s.item == hatchet)) {
                    send(&mut client, &ClientMessage::Inventory(corrosion_network::InventoryAction::Drop {
                        slot: SlotRef::new(ContainerId::Hotbar, slot),
                        amount: 1,
                    }));
                }
                next_step(&mut at);
            }
        }
        // Crafting: give resources, craft a stone hatchet, wait for it.
        4 => {
            if once(&mut at, 0, 0.0) {
                send(&mut client, &ClientMessage::Chat("/give wood 300".into()));
                send(&mut client, &ClientMessage::Chat("/give stone 200".into()));
                send(&mut client, &ClientMessage::Chat("/give burlap_shirt 1".into()));
            }
            if once(&mut at, 1, 1.0) {
                let recipe = data.0.recipes.id("stone_hatchet").expect("recipe");
                send(&mut client, &ClientMessage::Craft { recipe, count: 1 });
            }
            keys.release(KeyCode::Tab);
            if once(&mut at, 2, 1.5) {
                keys.press(KeyCode::Tab);
            }
            if once(&mut at, 3, 3.0) {
                at.check(*menu.get() == InGameMenu::Inventory, "inventory screen opens");
                shot(&mut at, "inventory");
            }
            if at.timer > 11.0 {
                at.check(count("stone_hatchet") == 1, "crafted a stone hatchet");
                next_step(&mut at);
            }
        }
        5 => {
            keys.release(KeyCode::Tab);
            if once(&mut at, 0, 0.0) {
                keys.press(KeyCode::Tab);
            }
            if once(&mut at, 3, 0.5) {
                at.check(*menu.get() == InGameMenu::None, "inventory screen closes");
            }
        }
        // Building: go to open grassland and get materials.
        6 => {
            let target = at.biome_targets
                .iter()
                .find(|(b, _)| *b == Biome::Grassland)
                .or_else(|| at.biome_targets.iter().find(|(b, p)| *b != Biome::Coastal && flat_clear_build_site(&world, p.x, p.z)))
                .map(|(_, p)| *p);
            if once(&mut at, 0, 0.0) {
                let target = target.unwrap_or(pos);
                info!("AUTOTEST base site selected at {:?}", target);
                // Stand at the edge of the clear build footprint so the view ray reaches inward.
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", target.x - 3.5, target.z + 3.5)));
                for g in ["/give wood 6000", "/give stone 3000", "/give building_plan 1", "/give hammer 1", "/give wooden_door 1", "/give storage_box 1", "/give campfire 1", "/give rain_barrel 1", "/give tool_cupboard 1", "/give planter_box 1", "/give berry_seed 1"] {
                    send(&mut client, &ClientMessage::Chat(g.into()));
                }
                send(&mut client, &ClientMessage::Chat("/time 10".into()));
            }
            if once(&mut at, 1, 1.5) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "building_plan", 2);
            }
            if at.timer > 3.0 && loaded {
                next_step(&mut at);
            }
        }
        // First foundation through the real tool: aim at the ground and click.
        7 => {
            // Aim diagonally back toward the center of the clear site, beyond the player's collider.
            look.yaw = (-3.5f32).atan2(3.5);
            look.pitch = -0.25;
            if once(&mut at, 0, 0.5) {
                mouse.press(MouseButton::Left);
            }
            if once(&mut at, 1, 0.6) {
                mouse.release(MouseButton::Left);
            }
            if at.timer > 2.0 {
                at.check(structures.buildings.buildings.len() == 1, "building plan places a foundation via the preview tool");
                next_step(&mut at);
            }
        }
        // Build a compact one-cell shelter; all four edges share its supported foundation.
        8 => {
            let Some(b) = structures.buildings.buildings.first().cloned() else {
                at.step = 13;
                return;
            };
            let w = |l: Vec3| b.to_world(l);
            if once(&mut at, 0, 0.1) {
                let p = w(Vec3::new(2.2, 0.0, 0.0));
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", p.x, p.z)));
                look.yaw = b.yaw;
            }
            if once(&mut at, 1, 0.4) {
                use corrosion_gameplay::building::PieceKind::*;
                send(&mut client, &ClientMessage::Build { kind: Window, aim: w(Vec3::new(0.0, 1.0, -1.4)), yaw: b.yaw, rotation: 0 });
            }
            if once(&mut at, 2, 0.6) {
                use corrosion_gameplay::building::PieceKind::*;
                send(&mut client, &ClientMessage::Build { kind: Wall, aim: w(Vec3::new(0.0, 1.0, 1.4)), yaw: b.yaw, rotation: 0 });
            }
            if once(&mut at, 3, 0.8) {
                use corrosion_gameplay::building::PieceKind::*;
                send(&mut client, &ClientMessage::Build { kind: Doorway, aim: w(Vec3::new(1.4, 1.0, 0.0)), yaw: b.yaw, rotation: 0 });
            }
            if once(&mut at, 4, 1.0) {
                use corrosion_gameplay::building::PieceKind::*;
                send(&mut client, &ClientMessage::Build { kind: Wall, aim: w(Vec3::new(-1.4, 1.0, 0.0)), yaw: b.yaw, rotation: 0 });
            }
            if once(&mut at, 5, 1.2) {
                use corrosion_gameplay::building::PieceKind::*;
                send(&mut client, &ClientMessage::Build { kind: Floor, aim: w(Vec3::new(0.0, 3.0, 0.0)), yaw: b.yaw, rotation: 0 });
            }
            if once(&mut at, 6, 1.5) {
                let p = w(Vec3::new(0.0, 0.0, 0.0));
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", p.x, p.z)));
            }
            if once(&mut at, 7, 1.8) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "hammer", 3);
            }
            if once(&mut at, 8, 2.2) {
                for p in structures.buildings.buildings.iter().flat_map(|b| &b.pieces) {
                    if p.tier < corrosion_gameplay::building::Tier::Stone {
                        send(&mut client, &ClientMessage::Upgrade { piece: p.id, tier: corrosion_gameplay::building::Tier::Stone });
                    }
                }
            }
            if once(&mut at, 9, 2.7) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "wooden_door", 4);
            }
            if once(&mut at, 10, 3.0) {
                let p = w(Vec3::new(2.2, 0.0, 0.0));
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", p.x, p.z)));
            }
            if once(&mut at, 11, 3.3) {
                send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(1.4, 1.0, 0.0)), yaw: b.yaw });
            }
            if once(&mut at, 12, 3.7) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "storage_box", 5);
            }
            if once(&mut at, 13, 4.1) {
                send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(-0.6, 0.1, 0.6)), yaw: b.yaw });
            }
            if once(&mut at, 14, 4.5) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "campfire", 5);
            }
            if once(&mut at, 15, 4.9) {
                send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(0.7, 0.1, -0.7)), yaw: b.yaw });
            }
            if once(&mut at, 16, 5.3) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "rain_barrel", 5);
            }
            if once(&mut at, 17, 5.7) {
                // Outside, beside the base, under the open sky.
                let p = w(Vec3::new(1.5, 0.0, -3.4));
                send(&mut client, &ClientMessage::Deploy { aim: Vec3::new(p.x, world.generator.ground_height(p.x, p.z), p.z), yaw: 0.0 });
            }
            if once(&mut at, 18, 6.1)
                && let Some(door) = structures.deployables.values().find(|d| d.kind.is_door())
            {
                // Walk up to the door (admin teleport) and open it.
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", door.position.x + 1.6, door.position.z + 1.6)));
            }
            if once(&mut at, 19, 6.4)
                && let Some(door) = structures.deployables.values().find(|d| d.kind.is_door())
            {
                send(&mut client, &ClientMessage::UseDeployable { id: door.id });
            }
            if once(&mut at, 20, 6.8) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "tool_cupboard", 5);
            }
            if once(&mut at, 21, 7.2) {
                let p = w(Vec3::new(-0.7, 0.0, 1.4));
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", p.x, p.z)));
                for y in [0.2, 0.5, 0.9] {
                    send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(-0.7, y, -0.7)), yaw: b.yaw });
                }
            }
            if once(&mut at, 22, 7.6) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "planter_box", 5);
            }
            if once(&mut at, 23, 8.0) {
                let p = w(Vec3::new(-1.5, 0.0, -3.4));
                let stand = w(Vec3::new(-0.1, 0.0, -3.4));
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", stand.x, stand.z)));
                send(&mut client, &ClientMessage::Deploy { aim: Vec3::new(p.x, world.generator.ground_height(p.x, p.z), p.z), yaw: b.yaw });
            }
            if once(&mut at, 24, 8.4) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "berry_seed", 4);
            }
            if at.timer >= 8.8
                && at.done & (1 << 25) == 0
                && let Some(planter) = structures.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox)
            {
                at.done |= 1 << 25;
                send(&mut client, &ClientMessage::UseDeployable { id: planter.id });
            }
            if at.timer > 10.5 {
                let pieces: Vec<_> = structures.buildings.buildings.iter().flat_map(|b| &b.pieces).collect();
                info!("AUTOTEST base has {} pieces across {} buildings, {} deployables", pieces.len(), structures.buildings.buildings.len(), structures.deployables.len());
                info!("AUTOTEST building slots: {:?}", pieces.iter().map(|p| (p.kind, p.slot)).collect::<Vec<_>>());
                info!("AUTOTEST recent build notices: {}", local.feed.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join(" | "));
                let has_piece = |kind| pieces.iter().any(|p| p.kind == kind);
                at.check(
                    pieces.len() >= 6
                        && has_piece(corrosion_gameplay::building::PieceKind::Foundation)
                        && has_piece(corrosion_gameplay::building::PieceKind::Window)
                        && has_piece(corrosion_gameplay::building::PieceKind::Doorway)
                        && has_piece(corrosion_gameplay::building::PieceKind::Floor),
                    "single-cell shelter has foundation, walls, window, doorway and floor",
                );
                let upgraded = pieces.iter().any(|p| p.tier == corrosion_gameplay::building::Tier::Stone);
                at.check(upgraded, "hammer upgrades pieces to stone");
                at.check(structures.deployables.values().any(|d| d.kind.is_door()), "door fitted in the doorway");
                at.check(structures.deployables.values().any(|d| d.kind == DeployableKind::StorageBox), "storage box placed");
                at.check(structures.deployables.values().any(|d| d.kind == DeployableKind::RainBarrel), "rain barrel placed");
                at.check(
                    structures.deployables.values().any(|d| d.kind == DeployableKind::ToolCupboard && d.attached_to.is_some()),
                    "tool cupboard placed on the base",
                );
                let crop = structures.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox).and_then(|d| d.crop);
                at.check(crop.is_some_and(|c| c.kind == corrosion_gameplay::deployables::CropKind::RedBerry), "berry seed planted in the planter");
                info!("AUTOTEST deployables detail: {:?}", structures.deployables.values().map(|d| (d.kind, d.position, d.attached_to)).collect::<Vec<_>>());
                info!(
                    "AUTOTEST planter diagnostics: seeds={}, active={:?}, planter={:?}, recent notices={}",
                    count("berry_seed"),
                    local.active_item().map(|s| data.0.items.get(s.item).id.as_str()),
                    structures.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox).map(|d| d.crop),
                    local.feed.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join(" | "),
                );
                shot(&mut at, "berry_planter");
                if std::env::var_os("CORROSION_AUTOTEST_FARMING_ONLY").is_some() {
                    if at.failures.is_empty() {
                        at.step = 101;
                        at.timer = 0.0;
                        at.done = 0;
                        info!("AUTOTEST: beginning rain-fed crop growth/harvest verification");
                        return;
                    } else {
                        error!("AUTOTEST RESULT: {} farming-only check(s) failed: {:?}", at.failures.len(), at.failures);
                        exit.write(AppExit::error());
                    }
                    return;
                }
                next_step(&mut at);
            }
        }
        101 => {
            if at.timer >= 0.3 && local.dead.is_some() && !at.farm_respawn_pending {
                at.farm_respawn_pending = true;
                send(&mut client, &ClientMessage::Respawn { bag: None });
            }
            if at.farm_respawn_pending && local.dead.is_none() {
                at.farm_respawn_pending = false;
                if let Some(planter) = structures.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox) {
                    send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", planter.position.x + 1.4, planter.position.z)));
                }
                send(&mut client, &ClientMessage::Chat("/heal".into()));
            }
            if at.timer >= 0.8 && local.dead.is_none() && at.done & 1 == 0 {
                at.done |= 1;
                send(&mut client, &ClientMessage::Chat("/weather rain".into()));
                send(&mut client, &ClientMessage::Chat("/time 12".into()));
                send(&mut client, &ClientMessage::Chat("/heal".into()));
            }
            let Some(planter) = structures.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox) else { return };
            if at.done & (1 << 4) != 0 {
                let berries = count("red_berries");
                let seeds = count("berry_seed");
                if at.farm_harvest_finish_at.is_none()
                    && berries >= at.berries_before_harvest + 6
                    && seeds >= at.seeds_before_harvest + 2
                {
                    at.check(true, "harvest yields berries and replacement seeds");
                    shot(&mut at, "berry_harvest");
                    at.farm_harvest_finish_at = Some(at.timer);
                }
                if at.farm_harvest_finish_at.is_none() && at.timer > corrosion_gameplay::deployables::BERRY_GROWTH_SECS + 15.0 {
                    at.check(false, "harvest yields berries and replacement seeds");
                    error!("AUTOTEST crop rewards: berries {berries}/{}, seeds {seeds}/{}", at.berries_before_harvest + 6, at.seeds_before_harvest + 2);
                    exit.write(AppExit::error());
                    return;
                }
            }
            if let Some(finished_at) = at.farm_harvest_finish_at {
                if at.timer - finished_at >= 0.6 {
                    info!("AUTOTEST RESULT: rain-fed crop growth and harvest passed in {:.1}s", at.timer);
                    exit.write(AppExit::Success);
                }
                return;
            }
            let Some(crop) = planter.crop else {
                if at.timer > 5.0 && at.done & (1 << 4) == 0 {
                    at.check(false, "planted crop survives into rain-growth phase");
                    exit.write(AppExit::error());
                }
                return;
            };
            let target = planter.position + Vec3::Y * 0.7;
            let to = target - (motor.state.position + Vec3::Y * 1.65);
            look.yaw = (-to.x).atan2(-to.z);
            look.pitch = (to.y / Vec2::new(to.x, to.z).length().max(0.1)).atan();
            if at.timer >= 42.0 && crop.stage() >= 1 && at.done & (1 << 1) == 0 {
                at.done |= 1 << 1;
                at.check(true, "rain-fed crop reaches first growth stage");
                shot(&mut at, "berry_growth_stage_1");
            }
            if at.timer >= 82.0 && crop.stage() >= 2 && at.done & (1 << 2) == 0 {
                at.done |= 1 << 2;
                at.check(true, "rain-fed crop reaches second growth stage");
                shot(&mut at, "berry_growth_stage_2");
            }
            if crop.ready() && local.dead.is_none() && at.done & (1 << 3) == 0 {
                at.done |= 1 << 3;
                at.check(true, "rain-fed crop reaches harvest stage");
                shot(&mut at, "berry_ripe");
                at.berries_before_harvest = count("red_berries");
                at.seeds_before_harvest = count("berry_seed");
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", planter.position.x + 1.4, planter.position.z)));
                send(&mut client, &ClientMessage::UseDeployable { id: planter.id });
                at.done |= 1 << 4;
            }
            if local.dead.is_none() && at.timer - at.farm_heal_at >= 20.0 {
                at.farm_heal_at = at.timer;
                send(&mut client, &ClientMessage::Chat("/heal".into()));
            }
        }
        // Light the campfire: open it, add wood, light.
        9 => {
            let fire = structures.deployables.values().find(|d| d.kind == DeployableKind::Campfire).map(|d| d.id);
            let Some(fire) = fire else {
                at.check(false, "campfire placed");
                at.step = 11;
                return;
            };
            if once(&mut at, 0, 0.1) {
                let p = structures.deployables[&fire].position;
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", p.x + 1.2, p.z + 1.2)));
            }
            if once(&mut at, 1, 1.0) {
                send(&mut client, &ClientMessage::UseDeployable { id: fire });
            }
            if once(&mut at, 2, 1.6) {
                let wood = data.0.items.expect_id("wood");
                if let Some(i) = local.inventory.main.slots.iter().position(|s| s.is_some_and(|s| s.item == wood)) {
                    let from = SlotRef::new(ContainerId::Main, i);
                    let to = SlotRef::new(ContainerId::External(fire.0 as u64), 0);
                    send(&mut client, &ClientMessage::Inventory(corrosion_network::InventoryAction::Move { from, to, amount: Some(50) }));
                }
            }
            if once(&mut at, 3, 2.2) {
                at.check(*menu.get() == InGameMenu::Container, "container screen opens for the campfire");
                send(&mut client, &ClientMessage::ToggleBurning { id: fire });
            }
            if once(&mut at, 4, 3.0) {
                shot(&mut at, "campfire_container");
                keys.press(KeyCode::Escape);
            }
            if at.timer > 3.2 {
                keys.release(KeyCode::Escape);
            }
            if at.timer > 4.0 {
                at.check(structures.deployables.get(&fire).is_some_and(|d| d.active), "campfire is burning");
                next_step(&mut at);
            }
        }
        // Look at the base from outside, by day and by night.
        10 => {
            let Some(b) = structures.buildings.buildings.first().cloned() else {
                next_step(&mut at);
                return;
            };
            let view_from = b.to_world(Vec3::new(10.0, 0.0, 7.0));
            if once(&mut at, 0, 0.1) {
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", view_from.x, view_from.z)));
            }
            let center = b.to_world(Vec3::new(1.5, 1.5, 0.0));
            let to = center - (pos + Vec3::Y * 1.65);
            look.yaw = (-to.x).atan2(-to.z);
            look.pitch = (to.y / Vec2::new(to.x, to.z).length()).atan();
            if once(&mut at, 1, 2.5) {
                shot(&mut at, "base_day");
                send(&mut client, &ClientMessage::Chat("/time 22.5".into()));
            }
            if once(&mut at, 2, 5.0) {
                shot(&mut at, "base_night");
                send(&mut client, &ClientMessage::Chat("/time 10".into()));
            }
            if at.timer > 6.0 {
                next_step(&mut at);
            }
        }
        // Wildlife and the torch view model at dusk.
        11 => {
            if once(&mut at, 0, 0.0) {
                let target = at.biome_targets.iter().find(|(b, _)| *b == Biome::Grassland).map(|t| t.1).unwrap_or(pos);
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", target.x + 40.0, target.z + 40.0)));
                send(&mut client, &ClientMessage::Chat("/time 19.6".into()));
            }
            if once(&mut at, 1, 1.0) {
                look.pitch = -0.12;
                keys.press(DIGITS[1]); // starter torch
                for s in ["/spawn deer", "/spawn wolf", "/spawn bear"] {
                    send(&mut client, &ClientMessage::Chat(s.into()));
                }
            }
            if once(&mut at, 2, 2.2) {
                let n = remote_animals.iter().count();
                info!("AUTOTEST {n} animals replicated");
                at.check(n >= 3, "spawned animals are replicated to the client");
                shot(&mut at, "wildlife_dusk");
                send(&mut client, &ClientMessage::Chat("/time 11".into()));
            }
            if once(&mut at, 3, 3.5) {
                shot(&mut at, "wildlife_day");
                send(&mut client, &ClientMessage::Chat("/heal".into()));
            }
            if at.timer > 4.0 {
                next_step(&mut at);
            }
        }
        // Weather and sky: storm, fog, sunset, night sky and snowfall.
        12 => {
            let chat = |client: &mut RenetClient, s: &str| send(client, &ClientMessage::Chat(s.into()));
            if at.timer >= 0.2 && local.dead.is_some() && at.done & (1 << 9) == 0 {
                at.done |= 1 << 9;
                send(&mut client, &ClientMessage::Respawn { bag: None });
            }
            if at.timer >= 0.8 && local.dead.is_none() && at.done & 1 == 0 {
                at.done |= 1;
                // Away from the wolves of the previous step.
                let target = at.biome_targets.iter().find(|(b, _)| *b == Biome::TemperateForest).map(|t| t.1).unwrap_or(pos);
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", target.x, target.z)));
                chat(&mut client, "/heal");
                chat(&mut client, "/weather storm");
                chat(&mut client, "/time 14");
                look.pitch = 0.08;
            }
            if once(&mut at, 1, 9.0) {
                let w = weather.current;
                info!("AUTOTEST storm: rain {:.2} clouds {:.2} storm {:.2} falling {:.2} strikes {}", w.rain, w.clouds, w.storm, weather.falling(), weather.strikes);
                at.check(w.rain > 0.6 && w.clouds > 0.8 && weather.falling() > 0.5, "storm weather reaches the client and rain falls");
                shot(&mut at, "storm");
            }
            if once(&mut at, 7, 9.6) {
                // A second frame of the storm: vegetation should have moved in the wind.
                shot(&mut at, "storm_wind");
            }
            if once(&mut at, 2, 9.7) {
                info!("AUTOTEST wetness {:.3}, dead={:?}", local.vitals.wetness, local.dead);
                at.check(local.dead.is_none(), "player is alive during rain exposure test");
                at.check(local.vitals.wetness > 0.01, "rain soaks the player (server survival model)");
                chat(&mut client, "/weather fog");
            }
            if once(&mut at, 3, 17.0) {
                info!("AUTOTEST fog {:.2}, lightning strikes {}", weather.current.fog, weather.strikes);
                at.check(weather.current.fog > 0.7, "fog weather reaches the client");
                at.check(weather.strikes >= 1, "lightning strikes during the storm");
                shot(&mut at, "fog");
                chat(&mut client, "/weather clear");
                chat(&mut client, "/time 17.8");
                let sun = -corrosion_gameplay::environment::sun_direction(17.8);
                look.yaw = (-sun.x).atan2(-sun.z);
                look.pitch = 0.1;
            }
            if once(&mut at, 4, 24.0) {
                shot(&mut at, "sunset");
                chat(&mut client, "/time 0.5");
                look.pitch = 0.75;
            }
            if once(&mut at, 5, 27.0) {
                shot(&mut at, "night_sky");
                if let Some((_, snow)) = at.biome_targets.iter().find(|(b, _)| *b == Biome::Snow).copied() {
                    send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", snow.x, snow.z)));
                }
                chat(&mut client, "/weather rain");
                chat(&mut client, "/time 12");
                look.pitch = 0.0;
            }
            if once(&mut at, 6, 35.0) {
                let snowing = weather.precipitation == corrosion_gameplay::weather::Precipitation::Snow && weather.falling() > 0.4;
                let in_snowfield = world.generator.biome_at(pos.x, pos.z) == Biome::Snow;
                info!("AUTOTEST snowfall: biome {:?}, {:?} falling {:.2}", world.generator.biome_at(pos.x, pos.z), weather.precipitation, weather.falling());
                at.check(in_snowfield, "autotest reaches a snowfield");
                at.check(snowing, "precipitation falls as snow in the snowfields");
                shot(&mut at, "snowfall");
                chat(&mut client, "/weather clear");
                chat(&mut client, "/time 10");
            }
            // Visit a ruin.
            let ruin = world.generator.ruins().sites.first().map(|r| r.center);
            if let Some(center) = ruin {
                let stand = center + Vec3::new(-13.0, 0.0, -13.0);
                if once(&mut at, 8, 36.0) {
                    send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", stand.x, stand.z)));
                }
                if at.timer > 36.5 {
                    let to = center + Vec3::Y * 1.0 - (pos + Vec3::Y * 1.65);
                    look.yaw = (-to.x).atan2(-to.z);
                    look.pitch = 0.0;
                }
                if once(&mut at, 10, 38.5) {
                    // Before the guards close in.
                    shot(&mut at, "ruin");
                }
                if once(&mut at, 9, 42.0) {
                    at.check(pos.distance(stand) < 6.0, "teleported next to a ruin");
                    let crates = structures
                        .deployables
                        .values()
                        .filter(|d| d.kind == DeployableKind::LootCrate && d.position.distance(center) < 25.0)
                        .count();
                    at.check(crates > 0, "loot crates stand in the ruin");
                    let guards = remote_animals.iter().filter(|a| a.1.species == corrosion_gameplay::ai::Species::Scavenger).count();
                    at.check(guards > 0, "scavengers guard the ruin");
                    chat(&mut client, "/weather auto");
                }
            }
            // Visit a village trader and open the trade screen.
            let post = world.generator.ruins().sites.iter().find_map(|r| r.trader);
            if let Some(post) = post {
                if at.timer >= 42.6 && at.done & (1 << 11) == 0 {
                    if local.dead.is_some() {
                        // The scavengers can kill us before we reach the trader; use the real respawn path.
                        if at.done & (1 << 31) == 0 {
                            at.done |= 1 << 31;
                            send(&mut client, &ClientMessage::Respawn { bag: None });
                        }
                    } else {
                        // Leave the scavengers behind and patch up.
                        at.done |= 1 << 11;
                        send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", post.x + 1.5, post.z + 1.5)));
                        send(&mut client, &ClientMessage::Chat("/heal".into()));
                    }
                }
                if at.timer > 43.5 && at.timer < 52.6 {
                    let to = post + Vec3::Y * 1.4 - (pos + Vec3::Y * 1.65);
                    look.yaw = (-to.x).atan2(-to.z);
                    look.pitch = (to.y / Vec2::new(to.x, to.z).length().max(0.1)).atan();
                }
                if once(&mut at, 12, 47.0) {
                    at.check(local.dead.is_none(), "autotest respawned before trader");
                    let trader = remote_animals.iter().find(|a| a.1.species == corrosion_gameplay::ai::Species::Trader).map(|a| a.0.id);
                    at.check(trader.is_some(), "a trader stands at the village");
                    partner.0 = trader;
                    next_menu.set(InGameMenu::Trade);
                }
                if once(&mut at, 13, 48.5) {
                    at.check(*menu.get() == InGameMenu::Trade, "trade screen opens");
                    shot(&mut at, "trader");
                }
                if once(&mut at, 14, 49.2) {
                    // Close after the screenshot has been captured.
                    next_menu.set(InGameMenu::None);
                }
            }
            // The island map.
            if once(&mut at, 15, 49.6) {
                at.map_ready_at = None;
                at.map_capture_at = None;
                at.map_closed_at = None;
                next_menu.set(InGameMenu::Map);
            }
            if once(&mut at, 16, 51.0) {
                at.check(*menu.get() == InGameMenu::Map, "map opens");
            }
            if at.timer >= 51.0 && at.done & (1 << 24) == 0 {
                if map_image.image.is_some() {
                    let now = at.timer;
                    let ready_at = *at.map_ready_at.get_or_insert(now);
                    if now >= ready_at + 0.35 {
                        at.done |= 1 << 24;
                        at.check(true, "island map image finishes rendering");
                        shot(&mut at, "map");
                        at.map_capture_at = Some(at.timer);
                    }
                } else if at.timer >= 66.0 {
                    at.done |= 1 << 24;
                    at.check(false, "island map image finishes rendering");
                    at.map_capture_at = Some(at.timer);
                }
            }
            if at.map_capture_at.is_some_and(|captured| at.timer >= captured + 0.7) {
                at.map_closed_at = Some(at.timer);
                at.map_capture_at = None;
                next_menu.set(InGameMenu::None);
            }
            let after_map = at.map_closed_at.unwrap_or(f32::INFINITY);
            // Throw an explosive charge onto open ground ahead and watch it go off.
            if once(&mut at, 18, after_map + 0.3) {
                send(&mut client, &ClientMessage::Chat("/give explosive_charge 1".into()));
            }
            if once(&mut at, 19, after_map + 0.8) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "explosive_charge", 5);
            }
            if once(&mut at, 23, after_map + 0.9) {
                // Turn away from the trader so the blast is in view.
                look.yaw += std::f32::consts::PI;
            }
            if once(&mut at, 20, after_map + 1.5) {
                look.pitch = -0.25;
                let dir = Quat::from_euler(EulerRot::YXZ, look.yaw, look.pitch, 0.0) * Vec3::NEG_Z;
                let eye = motor.state.position + Vec3::Y * 1.62;
                send(&mut client, &ClientMessage::Primary { origin: eye, dir });
            }
            if once(&mut at, 21, after_map + 6.6) {
                shot(&mut at, "explosion");
            }
            if once(&mut at, 22, after_map + 7.3) {
                let exploded = at.sounds.contains_key("Explosion");
                at.check(exploded, "thrown charge explodes");
                send(&mut client, &ClientMessage::Chat("/heal".into()));
            }
            // (59.4 - 61.6: `other_player_check` shows a fake second player.)
            if at.timer > after_map + 10.3 {
                next_step(&mut at);
            }
        }
        100 => {
            let Some(rock) = at.rock else {
                at.check(false, "nearby mineable rock exists for glint test");
                exit.write(AppExit::error());
                return;
            };
            let initial = corrosion_world::objects::default_weakpoint_index(rock.id);
            let visible = rock.weakpoint((initial + 1) % corrosion_world::objects::WEAKPOINT_COUNT).unwrap();
            let Some(collider) = rock.collider() else { return };
            let (radius, target) = match collider {
                corrosion_world::collision::Shape::Sphere { center, radius } => (radius, center),
                corrosion_world::collision::Shape::Cylinder { base, radius, height } => (radius, base + Vec3::Y * (height * 0.5)),
                _ => (1.0, rock.position),
            };
            if once(&mut at, 0, 0.1) {
                let side = Vec3::new(visible.normal.x, 0.0, visible.normal.z).normalize_or(Vec3::X);
                let stand = rock.position + side * (radius + 0.65);
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", stand.x, stand.z)));
                send(&mut client, &ClientMessage::Chat("/give stone_pickaxe 1".into()));
                at.rock_last_hit_before = local.last_hit;
            }
            if once(&mut at, 1, 0.8) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "stone_pickaxe", 3);
            }
            if at.timer < 1.2 {
                return;
            }
            let eye = motor.state.position + Vec3::Y * 1.65;
            let to = target - eye;
            look.yaw = (-to.x).atan2(-to.z);
            look.pitch = (to.y / Vec2::new(to.x, to.z).length().max(0.1)).atan();
            if once(&mut at, 3, 1.4) {
                send(&mut client, &ClientMessage::Primary { origin: eye, dir: to.normalize() });
            }
            if at.timer > 8.0 {
                mouse.release(MouseButton::Left);
                let accepted = local.last_hit != at.rock_last_hit_before;
                at.check(accepted, "server accepted the rock pickaxe hit");
                let checked = at.done & (1 << 31) != 0;
                at.check(checked, "rock glint visibility check completed");
                if at.failures.is_empty() {
                    info!("AUTOTEST RESULT: tree X and white rock glint checks passed");
                    exit.write(AppExit::Success);
                } else {
                    error!("AUTOTEST RESULT: {} weakpoint checks failed: {:?}", at.failures.len(), at.failures);
                    exit.write(AppExit::error());
                }
            }
        }
        // Visit each biome via /tp.
        s if s >= 13 && s - 13 < at.biome_targets.len() * 2 => {
            let idx = (s - 13) / 2;
            let (biome, target) = at.biome_targets[idx];
            if (s - 13) % 2 == 0 {
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", target.x, target.z)));
                look.pitch = -0.08;
                if biome == Biome::Coastal {
                    // Face the sea.
                    look.yaw = 0.0;
                    look.pitch = -0.18;
                }
                next_step(&mut at);
            } else if (loaded && at.timer > 2.0) || at.timer > 20.0 {
                info!("AUTOTEST at {:?} {}", biome, motor.state.position);
                at.check(motor.state.position.distance(target) < 20.0, &format!("teleported to {biome:?}"));
                shot(&mut at, &format!("{biome:?}").to_lowercase());
                next_step(&mut at);
            }
        }
        _ => {
            if at.timer > 1.5 {
                let n = at.fps.len().max(1) as f32;
                let avg = at.fps.iter().sum::<f32>() / n;
                let mut sorted = at.fps.clone();
                sorted.sort_by(f32::total_cmp);
                let p5 = sorted.get(sorted.len() / 20).copied().unwrap_or(0.0);
                info!("AUTOTEST done in {:.1}s: avg {avg:.1} FPS, 5th percentile {p5:.1} FPS", at.total);
                let mut sounds: Vec<_> = at.sounds.iter().map(|(k, v)| format!("{k}x{v}")).collect();
                sounds.sort();
                info!("AUTOTEST sounds triggered: {}", sounds.join(" "));
                let steps = at.sounds.keys().any(|k| k.starts_with("Step"));
                at.check(steps, "footstep sounds triggered by walking");
                for expected in ["ChopWood", "UiOpen", "Build", "DoorOpen"] {
                    let heard = at.sounds.contains_key(expected);
                    at.check(heard, &format!("sound '{expected}' triggered by gameplay"));
                }
                if at.failures.is_empty() {
                    info!("AUTOTEST RESULT: all checks passed");
                    exit.write(AppExit::Success);
                } else {
                    error!("AUTOTEST RESULT: {} check(s) failed: {:?}", at.failures.len(), at.failures);
                    exit.write(AppExit::error());
                }
            }
        }
    }
    if at.total > 300.0 {
        error!("AUTOTEST timed out at step {}", at.step);
        exit.write(AppExit::error());
    }
}

/// `CORROSION_MENU_SHOT=file.png`: screenshots the main menu after 10 s (the
/// game's own frame, not the desktop) and quits. Used to check menu screens.
fn menu_shot(time: Res<Time>, mut commands: Commands, mut t: Local<f32>, mut exit: MessageWriter<AppExit>) {
    let before = *t;
    *t += time.delta_secs();
    if before < 10.0 && *t >= 10.0
        && let Some(path) = std::env::var_os("CORROSION_MENU_SHOT")
    {
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(std::path::PathBuf::from(path)));
    }
    if *t > 12.0 {
        exit.write(AppExit::Success);
    }
}

/// Village step only: injects a second player ("Wanderer", holding a metal pickaxe) through the
/// normal network message path, stands them in front of the camera and checks that their
/// name tag shows and the pickaxe is in their hand.
#[allow(clippy::too_many_arguments)]
fn other_player_check(
    mut at: ResMut<Autotest>,
    mut commands: Commands,
    mut out: MessageWriter<crate::net::NetMessage>,
    data: Res<Data>,
    world: Option<Res<GameWorld>>,
    cam: Query<&GlobalTransform, With<crate::player::PlayerCamera>>,
    mut dummy: Query<(&mut crate::remote::RemoteEntity, &mut Transform, &mut Visibility)>,
    held: Query<&crate::remote::HeldItemView>,
    labels: Query<(&Text, &InheritedVisibility)>,
) {
    const ID: corrosion_network::NetId = corrosion_network::NetId(0xFFFF_FF00);
    if at.step != 12 || at.timer < 59.4 {
        return;
    }
    let spawn_bit = 1 << 28;
    if at.done & spawn_bit == 0 {
        at.done |= spawn_bit;
        out.write(crate::net::NetMessage(corrosion_network::ServerMessage::EntitySpawned { id: ID, kind: corrosion_network::EntityKind::Player { name: "Wanderer".into() } }));
        return;
    }
    let (Ok(eye), Some(world)) = (cam.single(), world) else { return };
    let pickaxe = Some(data.0.items.expect_id("metal_pickaxe"));
    for (mut r, mut tf, mut vis) in &mut dummy {
        if r.id != ID {
            continue;
        }
        let fwd = eye.forward().as_vec3();
        let flat = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
        let mut p = eye.translation() + flat * 4.0;
        p.y = world.generator.ground_height(p.x, p.z);
        let v = (eye.translation() - p).normalize_or_zero();
        r.position = p;
        r.held = pickaxe;
        *tf = Transform::from_translation(p).with_rotation(Quat::from_rotation_y((-v.x).atan2(-v.z)));
        *vis = Visibility::Inherited;
    }
    let shot_bit = 1 << 29;
    if at.timer >= 60.6 && at.done & shot_bit == 0 {
        at.done |= shot_bit;
        let tag = labels.iter().any(|(t, v)| t.0 == "Wanderer" && v.get());
        at.check(tag, "other players have a name tag");
        at.check(held.iter().any(|h| Some(h.0) == pickaxe), "other players hold their item");
        if std::env::var_os("CORROSION_AUTOTEST_NO_SCREENSHOTS").is_none() {
            at.shots += 1;
            let path = at.out_dir.join(format!("{:02}_other_player.png", at.shots));
            info!("AUTOTEST screenshot {}", path.display());
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        }
    }
    let gone_bit = 1 << 30;
    if at.timer >= 61.6 && at.done & gone_bit == 0 {
        at.done |= gone_bit;
        out.write(crate::net::NetMessage(corrosion_network::ServerMessage::EntityDespawned(ID)));
    }
}

