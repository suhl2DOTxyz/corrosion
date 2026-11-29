//! Automated smoke test (`corrosion --autotest [out_dir]`) and F12 screenshots.
//!
//! The autotest starts a game, drives the real input path (simulated key
//! presses), visits several biomes, saves screenshots and logs performance,
//! then exits. It exists so rendering and gameplay can be verified without a
//! human at the keyboard.

use std::path::PathBuf;

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use corrosion_world::Biome;

use crate::AppState;
use crate::player::{LocalPlayer, Look, Motor};
use crate::terrain::TerrainStreamer;
use crate::world::GameWorld;

pub struct AutotestPlugin;

impl Plugin for AutotestPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, f12_screenshot);
        if let Some(out_dir) = autotest_dir() {
            app.insert_resource(Autotest { out_dir, ..default() })
                .add_systems(Update, start_game.run_if(in_state(AppState::MainMenu)))
                .add_systems(PreUpdate, drive.after(bevy::input::InputSystems).run_if(in_state(AppState::InGame)));
        }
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
}

fn start_game(mut next: ResMut<NextState<AppState>>) {
    next.set(AppState::InGame);
}

fn f12_screenshot(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>) {
    if keys.just_pressed(KeyCode::F12) {
        let dir = crate::settings::ClientSettings::user_config_dir()
            .map(|d| d.join("screenshots"))
            .unwrap_or_else(|| PathBuf::from("screenshots"));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            warn!("Cannot create screenshot dir: {e}");
            return;
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = dir.join(format!("corrosion-{stamp}.png"));
        info!("Saving screenshot to {}", path.display());
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }
}

fn find_biome_targets(world: &GameWorld) -> Vec<(Biome, Vec3)> {
    let g = &world.generator;
    let size = g.size();
    let mut out = Vec::new();
    for biome in [
        Biome::TemperateForest,
        Biome::Grassland,
        Biome::DenseWoodland,
        Biome::Desert,
        Biome::Swamp,
        Biome::RockyMountains,
        Biome::Snow,
    ] {
        let mut best: Option<Vec3> = None;
        let step = 48.0;
        let mut z = step;
        'search: while z < size - step {
            let mut x = step;
            while x < size - step {
                let r = 56.0;
                let inside = [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)]
                    .iter()
                    .all(|(dx, dz)| g.biome_at(x + dx, z + dz) == biome);
                if inside {
                    best = Some(Vec3::new(x, g.ground_height(x, z), z));
                    break 'search;
                }
                x += step;
            }
            z += step;
        }
        if let Some(p) = best {
            out.push((biome, p));
        }
    }
    out
}

fn drive(
    mut commands: Commands,
    mut at: ResMut<Autotest>,
    time: Res<Time>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    world: Option<Res<GameWorld>>,
    streamer: Option<Res<TerrainStreamer>>,
    diagnostics: Res<DiagnosticsStore>,
    mut player: Query<(&mut Motor, &mut Look), With<LocalPlayer>>,
    mut exit: MessageWriter<AppExit>,
) {
    let dt = time.delta_secs();
    at.timer += dt;
    at.total += dt;
    let Some(world) = world else { return };
    let Ok((mut motor, mut look)) = player.single_mut() else { return };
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

    match at.step {
        // Wait for terrain around spawn.
        0 => {
            if (loaded && at.timer > 2.0) || at.timer > 25.0 {
                info!("AUTOTEST spawned at {pos}, terrain ready after {:.1}s", at.total);
                at.biome_targets = find_biome_targets(&world);
                info!("AUTOTEST biome targets: {:?}", at.biome_targets);
                shot(&mut at, "spawn");
                at.step = 1;
                at.timer = 0.0;
            }
        }
        // Sprint forward for 4 seconds using the real keyboard path.
        1 => {
            keys.press(KeyCode::KeyW);
            keys.press(KeyCode::ShiftLeft);
            if at.timer > 4.0 {
                keys.release(KeyCode::KeyW);
                keys.release(KeyCode::ShiftLeft);
                info!("AUTOTEST after sprint: pos {} mode {:?}", motor.state.position, motor.state.mode);
                shot(&mut at, "after_sprint");
                at.step = 2;
                at.timer = 0.0;
            }
        }
        // Turn around and jump.
        2 => {
            look.yaw += dt * std::f32::consts::PI;
            if at.timer > 1.0 && at.timer < 1.1 {
                keys.press(KeyCode::Space);
            } else {
                keys.release(KeyCode::Space);
            }
            if at.timer > 1.6 {
                shot(&mut at, "turned");
                at.step = 3;
                at.timer = 0.0;
            }
        }
        // Visit each biome target.
        s if s >= 3 && s - 3 < at.biome_targets.len() * 2 => {
            let idx = (s - 3) / 2;
            let (biome, target) = at.biome_targets[idx];
            if (s - 3) % 2 == 0 {
                motor.state.position = target + Vec3::Y * 1.0;
                motor.state.velocity = Vec3::ZERO;
                look.pitch = -0.08;
                at.step += 1;
                at.timer = 0.0;
            } else if (loaded && at.timer > 1.5) || at.timer > 20.0 {
                info!("AUTOTEST at {:?} {}", biome, motor.state.position);
                shot(&mut at, &format!("{biome:?}").to_lowercase());
                at.step += 1;
                at.timer = 0.0;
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
                exit.write(AppExit::Success);
            }
        }
    }
    if at.total > 240.0 {
        error!("AUTOTEST timed out at step {}", at.step);
        exit.write(AppExit::error());
    }
}
