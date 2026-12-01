//! Game audio: recorded CC0 effects and ambient loops (`recorded`, falling back
//! to procedurally synthesised ones), spatial playback, and the systems that
//! trigger sounds from gameplay.
//!
//! Audio is never required: if the output device is missing, Bevy simply
//! plays nothing and the game continues.

pub mod library;
pub mod recorded;
pub mod synth;

use std::collections::HashMap;
use std::sync::Arc;

use bevy::audio::{AudioSinkPlayback, GlobalVolume, SpatialListener, SpatialScale, Volume};
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use corrosion_gameplay::ai::Species;
use corrosion_gameplay::building::BuildingId;
use corrosion_gameplay::deployables::DeployableId;
use corrosion_gameplay::movement::MoveMode;
use corrosion_network::{ServerMessage, anim};
use corrosion_shared::rng::Pcg32;
use corrosion_shared::{Vec3 as SVec3, WATER_LEVEL};
use corrosion_world::Biome;
use corrosion_world::objects::ObjectClass;
pub use library::{Ambience, Sfx};

use crate::environment::TimeOfDay;
use crate::game_state::LocalState;
use crate::interaction::SwingState;
use crate::net::{Data, NetMessage, Session};
use crate::player::{LocalPlayer, Motor, PlayerCamera};
use crate::remote::{AnimalView, RemoteEntity, RemotePlayerView};
use crate::settings::ClientSettings;
use crate::structures::ClientStructures;
use crate::world::GameWorld;
use crate::{AppState, InGameMenu};

pub struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PlaySfx>()
            .add_systems(Startup, build_sounds)
            .add_observer(|_: On<Activate>, mut out: MessageWriter<PlaySfx>| {
                out.write(PlaySfx::ui(Sfx::UiClick));
            })
            .add_systems(Update, (sync_global_volume, play_sounds))
            .add_systems(OnEnter(AppState::InGame), spawn_ambience)
            .add_systems(OnEnter(InGameMenu::Inventory), |mut o: MessageWriter<PlaySfx>| {
                o.write(PlaySfx::ui(Sfx::UiOpen));
            })
            .add_systems(OnExit(InGameMenu::Inventory), |mut o: MessageWriter<PlaySfx>| {
                o.write(PlaySfx::ui(Sfx::UiClose));
            })
            .add_systems(OnEnter(InGameMenu::Container), |mut o: MessageWriter<PlaySfx>| {
                o.write(PlaySfx::ui(Sfx::UiOpen));
            })
            .add_systems(
                Update,
                (attach_listener, footsteps, local_swings, remote_sounds, ambience_mix, fire_loops).run_if(in_state(AppState::InGame)),
            )
            .add_systems(Update, network_sounds.run_if(resource_exists::<Session>));
    }
}

/// Volume category (maps to a settings slider).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Effects,
    Ui,
}

/// Request to play a one-shot sound.
#[derive(Message, Clone, Copy, Debug)]
pub struct PlaySfx {
    pub sfx: Sfx,
    /// World position for spatial sounds; `None` plays it "in your head".
    pub at: Option<Vec3>,
    pub volume: f32,
    pub category: Category,
}

impl PlaySfx {
    pub fn at(sfx: Sfx, at: Vec3) -> Self {
        Self { sfx, at: Some(at), volume: 1.0, category: Category::Effects }
    }

    pub fn local(sfx: Sfx) -> Self {
        Self { sfx, at: None, volume: 1.0, category: Category::Effects }
    }

    pub fn ui(sfx: Sfx) -> Self {
        Self { sfx, at: None, volume: 1.0, category: Category::Ui }
    }

    pub fn volume(mut self, v: f32) -> Self {
        self.volume = v;
        self
    }
}

/// Distance in metres at which a spatial sound is at ~25% volume.
fn audible_range(s: Sfx) -> f32 {
    match s {
        Sfx::Explosion => 160.0,
        Sfx::PistolShot => 70.0,
        Sfx::WolfHowl => 90.0,
        Sfx::BearGrowl => 35.0,
        Sfx::ChopWood | Sfx::HitStone | Sfx::Build => 30.0,
        Sfx::BowShot | Sfx::DoorOpen | Sfx::DoorClose | Sfx::Hurt | Sfx::Splash => 22.0,
        _ => 14.0,
    }
}

