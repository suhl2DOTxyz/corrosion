//! Authoritative player simulation: movement validation, actions, inventory,
//! crafting, vitals, death and respawn.

use bevy::prelude::*;
use bevy_renet::RenetServer;
use corrosion_gameplay::gathering::BARE_HANDS;
use corrosion_gameplay::movement::{MoveMode, fall_damage};
use corrosion_gameplay::survival::{Exposure, Vitals};
use corrosion_items::def::MeleeDef;
use corrosion_items::inventory::MAX_CONDITION;
use corrosion_items::{ContainerId, ItemStack, SlotRef};
use corrosion_network::{Channel, ClientMessage, InventoryAction, ServerMessage};
use corrosion_shared::{Vec3, WATER_LEVEL};
use corrosion_world::collision::{CollisionWorld, Shape, cylinder_vs_shape, ray_shape};
use corrosion_world::store::HitTarget;

use crate::net::{broadcast, new_character, send};
use crate::state::*;

/// Seconds dropped items stay in the world.
const DROPPED_ITEM_LIFETIME: f64 = 600.0;
/// Interaction reach in metres.
const INTERACT_RANGE: f32 = 2.6;

/// Validates and applies client movement reports.
pub fn handle_moves(
    mut incoming: MessageReader<Incoming>,
    state: Res<ServerState>,
    mut server: ResMut<RenetServer>,
    mut q: Query<(&ServerPlayer, &mut Body, &mut PlayerVitals), Without<Dead>>,
    mut scratch: Local<Vec<Shape>>,
) {
    let params = &state.move_params;
    let now = state.clock;
    for msg in incoming.read() {
        let ClientMessage::Move(m) = &msg.msg else { continue };
        let Ok((player, mut body, mut vitals)) = q.get_mut(msg.entity) else { continue };
        // Drop stale or duplicated unreliable packets.
        if m.seq <= body.last_seq && body.last_seq.wrapping_sub(m.seq) < (1 << 30) {
            continue;
        }
        body.last_seq = m.seq;
        let finite = m.position.is_finite() && m.velocity.is_finite() && m.yaw.is_finite() && m.pitch.is_finite();
        let reason = if !finite {
            Some("non-finite values")
        } else {
            validate_move(&state, &body, &vitals.0, m.position, m.mode, now, &mut scratch)
        };
        if let Some(reason) = reason {
            body.violations += 1.0;
            body.correction_pending = true;
            debug!("Rejected move from '{}': {reason}", player.name);
            continue;
        }
        body.correction_pending = false;

        // Fall damage, computed from the server-observed trajectory.
        let was_airborne = body.mode == MoveMode::Airborne;
        match m.mode {
            MoveMode::Airborne => body.fall_peak = body.fall_peak.max(m.position.y),
            MoveMode::Swimming => body.fall_peak = m.position.y,
            MoveMode::Grounded => {
                if was_airborne {
                    let drop = (body.fall_peak - m.position.y).max(0.0);
                    let speed = (2.0 * params.gravity * drop).sqrt();
                    let dmg = fall_damage(speed);
                    if dmg > 0.0 {
                        vitals.0.damage(dmg);
                        if dmg > 15.0 {
                            vitals.0.bleeding = vitals.0.bleeding.max(0.5);
                        }
                    }
                }
                body.fall_peak = m.position.y;
            }
        }
        body.position = m.position;
        body.velocity = m.velocity;
        body.yaw = m.yaw;
        body.pitch = m.pitch.clamp(-1.6, 1.6);
        body.mode = m.mode;
        body.crouch = m.crouch.clamp(0.0, 1.0);
        body.sprinting = m.sprinting && vitals.0.can_sprint();
        body.jumped |= m.jumped;
        body.last_move_time = now;
    }
    // Send corrections for rejected moves, at most four per second per player.
    for (player, mut body, _) in &mut q {
        if body.correction_pending && now - body.last_teleport > 0.25 {
            body.correction_pending = false;
            body.last_teleport = now;
            send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Teleport { position: body.position, velocity: Vec3::ZERO });
        }
    }
}

