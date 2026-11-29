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
        if let Some(out_dir) = autotest_dir() {
            app.insert_resource(Autotest { out_dir, ..default() })
                .add_systems(Startup, |mut commands: Commands| {
                    commands.spawn(TEST_POINTER);
                })
                .add_systems(Update, start_game.run_if(in_state(AppState::MainMenu)))
                .add_systems(Update, drive_ui.run_if(in_state(InGameMenu::Inventory)))
                .add_systems(PreUpdate, drive.after(bevy::input::InputSystems).run_if(in_state(AppState::InGame)));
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
    failures: Vec<String>,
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
    for biome in [Biome::TemperateForest, Biome::Grassland, Biome::DenseWoodland, Biome::Desert, Biome::Swamp, Biome::RockyMountains, Biome::Snow] {
        let step = 48.0;
        let mut z = step;
        'search: while z < size - step {
            let mut x = step;
            while x < size - step {
                let r = 56.0;
                if [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)].iter().all(|(dx, dz)| g.biome_at(x + dx, z + dz) == biome) {
                    out.push((biome, Vec3::new(x, g.ground_height(x, z), z)));
                    break 'search;
                }
                x += step;
            }
            z += step;
        }
    }
    out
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
    diagnostics: Res<DiagnosticsStore>,
    local: Res<LocalState>,
    data: Res<Data>,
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
        info!("AUTOTEST screenshot {}", path.display());
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    };
    let pos = motor.state.position;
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
                at.check(count("hand_rock") == 1, "starter kit received from server");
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
            if at.timer > 0.5 {
                at.check(*menu.get() == InGameMenu::None, "inventory screen closes");
                next_step(&mut at);
            }
        }
        // Visit each biome via /tp.
        s if s >= 6 && s - 6 < at.biome_targets.len() * 2 => {
            let idx = (s - 6) / 2;
            let (biome, target) = at.biome_targets[idx];
            if (s - 6) % 2 == 0 {
                send(&mut client, &ClientMessage::Chat(format!("/tp {} {}", target.x, target.z)));
                look.pitch = -0.08;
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