#[derive(Resource)]
pub struct Sounds {
    sfx: HashMap<Sfx, Vec<Handle<AudioSource>>>,
    ambience: HashMap<Ambience, Handle<AudioSource>>,
}

fn source(buf: &synth::Buf) -> AudioSource {
    AudioSource { bytes: Arc::from(buf.to_wav()) }
}

fn build_sounds(mut commands: Commands, mut sources: ResMut<Assets<AudioSource>>) {
    let started = std::time::Instant::now();
    // Recorded CC0 samples where we have them, synthesised sounds otherwise.
    let ogg = |bytes: &'static [u8]| AudioSource { bytes: Arc::from(bytes) };
    let (mut recorded, mut synthesised) = (0, 0);
    let mut sfx = HashMap::new();
    for s in Sfx::ALL {
        let files = recorded::sfx(s);
        let handles: Vec<_> = if files.is_empty() {
            synthesised += 1;
            (0..s.variants()).map(|v| sources.add(source(&s.render(v)))).collect()
        } else {
            recorded += 1;
            files.iter().map(|b| sources.add(ogg(b))).collect()
        };
        sfx.insert(s, handles);
    }
    let ambience = Ambience::ALL
        .iter()
        .map(|a| {
            let src = recorded::ambience(*a).map_or_else(|| source(&a.render()), ogg);
            (*a, sources.add(src))
        })
        .collect();
    info!("Sound effects: {recorded} recorded, {synthesised} synthesised; ambient loops ready in {:?}", started.elapsed());
    commands.insert_resource(Sounds { sfx, ambience });
}

fn sync_global_volume(settings: Res<ClientSettings>, mut global: ResMut<GlobalVolume>) {
    if settings.is_changed() {
        global.volume = Volume::Linear(settings.audio.master_volume);
    }
}

fn play_sounds(
    mut commands: Commands,
    mut requests: MessageReader<PlaySfx>,
    sounds: Option<Res<Sounds>>,
    settings: Res<ClientSettings>,
    listener: Query<&GlobalTransform, With<SpatialListener>>,
    mut rng: Local<Option<Pcg32>>,
) {
    let Some(sounds) = sounds else { return };
    let rng = rng.get_or_insert_with(|| Pcg32::new(0x5EED));
    let ear = listener.single().ok().map(|t| t.translation());
    for r in requests.read() {
        let Some(variants) = sounds.sfx.get(&r.sfx) else { continue };
        let handle = variants[rng.below(variants.len() as u32) as usize].clone();
        let category = match r.category {
            Category::Effects => settings.audio.effects_volume,
            Category::Ui => settings.audio.ui_volume,
        };
        let volume = r.volume * category;
        if volume <= 0.001 {
            continue;
        }
        let speed = rng.range(0.93, 1.07);
        let mut playback = PlaybackSettings::DESPAWN.with_volume(Volume::Linear(volume)).with_speed(speed);
        let mut transform = Transform::default();
        if let (Some(at), Some(ear)) = (r.at, ear) {
            let range = audible_range(r.sfx);
            // Skip sounds that would be inaudible anyway.
            if at.distance(ear) > range * 3.0 {
                continue;
            }
            playback = playback.with_spatial(true);
            playback.spatial_scale = Some(SpatialScale::new(2.0 / range));
            transform = Transform::from_translation(at);
        }
        commands.spawn((AudioPlayer::new(handle), playback, transform));
    }
}

fn attach_listener(mut commands: Commands, cams: Query<Entity, Added<PlayerCamera>>) {
    for cam in &cams {
        commands.entity(cam).insert(SpatialListener::new(0.25));
    }
}