/// Returns `Some(reason)` if a reported position is not physically plausible.
fn validate_move(state: &ServerState, body: &Body, vitals: &Vitals, pos: Vec3, mode: MoveMode, now: f64, scratch: &mut Vec<Shape>) -> Option<&'static str> {
    let p = &state.move_params;
    let size = state.generator.size();
    if pos.x < 0.0 || pos.z < 0.0 || pos.x > size || pos.z > size {
        return Some("out of bounds");
    }
    let dt = (now - body.last_move_time).clamp(1.0 / 60.0, 1.0) as f32;
    let max_speed = if vitals.can_sprint() { p.sprint_speed } else { p.walk_speed * 1.1 };
    let max_speed = max_speed.max(Vec3::new(body.velocity.x, 0.0, body.velocity.z).length());
    let horizontal = Vec3::new(pos.x - body.position.x, 0.0, pos.z - body.position.z).length();
    if horizontal > max_speed * 1.35 * dt + 0.8 {
        return Some("moved too fast");
    }
    let rise = pos.y - body.position.y;
    if mode != MoveMode::Swimming && rise > p.jump_speed * dt + p.step_height + 0.7 {
        return Some("rose too fast");
    }
    let ground = state.generator.ground_height(pos.x, pos.z);
    if pos.y < ground - 0.6 && pos.y > WATER_LEVEL - 50.0 {
        return Some("below terrain");
    }
    // Must not be standing inside solid objects.
    let penetrating = state.with_collision(|col| {
        scratch.clear();
        let r = p.radius * 0.7;
        let h = p.crouch_height * 0.9;
        col.collect_shapes(pos - Vec3::new(r, 0.0, r), pos + Vec3::new(r, h, r), scratch);
        scratch.iter().any(|s| {
            cylinder_vs_shape(pos + Vec3::Y * 0.5, r, h - 0.5, 0.0, false, s).is_some_and(|c| c.push.length() > 0.3)
        })
    });
    if penetrating {
        return Some("inside an object");
    }
    None
}

/// Melee stats of the active hotbar item (bare hands if none).
fn active_melee(state: &ServerState, inv: &PlayerInv) -> (MeleeDef, Option<usize>) {
    let slot = inv.active as usize;
    if let Some(stack) = inv.inv.hotbar.get(slot)
        && let Some(m) = &state.data.items.get(stack.item).melee
    {
        return (m.clone(), Some(slot));
    }
    (BARE_HANDS, None)
}

/// Adds items to a player's inventory, dropping whatever does not fit.
fn give(commands: &mut Commands, state: &mut ServerState, inv: &mut PlayerInv, sync: &mut SyncState, at: Vec3, stack: ItemStack) {
    sync.gained.push(stack);
    sync.inventory = true;
    if let Some(rest) = inv.inv.add(&state.data.items, stack) {
        drop_stack(commands, state, at, rest);
    }
}

pub fn drop_stack(commands: &mut Commands, state: &mut ServerState, at: Vec3, stack: ItemStack) {
    let net_id = state.alloc_net_id();
    let ground = state.generator.ground_height(at.x, at.z).max(WATER_LEVEL);
    commands.spawn(DroppedItem {
        net_id,
        stack,
        position: Vec3::new(at.x, ground + 0.15, at.z),
        expires: state.clock + DROPPED_ITEM_LIFETIME,
    });
}

