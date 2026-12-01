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
use crate::world::GameWorld;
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

fn take_test_screenshot(commands: &mut Commands, at: &mut Autotest, name: &str) -> PathBuf {
    at.shots += 1;
    let path = at.out_dir.join(format!("{:02}_{name}.png", at.shots));
    let _ = std::fs::create_dir_all(&at.out_dir);
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
    path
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
                        let path = take_test_screenshot(&mut commands, &mut at, "dropped_item_animation");
                        info!("AUTOTEST screenshot {}", path.display());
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
    wood_before: u32,
    /// One-shot actions already performed in the current step.
    done: u32,
    sounds: std::collections::HashMap<String, u32>,
    failures: Vec<String>,
    dropped_item_pose: Option<(NetId, f32, f32, Quat)>,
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
                // Same biome all around, level ground (the base needs two flat foundations),
                // and clear of ruins and roads.
                let heights: Vec<f32> = [(-6.0, -6.0), (6.0, -6.0), (-6.0, 6.0), (6.0, 6.0), (0.0, 0.0)].iter().map(|(dx, dz)| g.ground_height(x + dx, z + dz)).collect();
                let level = heights.iter().fold(f32::MIN, |a, b| a.max(*b)) - heights.iter().fold(f32::MAX, |a, b| a.min(*b)) < 0.8;
                if level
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
    world.objects.for_each_in(from - Vec3::splat(120.0), from + Vec3::splat(120.0), |o| {
        if o.kind.class() == ObjectClass::Tree && o.position.y > 1.0 {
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
    (diagnostics, weather, mut partner, mut next_menu): (
        Res<DiagnosticsStore>,
        Res<crate::weather::WeatherState>,
        ResMut<crate::trade_ui::TradePartner>,
        ResMut<NextState<InGameMenu>>,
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
            let dir = Vec3::new(pos.x - tree.position.x, 0.0, pos.z - tree.position.z).normalize_or(Vec3::X);
            let stand = tree.position + dir * 1.5;
            send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", stand.x, stand.z)));
            at.wood_before = count("wood");
            next_step(&mut at);
        }
        // Aim at the trunk and chop with the hand rock for 8 seconds.
        3 => {
            let Some(tree) = at.tree else { return };
            if at.timer < 1.2 {
                return; // wait for the teleport and chunk rebuild
            }
            let eye = pos + Vec3::Y * 1.65;
            let to = tree.position + Vec3::Y * 1.2 - eye;
            look.yaw = (-to.x).atan2(-to.z);
            look.pitch = (to.y / Vec2::new(to.x, to.z).length()).atan();
            mouse.press(MouseButton::Left);
            if at.timer > 9.0 {
                mouse.release(MouseButton::Left);
                let wood = count("wood");
                info!("AUTOTEST wood {} -> {wood}", at.wood_before);
                let gained = wood > at.wood_before;
                at.check(gained, "chopping a tree yields wood (server authoritative)");
                shot(&mut at, "gathering");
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
            let target = at.biome_targets.iter().find(|(b, _)| *b == Biome::Grassland).map(|t| t.1).unwrap_or(pos);
            if once(&mut at, 0, 0.0) {
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", target.x, target.z)));
                for g in ["/give wood 6000", "/give stone 3000", "/give building_plan 1", "/give hammer 1", "/give wooden_door 1", "/give storage_box 1", "/give campfire 1", "/give rain_barrel 1", "/give tool_cupboard 1"] {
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
            look.pitch = -0.6;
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
        // Grow the base with direct build requests relative to the first foundation.
        8 => {
            let Some(b) = structures.buildings.buildings.first().cloned() else {
                at.step = 13;
                return;
            };
            let w = |l: Vec3| b.to_world(l);
            if once(&mut at, 0, 0.1) {
                use corrosion_gameplay::building::PieceKind::*;
                let yaw = look.yaw;
                let mut build = |kind, l: Vec3| send(&mut client, &ClientMessage::Build { kind, aim: w(l), yaw, rotation: 0 });
                build(Foundation, Vec3::new(3.0, 0.0, 0.0));
                build(Wall, Vec3::new(-1.4, 1.0, 0.0));
                build(Wall, Vec3::new(0.0, 1.0, -1.4));
                build(Wall, Vec3::new(0.0, 1.0, 1.4));
                build(Window, Vec3::new(3.0, 1.0, -1.4));
                build(Wall, Vec3::new(3.0, 1.0, 1.4));
                build(Doorway, Vec3::new(4.4, 1.0, 0.0));
                build(Floor, Vec3::new(0.0, 3.0, 0.0));
                build(Floor, Vec3::new(3.0, 3.0, 0.0));
            }
            if once(&mut at, 1, 1.0) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "hammer", 3);
            }
            if once(&mut at, 2, 2.0) {
                // Upgrade some walls (hammer in hand).
                let walls: Vec<_> = b.pieces.iter().map(|p| p.id).collect();
                let current = structures.buildings.get(b.id).map(|b| b.pieces.clone()).unwrap_or_default();
                for (i, p) in current.iter().enumerate() {
                    let tier = match i % 3 {
                        0 => corrosion_gameplay::building::Tier::Stone,
                        1 => corrosion_gameplay::building::Tier::Wood,
                        _ => corrosion_gameplay::building::Tier::Metal,
                    };
                    if p.kind != corrosion_gameplay::building::PieceKind::Foundation || i == 0 {
                        send(&mut client, &ClientMessage::Upgrade { piece: p.id, tier });
                    }
                }
                let _ = walls;
            }
            if once(&mut at, 3, 3.0) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "wooden_door", 4);
            }
            if once(&mut at, 4, 4.0) {
                send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(4.5, 1.0, 0.0)), yaw: 0.0 });
            }
            if once(&mut at, 5, 4.5) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "storage_box", 5);
            }
            if once(&mut at, 6, 5.5) {
                send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(-0.6, 0.1, 0.6)), yaw: b.yaw });
            }
            if once(&mut at, 7, 6.0) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "campfire", 5);
            }
            if once(&mut at, 8, 7.0) {
                send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(3.0, 0.1, 0.3)), yaw: 0.0 });
            }
            if once(&mut at, 11, 7.2) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "rain_barrel", 5);
            }
            if once(&mut at, 12, 7.45) {
                // Outside, beside the base, under the open sky.
                let p = w(Vec3::new(1.5, 0.0, -3.4));
                send(&mut client, &ClientMessage::Deploy { aim: Vec3::new(p.x, world.generator.ground_height(p.x, p.z), p.z), yaw: 0.0 });
            }
            if once(&mut at, 9, 7.6)
                && let Some(door) = structures.deployables.values().find(|d| d.kind.is_door())
            {
                // Walk up to the door (admin teleport) and open it.
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", door.position.x + 1.6, door.position.z + 1.6)));
            }
            if once(&mut at, 10, 8.2)
                && let Some(door) = structures.deployables.values().find(|d| d.kind.is_door())
            {
                send(&mut client, &ClientMessage::UseDeployable { id: door.id });
            }
            if once(&mut at, 13, 8.4) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "tool_cupboard", 5);
            }
            if once(&mut at, 14, 8.8) {
                send(&mut client, &ClientMessage::Deploy { aim: w(Vec3::new(0.7, 0.1, -0.7)), yaw: b.yaw });
            }
            if at.timer > 9.3 {
                let pieces = structures.buildings.buildings.first().map_or(0, |b| b.pieces.len());
                info!("AUTOTEST base has {pieces} pieces, {} deployables", structures.deployables.len());
                at.check(pieces >= 9, "base built: foundations, walls, window, doorway, floors");
                let upgraded = structures.buildings.buildings.first().is_some_and(|b| b.pieces.iter().any(|p| p.tier == corrosion_gameplay::building::Tier::Stone));
                at.check(upgraded, "hammer upgrades pieces to stone");
                at.check(structures.deployables.values().any(|d| d.kind.is_door()), "door fitted in the doorway");
                at.check(structures.deployables.values().any(|d| d.kind == DeployableKind::StorageBox), "storage box placed");
                at.check(structures.deployables.values().any(|d| d.kind == DeployableKind::RainBarrel), "rain barrel placed");
                at.check(
                    structures.deployables.values().any(|d| d.kind == DeployableKind::ToolCupboard && d.attached_to.is_some()),
                    "tool cupboard placed on the base",
                );
                next_step(&mut at);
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
            if once(&mut at, 0, 0.0) {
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
                info!("AUTOTEST wetness {:.3}", local.vitals.wetness);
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
                info!("AUTOTEST snowfall: {:?} falling {:.2}", weather.precipitation, weather.falling());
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
                next_menu.set(InGameMenu::Map);
            }
            if once(&mut at, 16, 51.0) {
                at.check(*menu.get() == InGameMenu::Map, "map opens");
                shot(&mut at, "map");
            }
            if once(&mut at, 17, 51.7) {
                next_menu.set(InGameMenu::None);
            }
            // Throw an explosive charge onto open ground ahead and watch it go off.
            if once(&mut at, 18, 52.0) {
                send(&mut client, &ClientMessage::Chat("/give explosive_charge 1".into()));
            }
            if once(&mut at, 19, 52.5) {
                equip_to_hotbar(&mut client, &mut keys, &local, &data, "explosive_charge", 5);
            }
            if once(&mut at, 23, 52.6) {
                // Turn away from the trader so the blast is in view.
                look.yaw += std::f32::consts::PI;
            }
            if once(&mut at, 20, 53.2) {
                look.pitch = -0.25;
                let dir = Quat::from_euler(EulerRot::YXZ, look.yaw, look.pitch, 0.0) * Vec3::NEG_Z;
                let eye = motor.state.position + Vec3::Y * 1.62;
                send(&mut client, &ClientMessage::Primary { origin: eye, dir });
            }
            if once(&mut at, 21, 58.3) {
                shot(&mut at, "explosion");
            }
            if once(&mut at, 22, 59.0) {
                let exploded = at.sounds.contains_key("Explosion");
                at.check(exploded, "thrown charge explodes");
                send(&mut client, &ClientMessage::Chat("/heal".into()));
            }
            // (59.4 - 61.6: `other_player_check` shows a fake second player.)
            if at.timer > 62.0 {
                next_step(&mut at);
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
        at.shots += 1;
        let path = at.out_dir.join(format!("{:02}_other_player.png", at.shots));
        info!("AUTOTEST screenshot {}", path.display());
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }
    let gone_bit = 1 << 30;
    if at.timer >= 61.6 && at.done & gone_bit == 0 {
        at.done |= gone_bit;
        out.write(crate::net::NetMessage(corrosion_network::ServerMessage::EntityDespawned(ID)));
    }
}