/// Footsteps by surface, plus landing thuds.
fn footsteps(
    time: Res<Time>,
    world: Option<Res<GameWorld>>,
    player: Query<&Motor, With<LocalPlayer>>,
    mut out: MessageWriter<PlaySfx>,
    mut travelled: Local<f32>,
) {
    let (Some(world), Ok(motor)) = (world, player.single()) else { return };
    let s = &motor.state;
    if s.landed_speed > 4.0 {
        out.write(PlaySfx::local(Sfx::Land).volume((s.landed_speed / 12.0).min(1.0)));
    }
    let p = s.position;
    let in_water = p.y < WATER_LEVEL - 0.15;
    if s.mode != MoveMode::Grounded && !(s.mode == MoveMode::Swimming && s.horizontal_speed() > 0.5) {
        return;
    }
    *travelled += s.horizontal_speed() * time.delta_secs();
    let stride = if s.sprinting {
        2.6
    } else if s.mode == MoveMode::Swimming {
        2.2
    } else {
        2.0
    };
    if *travelled < stride {
        return;
    }
    *travelled = 0.0;
    let ground = world.generator.ground_height(p.x, p.z);
    let sfx = if in_water || s.mode == MoveMode::Swimming {
        Sfx::StepWater
    } else if p.y > ground + 0.12 {
        // Standing on a building floor or a rock.
        Sfx::StepHard
    } else {
        match world.generator.biome_at(p.x, p.z) {
            Biome::Snow => Sfx::StepSnow,
            Biome::Desert | Biome::Coastal | Biome::Ocean => Sfx::StepSand,
            Biome::RockyMountains => Sfx::StepHard,
            _ => Sfx::StepGrass,
        }
    };
    let vol = if s.crouch > 0.5 { 0.35 } else if s.sprinting { 1.0 } else { 0.7 };
    out.write(PlaySfx::local(sfx).volume(vol));
}

/// Whoosh when the local player swings a melee tool.
fn local_swings(
    swing: Res<SwingState>,
    local: Res<LocalState>,
    data: Res<Data>,
    mut out: MessageWriter<PlaySfx>,
    mut last_anim: Local<f32>,
) {
    if swing.anim < *last_anim {
        let ranged = local.active_item().is_some_and(|s| data.0.items.get(s.item).ranged.is_some());
        if !ranged {
            out.write(PlaySfx::local(Sfx::Swing).volume(0.7));
        }
    }
    *last_anim = swing.anim;
}

/// Sounds triggered by server messages.
fn network_sounds(
    time: Res<Time>,
    mut messages: MessageReader<NetMessage>,
    world: Option<Res<GameWorld>>,
    local: Res<LocalState>,
    structures: Res<ClientStructures>,
    mut out: MessageWriter<PlaySfx>,
    mut prev: Local<NetSoundState>,
) {
    for NetMessage(m) in messages.read() {
        match m {
            ServerMessage::NodeHit { id, point, .. } => {
                let class = world.as_ref().and_then(|w| w.objects.get(*id)).map(|o| o.kind.class());
                let sfx = match class {
                    Some(ObjectClass::Rock) => Sfx::HitStone,
                    Some(ObjectClass::Plant) => Sfx::Rustle,
                    _ => Sfx::ChopWood,
                };
                out.write(PlaySfx::at(sfx, *point));
            }
            ServerMessage::ItemsGained(_) => {
                out.write(PlaySfx::local(Sfx::Pickup).volume(0.6));
            }
            ServerMessage::HitConfirm { killed } => {
                out.write(PlaySfx::local(Sfx::HitTick));
                out.write(PlaySfx::local(Sfx::HitFlesh).volume(if *killed { 1.0 } else { 0.6 }));
            }
            ServerMessage::Damaged { .. } => {
                out.write(PlaySfx::local(Sfx::Hurt));
            }
            ServerMessage::Died { .. } => {
                out.write(PlaySfx::local(Sfx::Death));
            }
            ServerMessage::ProjectileFired { origin, arrow, .. } => {
                // A shotgun announces every pellet; play one bang per trigger pull.
                let now = time.elapsed_secs_f64();
                if prev.last_shot.is_some_and(|(t, p)| now - t < 0.05 && p.distance(*origin) < 0.5) {
                    continue;
                }
                prev.last_shot = Some((now, *origin));
                out.write(PlaySfx::at(if *arrow { Sfx::BowShot } else { Sfx::PistolShot }, *origin));
            }
            ServerMessage::DeployableUpdated(d) if d.kind.is_door() => {
                if prev.doors.insert(d.id, d.active).is_some_and(|was| was != d.active) {
                    out.write(PlaySfx::at(if d.active { Sfx::DoorOpen } else { Sfx::DoorClose }, d.position + SVec3::Y));
                }
            }
            ServerMessage::BuildingUpdated(b) => {
                let count = b.pieces.len();
                let tiers: u32 = b.pieces.iter().map(|p| p.tier as u32).sum();
                if let Some((c, t)) = prev.buildings.insert(b.id, (count, tiers))
                    && (count > c || tiers > t)
                {
                    out.write(PlaySfx::at(Sfx::Build, b.origin + SVec3::Y));
                }
            }
            ServerMessage::Teleport { position, .. } if position.y < WATER_LEVEL - 0.5 => {
                out.write(PlaySfx::local(Sfx::Splash));
            }
            _ => {}
        }
    }
    let _ = structures;
    // Crafting finished: the total queued count dropped.
    let queued: u32 = local.crafting.iter().map(|j| j.remaining as u32).sum();
    if queued < prev.queued {
        out.write(PlaySfx::local(Sfx::CraftDone));
    }
    prev.queued = queued;
    // Eating / drinking: food or water jumped up.
    let (food, water) = (local.vitals.food, local.vitals.water);
    if prev.food > 0.0 && (food > prev.food + 2.5 || water > prev.water + 2.5) {
        out.write(PlaySfx::local(Sfx::Eat));
    }
    prev.food = food;
    prev.water = water;
}