/// Primary actions, interaction, hotbar, inventory, crafting, respawn and chat.
pub fn handle_actions(
    mut commands: Commands,
    mut incoming: MessageReader<Incoming>,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    mut players: Query<(
        &ServerPlayer,
        &mut Body,
        &mut PlayerVitals,
        &mut PlayerInv,
        &mut PlayerCrafting,
        &mut SyncState,
        &mut Cooldowns,
        Has<Dead>,
    )>,
    dropped: Query<(Entity, &DroppedItem)>,
) {
    let now = state.clock;
    for msg in incoming.read() {
        let Ok((player, mut body, mut vitals, mut inv, mut crafting, mut sync, mut cd, dead)) = players.get_mut(msg.entity) else {
            continue;
        };
        let state = &mut *state;
        match &msg.msg {
            ClientMessage::Move(_) => {}
            ClientMessage::Chat(text) if text.starts_with('/') => {
                let reply = run_command(state, &mut commands, text, &mut body, &mut vitals.0, &mut inv, &mut sync);
                if body.correction_pending {
                    body.correction_pending = false;
                    body.last_teleport = now;
                    send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Teleport { position: body.position, velocity: Vec3::ZERO });
                }
                send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice(reply));
            }
            ClientMessage::Chat(text) => {
                let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
                if !text.trim().is_empty() {
                    info!("[chat] {}: {text}", player.name);
                    broadcast(&mut server, Channel::Reliable, &ServerMessage::Chat { from: player.name.clone(), text });
                }
            }
            ClientMessage::Respawn { bag } => {
                if dead {
                    let seed = (state.clock * 1000.0) as u64 ^ player.net_id.0 as u64;
                    let mut fresh = new_character(state, &player.name, seed);
                    if let Some(bag_id) = bag
                        && let Some(d) = state.deployables.get(bag_id)
                        && d.owner == player.identity
                    {
                        let ready = state.bag_ready_at.get(bag_id).copied().unwrap_or(0.0);
                        if ready <= now {
                            fresh.position = d.position + Vec3::Y * 0.3;
                            state.bag_ready_at.insert(*bag_id, now + 120.0);
                        } else {
                            send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice(format!("Sleeping bag ready in {:.0}s", ready - now)));
                            continue;
                        }
                    }
                    *body = Body::at(fresh.position, fresh.yaw, now);
                    vitals.0 = fresh.vitals;
                    inv.inv = fresh.inventory;
                    inv.active = 0;
                    crafting.queue = Default::default();
                    commands.entity(msg.entity).remove::<Dead>();
                    sync.inventory = true;
                    sync.crafting = true;
                    sync.vitals_timer = 0.0;
                    send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Respawned { position: fresh.position });
                    send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Teleport { position: fresh.position, velocity: Vec3::ZERO });
                    send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::ActiveSlot(0));
                }
            }
            _ if dead => {}
            ClientMessage::SelectSlot(s) => {
                inv.active = (*s).min(5);
            }
            ClientMessage::Primary { origin, dir } => {
                let (melee, slot) = active_melee(state, &inv);
                if now + 0.08 < cd.next_primary {
                    continue; // swinging faster than the tool allows
                }
                cd.next_primary = now + melee.swing_time as f64;
                body.swing_until = now + 0.3;
                let eye = body.eye(&state.move_params);
                let dir = dir.normalize_or_zero();
                if origin.distance(eye) > 1.5 || dir == Vec3::ZERO {
                    continue;
                }
                let hit = state.with_collision(|col| col.raycast(eye, dir, melee.range + 0.3));
                let Some((ray_hit, HitTarget::Object(id))) = hit else { continue };
                let Some(object) = state.objects.get(id) else { continue };
                let Some(result) = state.nodes.gather(&state.node_table, &object, &melee, false, now) else { continue };
                // Tool wear.
                if let Some(slot) = slot
                    && let Some(stack) = inv.inv.hotbar.slots[slot].as_mut()
                    && state.data.items.get(stack.item).durable
                {
                    let wear = (melee.wear_per_hit * MAX_CONDITION as f32).round() as u16;
                    stack.condition = stack.condition.saturating_sub(wear.max(1));
                    if stack.condition == 0 {
                        inv.inv.hotbar.slots[slot] = None;
                        send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice("Your tool broke".into()));
                    }
                    sync.inventory = true;
                }
                let rate = state.config.gather_rate;
                for mut s in result.items {
                    s.count = ((s.count as f32) * rate).round().max(1.0) as u16;
                    give(&mut commands, state, &mut inv, &mut sync, body.position, s);
                }
                send(
                    &mut server,
                    player.client_id,
                    Channel::Reliable,
                    &ServerMessage::NodeHit { id, point: ray_hit.point, health_fraction: result.health_fraction },
                );
                if result.depleted {
                    broadcast(&mut server, Channel::Reliable, &ServerMessage::ObjectsRemoved(vec![id]));
                }
            }
            ClientMessage::Interact { origin, dir } => {
                if now + 0.05 < cd.next_interact {
                    continue;
                }
                cd.next_interact = now + 0.35;
                let eye = body.eye(&state.move_params);
                let dir = dir.normalize_or_zero();
                if origin.distance(eye) > 1.5 || dir == Vec3::ZERO {
                    continue;
                }
                // Candidates: dropped items, pickup nodes, water.
                let mut best_item: Option<(f32, Entity, DroppedItem)> = None;
                for (e, d) in &dropped {
                    let sphere = Shape::Sphere { center: d.position + Vec3::Y * 0.1, radius: 0.45 };
                    if let Some(h) = ray_shape(eye, dir, INTERACT_RANGE, &sphere)
                        && best_item.as_ref().is_none_or(|b| h.distance < b.0)
                    {
                        best_item = Some((h.distance, e, d.clone()));
                    }
                }
                let world_hit = state.with_collision(|col| col.raycast(eye, dir, INTERACT_RANGE));
                let world_dist = world_hit.map_or(f32::MAX, |h| h.0.distance);
                if let Some((dist, e, item)) = best_item
                    && dist < world_dist
                {
                    commands.entity(e).despawn();
                    give(&mut commands, state, &mut inv, &mut sync, body.position, item.stack);
                    continue;
                }
                if let Some((_, HitTarget::Object(id))) = world_hit
                    && let Some(object) = state.objects.get(id)
                    && let Some(result) = state.nodes.gather(&state.node_table, &object, &BARE_HANDS, true, now)
                {
                    for s in result.items {
                        give(&mut commands, state, &mut inv, &mut sync, body.position, s);
                    }
                    broadcast(&mut server, Channel::Reliable, &ServerMessage::ObjectsRemoved(vec![id]));
                    continue;
                }
                // Drinking: the view ray crosses the water surface within reach over deep enough water.
                if dir.y < -0.05 && eye.y > WATER_LEVEL {
                    let t = (eye.y - WATER_LEVEL) / -dir.y;
                    let p = eye + dir * t;
                    if t <= INTERACT_RANGE + 0.6 && t < world_dist + 0.05 && state.generator.ground_height(p.x, p.z) < WATER_LEVEL - 0.15 {
                        vitals.0.drink(12.0);
                        sync.vitals_timer = 0.0;
                    }
                }
            }
            ClientMessage::Inventory(action) => {
                let items = &state.data.items;
                match *action {
                    InventoryAction::Move { from, to, amount } => {
                        let _ = inv.inv.move_item(items, from, to, amount);
                    }
                    InventoryAction::Split(slot) => {
                        inv.inv.split(slot);
                    }
                    InventoryAction::Drop { slot, amount } => {
                        if let Some(stack) = inv.inv.take_from(slot, amount.max(1)) {
                            let (fwd, _) = corrosion_gameplay::movement::yaw_basis(body.yaw);
                            let at = body.position + fwd * 1.2;
                            drop_stack(&mut commands, state, at, stack);
                        }
                    }
                    InventoryAction::Use(slot) => use_item(state, &mut inv, &mut vitals.0, slot),
                }
                sync.inventory = true;
            }
            ClientMessage::Craft { recipe, count } => {
                let stations = crate::structures::stations_near(state, body.position);
                let known = crafting.known.clone();
                match crafting.queue.enqueue(&state.data.recipes, *recipe, *count, &mut inv.inv, &known, &stations) {
                    Ok(_) => {
                        sync.inventory = true;
                        sync.crafting = true;
                    }
                    Err(e) => send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice(e.to_string())),
                }
            }
            ClientMessage::CancelCraft { job } => {
                for refund in crafting.queue.cancel(&state.data.recipes, *job) {
                    if let Some(rest) = inv.inv.add(&state.data.items, refund) {
                        drop_stack(&mut commands, state, body.position, rest);
                    }
                }
                sync.inventory = true;
                sync.crafting = true;
            }
            // Building, deployables and containers are handled in `structures`.
            _ => {}
        }
    }
}

