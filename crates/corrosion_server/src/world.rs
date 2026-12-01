//! World clock, resource respawns, dropped items, replication and saving.

use std::collections::HashSet;

use bevy::prelude::*;
use bevy_renet::RenetServer;
use corrosion_gameplay::movement::MoveMode;
use corrosion_network::{Channel, EntityKind, EntityState, NetId, ServerMessage, anim};

use crate::net::{broadcast, send};
use crate::persistence::{DroppedItemRecord, PlayerRecord, SAVE_VERSION, SaveData, write_save};
use crate::state::*;

/// Players are replicated within this radius.
const PLAYER_RELEVANCE: f32 = 450.0;
/// Animals are replicated within this radius.
const ANIMAL_RELEVANCE: f32 = 220.0;
/// Dropped items are replicated within this radius.
const ITEM_RELEVANCE: f32 = 90.0;

pub fn tick_world(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    dropped: Query<(Entity, &DroppedItem)>,
) {
    let dt = time.delta_secs_f64();
    state.clock += dt;
    state.tick += 1;
    let day = state.config.day_length_secs as f64;
    state.time_of_day = ((state.time_of_day as f64 + dt * 24.0 / day) % 24.0) as f32;
    // Weather drifts towards its target; it starts settled when the server boots.
    let target = state.target_weather();
    if state.tick == 1 {
        state.weather = target;
    } else {
        // Natural fronts roll in slowly; admin changes settle within seconds.
        let seconds = if state.weather_override.is_some() { 2.0 } else { 30.0 };
        state.weather.approach(&target, dt as f32, seconds);
    }

    // Respawn depleted nodes once per second.
    if state.tick.is_multiple_of(state.config.tick_rate as u64) {
        let now = state.clock;
        let restored = state.nodes.respawn_due(now);
        if !restored.is_empty() {
            broadcast(&mut server, Channel::Reliable, &ServerMessage::ObjectsRestored(restored));
        }
        for (e, d) in &dropped {
            if d.expires <= now {
                commands.entity(e).despawn();
            }
        }
    }
}

/// Restores saved ground items before the server accepts clients.
pub fn spawn_saved_drops(mut commands: Commands, mut state: ResMut<ServerState>) {
    for saved in std::mem::take(&mut state.saved_drops) {
        if !saved.remaining_lifetime.is_finite()
            || saved.remaining_lifetime <= 0.0
            || !saved.position.is_finite()
            || saved.stack.count == 0
        {
            continue;
        }
        let net_id = state.alloc_net_id();
        commands.spawn(DroppedItem {
            net_id,
            stack: saved.stack,
            position: saved.position,
            expires: state.clock + saved.remaining_lifetime,
        });
    }
}

/// Sends entity spawn/despawn events and snapshots to each client.
pub fn replicate(
    state: Res<ServerState>,
    mut server: ResMut<RenetServer>,
    mut viewers: Query<(&ServerPlayer, &Body, &mut SyncState)>,
    players: Query<(&ServerPlayer, &Body, &PlayerInv, Has<Dead>)>,
    dropped: Query<&DroppedItem>,
    animals: Query<&crate::animals::Animal>,
    corpses: Query<&crate::animals::Corpse>,
) {
    // 15 Hz at the default 30 Hz tick.
    if !state.tick.is_multiple_of(2) {
        return;
    }
    let now = state.clock;
    let time_of_day = state.time_of_day;
    let weather = state.weather;
    for (viewer, vbody, mut sync) in &mut viewers {
        let mut relevant: HashSet<NetId> = HashSet::new();
        let mut states = Vec::new();
        let mut spawns = Vec::new();
        for (p, body, inv, dead) in &players {
            if p.net_id == viewer.net_id || body.position.distance(vbody.position) > PLAYER_RELEVANCE {
                continue;
            }
            relevant.insert(p.net_id);
            if !sync.replicated.contains(&p.net_id) {
                spawns.push((p.net_id, EntityKind::Player { name: p.name.clone() }));
            }
            let mut flags = 0;
            if body.crouch > 0.5 {
                flags |= anim::CROUCH;
            }
            if body.sprinting {
                flags |= anim::SPRINT;
            }
            match body.mode {
                MoveMode::Airborne => flags |= anim::AIRBORNE,
                MoveMode::Swimming => flags |= anim::SWIMMING,
                MoveMode::Grounded => {}
            }
            if body.swing_until > now {
                flags |= anim::SWING;
            }
            if dead {
                flags |= anim::DEAD;
            }
            let held = inv.inv.hotbar.get(inv.active as usize).map(|s| s.item);
            states.push(EntityState { id: p.net_id, position: body.position, yaw: body.yaw, pitch: body.pitch, flags, held });
        }
        for d in &dropped {
            if d.position.distance(vbody.position) > ITEM_RELEVANCE {
                continue;
            }
            relevant.insert(d.net_id);
            if !sync.replicated.contains(&d.net_id) {
                spawns.push((d.net_id, EntityKind::DroppedItem { item: d.stack.item, count: d.stack.count }));
            }
            states.push(EntityState { id: d.net_id, position: d.position, yaw: 0.0, pitch: 0.0, flags: 0, held: None });
        }
        for a in &animals {
            if a.position.distance(vbody.position) > ANIMAL_RELEVANCE {
                continue;
            }
            relevant.insert(a.net_id);
            if !sync.replicated.contains(&a.net_id) {
                spawns.push((a.net_id, EntityKind::Animal { species: a.species }));
            }
            let mut flags = 0;
            if a.intent.speed > a.species.def().walk_speed + 0.5 {
                flags |= anim::SPRINT;
            }
            if a.attacking_until > now {
                flags |= anim::SWING;
            }
            let moving = if a.intent.speed > 0.0 { a.intent.speed } else { 0.0 };
            states.push(EntityState { id: a.net_id, position: a.position, yaw: a.yaw, pitch: moving.min(10.0), flags, held: None });
        }
        for c in &corpses {
            if c.position.distance(vbody.position) > ITEM_RELEVANCE {
                continue;
            }
            relevant.insert(c.net_id);
            if !sync.replicated.contains(&c.net_id) {
                spawns.push((c.net_id, EntityKind::Corpse { species: c.species }));
            }
            states.push(EntityState { id: c.net_id, position: c.position, yaw: c.yaw, pitch: 0.0, flags: anim::DEAD, held: None });
        }
        let gone: Vec<NetId> = sync.replicated.difference(&relevant).copied().collect();
        for id in gone {
            send(&mut server, viewer.client_id, Channel::Reliable, &ServerMessage::EntityDespawned(id));
        }
        for (id, kind) in spawns {
            send(&mut server, viewer.client_id, Channel::Reliable, &ServerMessage::EntitySpawned { id, kind });
        }
        sync.replicated = relevant;
        send(&mut server, viewer.client_id, Channel::Unreliable, &ServerMessage::Snapshot { time: now, time_of_day, weather, entities: states });
    }
}