#[derive(Default)]
struct NetSoundState {
    doors: HashMap<DeployableId, bool>,
    buildings: HashMap<BuildingId, (usize, u32)>,
    queued: u32,
    food: f32,
    water: f32,
    last_shot: Option<(f64, SVec3)>,
}

/// Swings of other players, wolf howls and bear growls.
fn remote_sounds(
    time: Res<Time>,
    players: Query<(Entity, &RemoteEntity), With<RemotePlayerView>>,
    animals: Query<(Entity, &RemoteEntity, &AnimalView)>,
    mut out: MessageWriter<PlaySfx>,
    mut swinging: Local<HashMap<Entity, bool>>,
    mut rng: Local<Option<Pcg32>>,
) {
    let rng = rng.get_or_insert_with(|| Pcg32::new(0xA1A1));
    let dt = time.delta_secs();
    for (e, r) in &players {
        let now = r.flags & anim::SWING != 0;
        if now && !swinging.get(&e).copied().unwrap_or(false) {
            out.write(PlaySfx::at(Sfx::Swing, r.position + SVec3::Y * 1.4));
        }
        swinging.insert(e, now);
    }
    for (e, r, view) in &animals {
        if view.dead {
            continue;
        }
        let attacking = r.flags & anim::SWING != 0;
        let was = swinging.insert(e, attacking).unwrap_or(false);
        match view.species {
            Species::Wolf => {
                // Occasional howls; snarls when biting.
                if rng.chance(dt / 45.0) {
                    out.write(PlaySfx::at(Sfx::WolfHowl, r.position + SVec3::Y));
                }
                if attacking && !was {
                    out.write(PlaySfx::at(Sfx::BearGrowl, r.position).volume(0.5));
                }
            }
            Species::Bear if (attacking && !was) || rng.chance(dt / 30.0) => {
                out.write(PlaySfx::at(Sfx::BearGrowl, r.position + SVec3::Y));
            }
            _ => {}
        }
    }
}

#[derive(Component)]
struct AmbientLoop(Ambience);

fn spawn_ambience(mut commands: Commands, sounds: Option<Res<Sounds>>) {
    let Some(sounds) = sounds else { return };
    for a in [Ambience::Wind, Ambience::Birds, Ambience::Crickets, Ambience::Waves, Ambience::Rain] {
        commands.spawn((
            AudioPlayer::new(sounds.ambience[&a].clone()),
            PlaybackSettings::LOOP.with_volume(Volume::SILENT),
            AmbientLoop(a),
            DespawnOnExit(AppState::InGame),
        ));
    }
}