/// Admin / single-player chat commands. Returns the reply shown to the player.
fn run_command(
    state: &mut ServerState,
    commands: &mut Commands,
    text: &str,
    body: &mut Body,
    vitals: &mut Vitals,
    inv: &mut PlayerInv,
    sync: &mut SyncState,
) -> String {
    let mut parts = text.split_whitespace();
    let cmd = parts.next().unwrap_or("");
    let args: Vec<&str> = parts.collect();
    if !state.config.allow_cheats {
        return "Commands are disabled on this server".into();
    }
    match cmd {
        "/tp" => {
            let nums: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
            let [x, z] = nums[..] else { return "usage: /tp <x> <z>".into() };
            let size = state.generator.size();
            let (x, z) = (x.clamp(1.0, size - 1.0), z.clamp(1.0, size - 1.0));
            body.position = Vec3::new(x, state.generator.ground_height(x, z).max(WATER_LEVEL) + 0.5, z);
            body.fall_peak = body.position.y;
            body.velocity = Vec3::ZERO;
            body.correction_pending = true;
            format!("Teleported to {x:.0} {z:.0}")
        }
        "/give" => {
            let Some(name) = args.first() else { return "usage: /give <item> [count]".into() };
            let count: u16 = args.get(1).and_then(|c| c.parse().ok()).unwrap_or(1);
            let Some(item) = state.data.items.id(name) else { return format!("unknown item '{name}'") };
            let stack = ItemStack::new(item, count.max(1));
            give(commands, state, inv, sync, body.position, stack);
            format!("Gave {count} {name}")
        }
        "/time" => match args.first().and_then(|h| h.parse::<f32>().ok()) {
            Some(h) => {
                state.time_of_day = h.rem_euclid(24.0);
                format!("Time set to {:.1}", state.time_of_day)
            }
            None => "usage: /time <hour>".into(),
        },
        "/heal" => {
            vitals.health = 100.0;
            vitals.food = 100.0;
            vitals.water = 100.0;
            vitals.bleeding = 0.0;
            sync.vitals_timer = 0.0;
            "Healed".into()
        }
        _ => format!("unknown command {cmd} (try /tp /give /time /heal)"),
    }
}