/// Builds the save from the server state and online players.
pub fn build_save(
    state: &ServerState,
    players: &Query<(&ServerPlayer, &Body, &PlayerVitals, &PlayerInv, &PlayerCrafting, Has<Dead>)>,
    dropped: &Query<&DroppedItem>,
) -> SaveData {
    let mut all = state.offline_players.clone();
    for (p, body, vitals, inv, crafting, dead) in players.iter() {
        all.insert(
            p.identity.clone(),
            PlayerRecord {
                name: p.name.clone(),
                position: body.position,
                yaw: body.yaw,
                vitals: vitals.0.clone(),
                inventory: inv.inv.clone(),
                active_slot: inv.active,
                known_recipes: crafting.known.iter().copied().collect(),
                crafting: crafting.queue.clone(),
                dead,
                play_time: p.play_time_before + (state.clock - p.session_start),
            },
        );
    }
    SaveData {
        version: SAVE_VERSION,
        world: state.world_settings(),
        world_time: state.clock,
        time_of_day: state.time_of_day,
        nodes: state.nodes.clone(),
        players: all,
        buildings: state.buildings.clone(),
        deployables: state.deployables.values().cloned().collect(),
        next_deployable: state.next_deployable,
        worldgen: corrosion_world::WORLDGEN_VERSION,
        dropped_items: dropped
            .iter()
            .filter_map(|d| {
                let remaining_lifetime = d.expires - state.clock;
                (remaining_lifetime.is_finite()
                    && remaining_lifetime > 0.0
                    && d.position.is_finite()
                    && d.stack.count > 0)
                    .then_some(DroppedItemRecord {
                        stack: d.stack,
                        position: d.position,
                        remaining_lifetime,
                    })
            })
            .collect(),
    }
}

pub fn save_now(
    state: &ServerState,
    players: &Query<(&ServerPlayer, &Body, &PlayerVitals, &PlayerInv, &PlayerCrafting, Has<Dead>)>,
    dropped: &Query<&DroppedItem>,
) {
    let started = std::time::Instant::now();
    let data = build_save(state, players, dropped);
    match write_save(&state.config.save_dir, &data) {
        Ok(()) => info!(
            "World saved to {} ({} players, {} depleted nodes) in {:?}",
            state.config.save_dir.display(),
            data.players.len(),
            data.nodes.depleted.len(),
            started.elapsed()
        ),
        Err(e) => error!("SAVE FAILED: {e}"),
    }
}

pub fn autosave(
    mut state: ResMut<ServerState>,
    players: Query<(&ServerPlayer, &Body, &PlayerVitals, &PlayerInv, &PlayerCrafting, Has<Dead>)>,
    dropped: Query<&DroppedItem>,
) {
    let interval = state.config.autosave_secs as f64;
    if interval > 0.0 && state.clock - state.last_save >= interval {
        state.last_save = state.clock;
        save_now(&state, &players, &dropped);
    }
}

/// Saves, disconnects everyone and exits when shutdown is requested.
pub fn handle_shutdown(
    signal: Res<ShutdownSignal>,
    state: Res<ServerState>,
    players: Query<(&ServerPlayer, &Body, &PlayerVitals, &PlayerInv, &PlayerCrafting, Has<Dead>)>,
    dropped: Query<&DroppedItem>,
    mut server: ResMut<RenetServer>,
    mut exit: MessageWriter<AppExit>,
    mut done: Local<bool>,
) {
    if *done || !signal.requested() {
        return;
    }
    *done = true;
    info!("Shutting down: saving world");
    broadcast(&mut server, Channel::Reliable, &ServerMessage::Notice("Server is shutting down".into()));
    save_now(&state, &players, &dropped);
    exit.write(AppExit::Success);
}