/// Mixes the ambient beds from time of day, biome, altitude and the nearby coast.
fn ambience_mix(
    time: Res<Time>,
    tod: Res<TimeOfDay>,
    settings: Res<ClientSettings>,
    weather: Res<crate::weather::WeatherState>,
    world: Option<Res<GameWorld>>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut loops: Query<(&AmbientLoop, &mut AudioSink)>,
    mut levels: Local<HashMap<Ambience, f32>>,
) {
    let (Some(world), Ok(cam)) = (world, cam.single()) else { return };
    let p = cam.translation();
    let g = &world.generator;
    let day = corrosion_gameplay::environment::daylight(tod.hours);
    let biome = g.biome_at(p.x, p.z);
    let underwater = p.y < WATER_LEVEL;
    // Fraction of nearby points that are sea: how close the coast is.
    let mut wet = 0;
    for k in 0..12 {
        let a = k as f32 / 12.0 * std::f32::consts::TAU;
        if g.ground_height(p.x + a.cos() * 35.0, p.z + a.sin() * 35.0) < WATER_LEVEL {
            wet += 1;
        }
    }
    let leafy = matches!(biome, Biome::TemperateForest | Biome::DenseWoodland | Biome::Grassland | Biome::Swamp | Biome::AutumnWoodland);
    let exposed = matches!(biome, Biome::Snow | Biome::RockyMountains | Biome::Desert | Biome::Coastal | Biome::Tundra);
    let w = weather.current;
    // Animals fall quiet in the rain; wind follows the weather.
    let calm = 1.0 - w.rain.max(w.storm);
    let falling = weather.falling();
    let rain_level = match weather.precipitation {
        corrosion_gameplay::weather::Precipitation::Rain => falling * if weather.sheltered { 0.55 } else { 0.9 },
        // Snow is almost silent; a soft hiss in heavy snowfall.
        corrosion_gameplay::weather::Precipitation::Snow => falling * 0.12,
        corrosion_gameplay::weather::Precipitation::None => 0.0,
    };
    let target = |a: Ambience| -> f32 {
        let v: f32 = match a {
            Ambience::Wind => {
                let gusts = ((w.wind - 3.0) / 12.0).clamp(0.0, 0.6);
                (0.14 + (p.y / 150.0).clamp(0.0, 0.5) + if exposed { 0.2 } else { 0.0 } + gusts) * if weather.sheltered { 0.6 } else { 1.0 }
            }
            Ambience::Birds => day * calm * if leafy { 0.45 } else { 0.08 },
            Ambience::Crickets => (1.0 - day) * calm * if leafy { 0.35 } else { 0.05 },
            Ambience::Waves => (wet as f32 / 12.0) * (0.8 + 0.3 * w.storm),
            Ambience::Rain => rain_level,
            Ambience::Fire => 0.0,
        };
        if underwater { v * 0.15 } else { v }
    };
    let dt = time.delta_secs();
    for (l, mut sink) in &mut loops {
        let goal = target(l.0) * settings.audio.ambient_volume;
        let cur = levels.entry(l.0).or_insert(0.0);
        *cur += (goal - *cur) * (dt * 0.8).min(1.0);
        sink.set_volume(Volume::Linear(*cur));
    }
}

#[derive(Component)]
struct FireLoop;

/// Crackling loops for lit fires near the player.
fn fire_loops(
    mut commands: Commands,
    sounds: Option<Res<Sounds>>,
    settings: Res<ClientSettings>,
    structures: Res<ClientStructures>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut active: Local<HashMap<DeployableId, Entity>>,
) {
    let (Some(sounds), Ok(cam)) = (sounds, cam.single()) else { return };
    let p = cam.translation();
    let wanted: Vec<(DeployableId, Vec3)> = structures
        .deployables
        .values()
        .filter(|d| d.active && d.kind.burns() && d.position.distance(p) < 30.0)
        .map(|d| (d.id, d.position))
        .collect();
    active.retain(|id, e| {
        let keep = wanted.iter().any(|(w, _)| w == id);
        if !keep {
            commands.entity(*e).try_despawn();
        }
        keep
    });
    for (id, pos) in wanted {
        active.entry(id).or_insert_with(|| {
            let mut playback = PlaybackSettings::LOOP.with_volume(Volume::Linear(0.8 * settings.audio.ambient_volume)).with_spatial(true);
            playback.spatial_scale = Some(SpatialScale::new(2.0 / 10.0));
            commands
                .spawn((AudioPlayer::new(sounds.ambience[&Ambience::Fire].clone()), playback, Transform::from_translation(pos + SVec3::Y * 0.3), FireLoop, DespawnOnExit(AppState::InGame)))
                .id()
        });
    }
}