/// Eats, applies or equips the item in a slot.
fn use_item(state: &ServerState, inv: &mut PlayerInv, vitals: &mut Vitals, slot: SlotRef) {
    let items = &state.data.items;
    let Some(stack) = inv.inv.get(slot).copied() else { return };
    let def = items.get(stack.item);
    if let Some(c) = &def.consumable {
        vitals.consume(c);
        inv.inv.take_from(slot, 1);
    } else if let Some(w) = &def.wearable {
        let wear_slot = SlotRef::new(ContainerId::Wear, w.slot.index());
        if slot.container == ContainerId::Wear {
            // Take it off: move to the first free main slot.
            if let Some(free) = inv.inv.main.slots.iter().position(Option::is_none) {
                let _ = inv.inv.move_item(items, slot, SlotRef::new(ContainerId::Main, free), None);
            }
        } else {
            let _ = inv.inv.move_item(items, slot, wear_slot, None);
        }
    }
}

/// Advances crafting queues and delivers finished items.
pub fn tick_crafting(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<ServerState>,
    mut q: Query<(&Body, &mut PlayerInv, &mut PlayerCrafting, &mut SyncState), Without<Dead>>,
) {
    let dt = time.delta_secs();
    for (body, mut inv, mut crafting, mut sync) in &mut q {
        if crafting.queue.jobs.is_empty() {
            continue;
        }
        let jobs_before = crafting.queue.jobs.len();
        let done = crafting.queue.tick(&state.data.recipes, dt);
        if !done.is_empty() || crafting.queue.jobs.len() != jobs_before {
            sync.crafting = true;
        }
        for stack in done {
            give(&mut commands, &mut state, &mut inv, &mut sync, body.position, stack);
        }
    }
}

/// Survival simulation and death.
pub fn tick_vitals(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    mut q: Query<(Entity, &ServerPlayer, &mut Body, &mut PlayerVitals, &mut PlayerInv, &mut SyncState), Without<Dead>>,
) {
    let dt = time.delta_secs();
    for (entity, player, mut body, mut vitals, mut inv, mut sync) in &mut q {
        let insulation: f32 = inv.inv.worn(&state.data.items).map(|(_, w)| w.insulation).sum();
        let env = Exposure {
            air_temperature_c: state.air_temperature(body.position),
            heat_sources_c: crate::structures::heat_near(&state, body.position),
            insulation_c: insulation,
            in_water: body.mode == MoveMode::Swimming || body.position.y < WATER_LEVEL - 0.6,
            rain: 0.0,
            sprinting: body.sprinting && body.velocity.length() > 1.0,
            jumped: std::mem::take(&mut body.jumped),
            radiation: 0.0,
        };
        let report = vitals.0.tick(&state.survival, &env, dt);
        sync.vitals_timer -= dt;
        if vitals.0.is_dead() || report.died {
            let v = &vitals.0;
            let cause = if v.water <= 0.0 {
                "You died of thirst"
            } else if v.food <= 0.0 {
                "You starved to death"
            } else if v.feels_like_c < 0.0 {
                "You froze to death"
            } else if v.bleeding > 0.0 {
                "You bled out"
            } else {
                "You died"
            };
            info!("'{}' died: {cause}", player.name);
            commands.entity(entity).insert(Dead);
            // Drop everything where the player fell.
            let i = &mut inv.inv;
            let all: Vec<ItemStack> = i
                .main
                .slots
                .iter_mut()
                .chain(i.hotbar.slots.iter_mut())
                .chain(i.wear.slots.iter_mut())
                .filter_map(Option::take)
                .collect();
            for (i, s) in all.into_iter().enumerate() {
                let a = i as f32 * 2.4;
                let at = body.position + Vec3::new(a.cos(), 0.0, a.sin()) * (0.4 + i as f32 * 0.05);
                drop_stack(&mut commands, &mut state, at, s);
            }
            sync.inventory = true;
            sync.vitals_timer = 0.0;
            send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Died { cause: cause.into() });
        }
    }
}

/// Sends changed per-player state to its owner.
pub fn sync_players(
    mut server: ResMut<RenetServer>,
    mut q: Query<(&ServerPlayer, &PlayerVitals, &PlayerInv, &PlayerCrafting, &mut SyncState)>,
) {
    for (player, vitals, inv, crafting, mut sync) in &mut q {
        let c = player.client_id;
        if sync.inventory {
            sync.inventory = false;
            send(&mut server, c, Channel::Reliable, &ServerMessage::Inventory(inv.inv.clone()));
        }
        if sync.crafting {
            sync.crafting = false;
            send(&mut server, c, Channel::Reliable, &ServerMessage::Crafting(crafting.queue.jobs.iter().cloned().collect()));
        }
        if !sync.gained.is_empty() {
            let gained = std::mem::take(&mut sync.gained);
            send(&mut server, c, Channel::Reliable, &ServerMessage::ItemsGained(gained));
        }
        if sync.vitals_timer <= 0.0 {
            sync.vitals_timer = 0.5;
            send(&mut server, c, Channel::Unreliable, &ServerMessage::Vitals(vitals.0.clone()));
        }
    }
}
