//! Authoritative building, hammer actions, deployables, doors and containers.

use bevy::prelude::*;
use bevy_renet::RenetServer;
use corrosion_gameplay::building::{BuildEnvironment, Building, BuildingId, PieceKind, Tier};
use corrosion_gameplay::deployables::{BARREL_CAPACITY, BARREL_FILL_RATE, BARREL_SIP};
use corrosion_gameplay::deployables::{CropKind, CropState, Deployable, DeployableId, DeployableKind, STATION_RADIUS, has_fuel, tick_burning};
use corrosion_gameplay::structures::{StructureHit, obstructed_by};
use corrosion_items::inventory::{move_within, transfer};
use corrosion_items::{ContainerId, ItemRegistry, ItemStack, PlayerInventory, SlotRef, Station};
use corrosion_network::{Channel, ClientMessage, InventoryAction, ServerMessage};
use corrosion_shared::Vec3;
use corrosion_world::collision::CollisionWorld;

use crate::net::{broadcast, send};
use crate::players::drop_stack;
use crate::state::*;

/// Reach for building and deploying.
const BUILD_RANGE: f32 = 6.0;
/// Reach for using doors and containers.
const USE_RANGE: f32 = 3.2;

fn harvest_crop(inventory: &mut PlayerInventory, items: &ItemRegistry, crop: CropState) -> Result<(), &'static str> {
    if !crop.ready() {
        return Err("The crop is not ready to harvest");
    }
    let rewards = crop.kind.harvest();
    let mut preview = inventory.clone();
    for (name, count) in rewards {
        let item = items.id(name).ok_or("A crop reward is missing from the item data")?;
        if preview.add(items, ItemStack::new(item, count)).is_some() {
            return Err("Make room in your inventory before harvesting");
        }
    }
    for (name, count) in rewards {
        let item = items.id(name).ok_or("A crop reward is missing from the item data")?;
        debug_assert!(inventory.add(items, ItemStack::new(item, count)).is_none());
    }
    Ok(())
}

/// Server-side environment used to validate placement.
pub struct ServerBuildEnv<'a> {
    pub state: &'a ServerState,
    pub players: &'a [Vec3],
}

impl BuildEnvironment for ServerBuildEnv<'_> {
    fn ground_height(&self, x: f32, z: f32) -> f32 {
        self.state.generator.ground_height(x, z)
    }

    fn obstructed(&self, center: Vec3, half: Vec3, yaw: f32) -> bool {
        let nodes = &self.state.nodes;
        obstructed_by(&self.state.objects, &|id| nodes.is_depleted(id), self.players, &mut self.state.deployables.values(), center, half, yaw)
    }
}

/// Broadcasts a building change and refreshes the collision index.
fn publish_building(state: &mut ServerState, server: &mut RenetServer, id: BuildingId) {
    match state.buildings.get(id).cloned() {
        Some(b) if !b.pieces.is_empty() => {
            state.structures.set_building(&b);
            broadcast(server, Channel::Reliable, &ServerMessage::BuildingUpdated(b));
        }
        _ => {
            state.buildings.buildings.retain(|b| b.id != id);
            state.structures.remove_building(id);
            // Doors mounted in removed doorways fall with them.
            let orphaned: Vec<DeployableId> = state
                .deployables
                .values()
                .filter(|d| d.attached_to.is_some_and(|p| state.buildings.find_piece(p).is_none()))
                .map(|d| d.id)
                .collect();
            for d in orphaned {
                remove_deployable(state, server, d);
            }
            broadcast(server, Channel::Reliable, &ServerMessage::BuildingRemoved(id));
        }
    }
}

/// Broadcasts a building change (used by combat when pieces are damaged).
pub fn publish_building_pub(state: &mut ServerState, server: &mut RenetServer, id: BuildingId) {
    publish_building(state, server, id);
}

/// Removes a deployable and spills its contents (used by combat).
pub fn remove_deployable_pub(state: &mut ServerState, server: &mut RenetServer, id: DeployableId) {
    remove_deployable(state, server, id);
}

/// Broadcasts a new or changed deployable (used by the ruin manager).
pub fn publish_deployable_pub(state: &mut ServerState, server: &mut RenetServer, id: DeployableId) {
    publish_deployable(state, server, id);
}

/// Spawns a loot bag holding a dead player's belongings.
pub fn spawn_loot_bag(state: &mut ServerState, server: &mut RenetServer, position: Vec3, items: Vec<ItemStack>, owner: &str) {
    if items.is_empty() {
        return;
    }
    state.next_deployable += 1;
    let mut d = Deployable::new(DeployableId(state.next_deployable), DeployableKind::LootBag, position, 0.0, owner);
    if let Some(inv) = d.container.as_mut() {
        for s in items {
            let _ = inv.add(&state.data.items, s);
        }
    }
    let id = d.id;
    state.deployables.insert(id, d);
    publish_deployable(state, server, id);
}

pub fn public_view(d: &Deployable) -> Deployable {
    Deployable { container: None, ..d.clone() }
}

fn publish_deployable(state: &mut ServerState, server: &mut RenetServer, id: DeployableId) {
    if let Some(d) = state.deployables.get(&id) {
        state.structures.set_deployable(d);
        broadcast(server, Channel::Reliable, &ServerMessage::DeployableUpdated(public_view(d)));
    }
}

fn remove_deployable(state: &mut ServerState, server: &mut RenetServer, id: DeployableId) {
    if let Some(d) = state.deployables.remove(&id) {
        state.structures.remove_deployable(id);
        broadcast(server, Channel::Reliable, &ServerMessage::DeployableRemoved(id));
        // Spill container contents.
        if let Some(inv) = d.container {
            for s in inv.slots.into_iter().flatten() {
                pending_drops(state).push((d.position + Vec3::Y * 0.3, s));
            }
        }
    }
}

/// Item drops that must be spawned by a system with `Commands`.
fn pending_drops(state: &mut ServerState) -> &mut Vec<(Vec3, ItemStack)> {
    &mut state.pending_drops
}

/// Stations near a position (for crafting).
pub fn stations_near(state: &ServerState, p: Vec3) -> Vec<Station> {
    if state.deployables.values().any(|d| d.kind == DeployableKind::Workbench && d.position.distance(p) <= STATION_RADIUS) {
        vec![Station::Workbench]
    } else {
        Vec::new()
    }
}

/// Warmth from nearby fires.
pub fn heat_near(state: &ServerState, p: Vec3) -> f32 {
    state
        .deployables
        .values()
        .filter(|d| d.active && d.kind.heat() > 0.0)
        .map(|d| {
            let dist = d.position.distance(p);
            d.kind.heat() * (1.0 - dist / corrosion_gameplay::deployables::HEAT_RADIUS).max(0.0)
        })
        .fold(0.0, f32::max)
}

pub fn handle_structures(
    mut commands: Commands,
    mut incoming: MessageReader<Incoming>,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    mut players: Query<(&ServerPlayer, &Body, &mut PlayerInv, &mut SyncState, Has<Dead>, &mut PlayerCrafting, &mut PlayerVitals)>,
) {
    let positions: Vec<Vec3> = players.iter().filter(|p| !p.4).map(|p| p.1.position).collect();
    for msg in incoming.read() {
        let Ok((player, body, mut inv, mut sync, dead, mut crafting, mut vitals)) = players.get_mut(msg.entity) else { continue };
        if dead {
            continue;
        }
        let state = &mut *state;
        let eye = body.eye(&state.move_params);
        let notice = |server: &mut RenetServer, text: String| send(server, player.client_id, Channel::Reliable, &ServerMessage::Notice(text));
        let holding = |name: &str| inv.inv.hotbar.get(inv.active as usize).is_some_and(|s| state.data.items.get(s.item).id == name);
        let hammer_action = matches!(msg.msg, ClientMessage::Upgrade { .. } | ClientMessage::Demolish { .. } | ClientMessage::Rotate { .. });
        if hammer_action && !holding("hammer") {
            continue;
        }
        match &msg.msg {
            ClientMessage::Build { kind, aim, yaw, rotation } => {
                let holding_plan = inv.inv.hotbar.get(inv.active as usize).is_some_and(|s| state.data.items.get(s.item).id == "building_plan");
                if !holding_plan || aim.distance(eye) > BUILD_RANGE || !aim.is_finite() {
                    continue;
                }
                let env = ServerBuildEnv { state, players: &positions };
                let placement = state.buildings.resolve(&env, *kind, *aim, *yaw, *rotation % 4);
                let identity = player.identity.clone();
                if let Err(e) = state.buildings.validate(&env, &placement, &|b: &Building| b.is_owner(&identity)) {
                    notice(&mut server, e.to_string());
                    continue;
                }
                let (item, cost) = Tier::Twig.cost_for(*kind);
                let Some(item_id) = state.data.items.id(item) else { continue };
                if inv.inv.count(item_id) < cost {
                    notice(&mut server, format!("Needs {cost} {item}"));
                    continue;
                }
                inv.inv.remove(item_id, cost);
                sync.inventory = true;
                let (bid, _) = state.buildings.place(&placement, &player.identity);
                publish_building(state, &mut server, bid);
                if placement.building.is_none() {
                    sync.authorised_dirty = true;
                }
            }
            ClientMessage::Upgrade { piece, tier } => {
                let Some((b, p)) = state.buildings.find_piece(*piece) else { continue };
                if !b.is_owner(&player.identity) {
                    notice(&mut server, "You are not authorised to build here".into());
                    continue;
                }
                if *tier <= p.tier || b.to_world(p.slot.local_base()).distance(eye) > BUILD_RANGE + 2.0 {
                    continue;
                }
                let (item, cost) = tier.cost_for(p.kind);
                let Some(item_id) = state.data.items.id(item) else { continue };
                if inv.inv.count(item_id) < cost {
                    notice(&mut server, format!("Needs {cost} {}", state.data.items.get(item_id).name));
                    continue;
                }
                inv.inv.remove(item_id, cost);
                sync.inventory = true;
                let bid = b.id;
                if let Some((b, idx)) = state.buildings.find_piece_mut(*piece) {
                    let p = &mut b.pieces[idx];
                    p.tier = *tier;
                    p.health = tier.max_health();
                }
                publish_building(state, &mut server, bid);
            }
            ClientMessage::Demolish { piece } => {
                let Some((b, _)) = state.buildings.find_piece(*piece) else { continue };
                if !b.is_owner(&player.identity) {
                    continue;
                }
                let bid = b.id;
                if let Some(b) = state.buildings.get_mut(bid) {
                    let removed = b.remove_with_collapse(&[*piece]);
                    info!("'{}' demolished {} piece(s)", player.name, removed.len());
                }
                publish_building(state, &mut server, bid);
            }
            ClientMessage::Rotate { piece } => {
                let Some((b, p)) = state.buildings.find_piece(*piece) else { continue };
                if !b.is_owner(&player.identity) || p.kind != PieceKind::Stairs {
                    continue;
                }
                let bid = b.id;
                if let Some((b, idx)) = state.buildings.find_piece_mut(*piece) {
                    b.pieces[idx].rotation = (b.pieces[idx].rotation + 1) % 4;
                }
                publish_building(state, &mut server, bid);
            }
            ClientMessage::Deploy { aim, yaw } => {
                let slot = inv.active as usize;
                let Some(stack) = inv.inv.hotbar.get(slot).copied() else { continue };
                let Some(kind) = state.data.items.get(stack.item).deploys.as_deref().and_then(DeployableKind::from_item) else { continue };
                if aim.distance(eye) > BUILD_RANGE || !aim.is_finite() {
                    continue;
                }
                match place_deployable(state, &positions, kind, *aim, *yaw, &player.identity) {
                    Ok(d) => {
                        inv.inv.hotbar.take(slot, 1);
                        sync.inventory = true;
                        let id = d.id;
                        state.deployables.insert(id, d);
                        publish_deployable(state, &mut server, id);
                        if kind == DeployableKind::SleepingBag {
                            sync.bags_dirty = true;
                        }
                    }
                    Err(e) => notice(&mut server, e),
                }
            }
            ClientMessage::UseDeployable { id } => {
                let Some(d) = state.deployables.get(id) else { continue };
                if d.position.distance(body.position) > USE_RANGE + 1.0 {
                    continue;
                }
                if d.kind == DeployableKind::RainBarrel {
                    let sip = d.fuel_left.min(BARREL_SIP);
                    if sip < 1.0 {
                        notice(&mut server, "The barrel is empty. Leave it out in the rain.".into());
                        continue;
                    }
                    if let Some(d) = state.deployables.get_mut(id) {
                        d.fuel_left -= sip;
                    }
                    vitals.0.drink(sip);
                    sync.vitals_timer = 0.0;
                    publish_deployable(state, &mut server, *id);
                    continue;
                }
                if d.kind == DeployableKind::PlanterBox {
                    match d.crop {
                        None => {
                            let slot = inv.active as usize;
                            let crop_kind = inv
                                .inv
                                .hotbar
                                .get(slot)
                                .and_then(|s| CropKind::from_seed_item(&state.data.items.get(s.item).id));
                            let Some(crop_kind) = crop_kind else {
                                notice(&mut server, "Hold plantable seeds/spores and use the planter".into());
                                continue;
                            };
                            inv.inv.hotbar.take(slot, 1);
                            sync.inventory = true;
                            if let Some(d) = state.deployables.get_mut(id) {
                                d.crop = Some(CropState::new(crop_kind));
                            }
                            notice(&mut server, format!("Planted {}. Rain will water the crop", crop_kind.label()));
                            publish_deployable(state, &mut server, *id);
                        }
                        Some(crop) if crop.ready() => {
                            if let Err(msg) = harvest_crop(&mut inv.inv, &state.data.items, crop) {
                                notice(&mut server, msg.into());
                                continue;
                            }
                            sync.inventory = true;
                            if let Some(d) = state.deployables.get_mut(id) {
                                d.crop = None;
                            }
                            notice(&mut server, format!("Harvested {}", crop.kind.label()));
                            publish_deployable(state, &mut server, *id);
                        }
                        Some(crop) => {
                            let growth = (crop.growth_secs / crop.kind.growth_secs() * 100.0).round();
                            notice(&mut server, format!("{} crop is growing ({growth:.0}%)", crop.kind.label()));
                        }
                    }
                    continue;
                }
                if d.kind == DeployableKind::ToolCupboard {
                    let building = d.attached_to.and_then(|p| state.buildings.find_piece(p)).map(|(b, _)| b.id);
                    let Some(b) = building.and_then(|bid| state.buildings.buildings.iter_mut().find(|b| b.id == bid)) else { continue };
                    let msg = if b.is_owner(&player.identity) {
                        b.owners.retain(|o| o != &player.identity);
                        "You are no longer authorised on this building"
                    } else if b.owners.len() >= corrosion_gameplay::deployables::MAX_AUTHORISED {
                        "The authorisation list is full"
                    } else {
                        b.owners.push(player.identity.clone());
                        "You are now authorised on this building"
                    };
                    sync.authorised_dirty = true;
                    notice(&mut server, msg.into());
                    continue;
                }
                if d.kind.is_door() {
                    let allowed = d.attached_to.and_then(|p| state.buildings.find_piece(p)).is_none_or(|(b, _)| b.is_owner(&player.identity));
                    if !allowed {
                        notice(&mut server, "The door is locked".into());
                        continue;
                    }
                    if let Some(d) = state.deployables.get_mut(id) {
                        d.active = !d.active;
                    }
                    publish_deployable(state, &mut server, *id);
                } else if d.container.is_some() {
                    sync.open_container = Some(*id);
                    sync.container_dirty = true;
                }
            }
            ClientMessage::ToggleBurning { id } => {
                let Some(d) = state.deployables.get_mut(id) else { continue };
                if !d.kind.burns() || d.position.distance(body.position) > USE_RANGE + 1.0 {
                    continue;
                }
                if d.active {
                    d.active = false;
                } else if has_fuel(d, &state.data.items) {
                    d.active = true;
                } else {
                    notice(&mut server, "Needs fuel (wood)".into());
                    continue;
                }
                publish_deployable(state, &mut server, *id);
            }
            ClientMessage::Research { table } => {
                match research(state, *table, body.position, &mut crafting.known) {
                    Ok(name) => {
                        send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::KnownRecipes(crafting.known.iter().copied().collect()));
                        send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice(format!("Learned: {name}")));
                        sync.container_dirty = true;
                    }
                    Err(e) => notice(&mut server, e),
                }
            }
            ClientMessage::CloseContainer => {
                sync.open_container = None;
            }
            ClientMessage::Inventory(InventoryAction::Move { from, to, amount }) => {
                let ext = |s: &SlotRef| matches!(s.container, ContainerId::External(_));
                if !ext(from) && !ext(to) {
                    continue; // handled by the player inventory system
                }
                let Some(open) = sync.open_container else { continue };
                let Some(d) = state.deployables.get_mut(&open) else { continue };
                if d.position.distance(body.position) > USE_RANGE + 1.5 {
                    sync.open_container = None;
                    continue;
                }
                let Some(container) = d.container.as_mut() else { continue };
                let items = &state.data.items;
                let open_id = open.0 as u64;
                let ok = match (from.container, to.container) {
                    (ContainerId::External(a), ContainerId::External(b)) if a == open_id && b == a => {
                        move_within(items, container, from.index as usize, to.index as usize, *amount)
                    }
                    (ContainerId::External(a), dst) if a == open_id => {
                        let Some(target) = inv.inv.container_mut(dst) else { continue };
                        if dst == ContainerId::Wear {
                            continue;
                        }
                        transfer(items, container, from.index as usize, target, to.index as usize, *amount)
                    }
                    (src, ContainerId::External(b)) if b == open_id => {
                        if src == ContainerId::Wear {
                            continue;
                        }
                        let Some(source) = inv.inv.container_mut(src) else { continue };
                        transfer(items, source, from.index as usize, container, to.index as usize, *amount)
                    }
                    _ => false,
                };
                if ok {
                    sync.inventory = true;
                    sync.container_dirty = true;
                }
            }
            _ => {}
        }
    }
    // Spawn drops queued by removals.
    let drops = std::mem::take(&mut state.pending_drops);
    for (at, stack) in drops {
        drop_stack(&mut commands, &mut state, at, stack);
    }
}

fn place_deployable(state: &mut ServerState, players: &[Vec3], kind: DeployableKind, aim: Vec3, yaw: f32, identity: &str) -> Result<Deployable, String> {
    // Doors mount in a doorway the player owns.
    if kind.is_door() {
        // The aim point is usually inside the opening, so look for the closest doorway.
        let hit = nearest_doorway(state, aim);
        let piece = match hit {
            Some((_, StructureHit::Piece(_, p))) => p,
            _ => return Err("Place doors in a doorway".into()),
        };
        let (b, p) = state.buildings.find_piece(piece).ok_or("Place doors in a doorway")?;
        if p.kind != PieceKind::Doorway {
            return Err("Place doors in a doorway".into());
        }
        if !b.is_owner(identity) {
            return Err("You are not authorised to build here".into());
        }
        if state.deployables.values().any(|d| d.attached_to == Some(piece)) {
            return Err("This doorway already has a door".into());
        }
        let base = b.to_world(p.slot.local_base());
        let door_yaw = b.yaw
            + match p.slot {
                corrosion_gameplay::building::Slot::Edge { axis: corrosion_gameplay::building::Axis::X, .. } => std::f32::consts::FRAC_PI_2,
                _ => 0.0,
            };
        state.next_deployable += 1;
        let mut d = Deployable::new(DeployableId(state.next_deployable), kind, base, door_yaw, identity);
        d.attached_to = Some(piece);
        return Ok(d);
    }
    // Everything else stands on terrain or on top of building floors.
    let ground = state.generator.ground_height(aim.x, aim.z);
    let floor = state.structures.raycast(aim + Vec3::Y * 0.8, -Vec3::Y, 1.6).map(|(h, _)| h.point.y);
    let y = floor.map_or(ground, |f| f.max(ground));
    if (aim.y - y).abs() > 1.2 {
        return Err("Place it on the ground or a floor".into());
    }
    let position = Vec3::new(aim.x, y, aim.z);
    // Tool cupboards stand on a floor of a building you are authorised on, one per building.
    let mut attach = None;
    if kind == DeployableKind::ToolCupboard {
        let hit = state.structures.raycast_building_piece(aim + Vec3::Y * 0.8, -Vec3::Y, 1.6);
        let Some((_, bid, piece)) = hit else {
            return Err("Place the tool cupboard on a floor of your base".into());
        };
        let Some((b, p)) = state.buildings.find_piece(piece) else {
            return Err("Place the tool cupboard on a floor of your base".into());
        };
        if b.id != bid || !matches!(p.kind, PieceKind::Foundation | PieceKind::Floor) {
            return Err("Place the tool cupboard on a floor of your base".into());
        }
        if !b.is_owner(identity) {
            return Err("You are not authorised to build here".into());
        }
        let has_one = state.deployables.values().any(|d| {
            d.kind == DeployableKind::ToolCupboard && d.attached_to.and_then(|p| state.buildings.find_piece(p)).is_some_and(|(o, _)| o.id == bid)
        });
        if has_one {
            return Err("This building already has a tool cupboard".into());
        }
        attach = Some(piece);
    }
    let half = kind.half_extents();
    let env = ServerBuildEnv { state, players };
    if env.obstructed(position + Vec3::Y * (half.y + 0.05), half, yaw) {
        return Err("Something is in the way".into());
    }
    // Walls, other pieces and deployables must not intersect it (the floor it stands on may).
    let radius = half.x.max(half.z) * 0.9;
    let base = position + Vec3::Y * 0.05;
    let walls_in_way = state.with_collision(|col| {
        let mut shapes = Vec::new();
        col.collect_shapes(base - Vec3::new(radius, 0.0, radius), base + Vec3::new(radius, half.y * 2.0, radius), &mut shapes);
        shapes.iter().any(|s| match *s {
            corrosion_world::collision::Shape::Box { center, half: h, yaw } | corrosion_world::collision::Shape::Ramp { center, half: h, yaw } => {
                corrosion_gameplay::structures::cylinder_overlaps_box(base, radius, half.y * 2.0 - 0.05, center, h, yaw)
            }
            _ => false,
        })
    });
    if walls_in_way {
        return Err("Something is in the way".into());
    }
    state.next_deployable += 1;
    let mut d = Deployable::new(DeployableId(state.next_deployable), kind, position, yaw, identity);
    d.attached_to = attach;
    Ok(d)
}

fn nearest_doorway(state: &ServerState, aim: Vec3) -> Option<(corrosion_world::collision::RayHit, StructureHit)> {
    let mut best: Option<(f32, StructureHit)> = None;
    for b in state.buildings.near(aim, 4.0) {
        for p in &b.pieces {
            if p.kind == PieceKind::Doorway {
                let d = b.to_world(p.slot.local_base() + Vec3::Y * 1.1).distance(aim);
                if d < 2.0 && best.is_none_or(|x| d < x.0) {
                    best = Some((d, StructureHit::Piece(b.id, p.id)));
                }
            }
        }
    }
    best.map(|(d, h)| (corrosion_world::collision::RayHit { distance: d, point: aim, normal: Vec3::Y }, h))
}

/// Burns fuel, grows rain-fed crops; keeps open-container views in sync.
pub fn tick_deployables(time: Res<Time>, mut state: ResMut<ServerState>, mut server: ResMut<RenetServer>, mut viewers: Query<(&ServerPlayer, &Body, &mut SyncState)>) {
    let dt = time.delta_secs();
    let state = &mut *state;
    let mut changed_containers = Vec::new();
    let mut toggled = Vec::new();
    for d in state.deployables.values_mut() {
        let was_active = d.active;
        if tick_burning(d, &state.data.items, dt) {
            changed_containers.push(d.id);
        }
        if was_active != d.active {
            toggled.push(d.id);
        }
    }
    // Rain barrels fill while rain falls on them (not under a roof, not in deserts).
    let weather = state.weather;
    let mut filled = Vec::new();
    for d in state.deployables.values_mut().filter(|d| d.kind == DeployableKind::RainBarrel) {
        let biome = state.generator.biome_at(d.position.x, d.position.z);
        let sheltered = state.structures.raycast(d.position + Vec3::Y * 1.1, Vec3::Y, 30.0).is_some();
        let rain = corrosion_gameplay::weather::rain_exposure(&weather, biome, d.position.y, sheltered);
        if rain > 0.01 && d.fuel_left < BARREL_CAPACITY {
            let before = d.fuel_left;
            d.fuel_left = (d.fuel_left + rain * BARREL_FILL_RATE * dt).min(BARREL_CAPACITY);
            // Tell clients every 5 litres.
            if (before / 5.0).floor() != (d.fuel_left / 5.0).floor() {
                filled.push(d.id);
            }
        }
    }
    let mut crops_changed = Vec::new();
    for d in state.deployables.values_mut().filter(|d| d.kind == DeployableKind::PlanterBox) {
        let Some(crop) = d.crop.as_mut() else { continue };
        let biome = state.generator.biome_at(d.position.x, d.position.z);
        let sheltered = state.structures.raycast(d.position + Vec3::Y * 1.1, Vec3::Y, 30.0).is_some();
        let rain = corrosion_gameplay::weather::rain_exposure(&weather, biome, d.position.y, sheltered);
        if crop.advance(dt, rain) {
            crops_changed.push(d.id);
        }
    }
    for id in toggled.into_iter().chain(filled).chain(crops_changed) {
        publish_deployable(state, &mut server, id);
    }
    // Empty loot bags disappear.
    let empty: Vec<DeployableId> = state
        .deployables
        .values()
        .filter(|d| d.kind == DeployableKind::LootBag && d.container.as_ref().is_none_or(|c| c.is_empty()))
        .map(|d| d.id)
        .collect();
    for id in empty {
        remove_deployable(state, &mut server, id);
    }
    for (player, body, mut sync) in &mut viewers {
        let Some(open) = sync.open_container else { continue };
        match state.deployables.get(&open) {
            Some(d) if d.position.distance(body.position) <= USE_RANGE + 1.5 => {
                if sync.container_dirty || changed_containers.contains(&open) {
                    sync.container_dirty = false;
                    if let Some(inv) = &d.container {
                        send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::ContainerOpened { id: open, inventory: inv.clone() });
                    }
                }
            }
            _ => {
                sync.open_container = None;
                send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::ContainerClosed);
            }
        }
        if sync.authorised_dirty {
            sync.authorised_dirty = false;
            let ids: Vec<BuildingId> = state.buildings.buildings.iter().filter(|b| b.is_owner(&player.identity)).map(|b: &Building| b.id).collect();
            send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Authorised(ids));
        }
        if sync.bags_dirty {
            sync.bags_dirty = false;
            send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::SleepingBags(sleeping_bags(state, &player.identity)));
        }
    }
}

pub fn sleeping_bags(state: &ServerState, identity: &str) -> Vec<(DeployableId, Vec3)> {
    state
        .deployables
        .values()
        .filter(|d| d.kind == DeployableKind::SleepingBag && d.owner == identity)
        .map(|d| (d.id, d.position))
        .collect()
}

/// Studies the item in a research table: consumes it and the scrap, and
/// teaches the player its recipe. Returns the recipe's item name.
pub fn research(state: &mut ServerState, table: DeployableId, player_pos: Vec3, known: &mut std::collections::HashSet<corrosion_items::RecipeId>) -> Result<String, String> {
    let data = std::sync::Arc::clone(&state.data);
    let scrap = data.items.id("scrap").ok_or("no scrap item")?;
    let d = state.deployables.get_mut(&table).ok_or("That table is gone")?;
    if d.kind != DeployableKind::ResearchTable || d.position.distance(player_pos) > USE_RANGE + 1.5 {
        return Err("Stand at a research table".into());
    }
    let inv = d.container.as_mut().ok_or("broken table")?;
    let study = inv.slots.first().copied().flatten().ok_or("Put the item to study in the first slot")?;
    let recipe = data.recipes.research_for(study.item).ok_or("There is nothing to learn from that item")?;
    if known.contains(&recipe.id) {
        return Err("You already know how to craft that".into());
    }
    let paid = inv.slots.get(1).copied().flatten().filter(|s| s.item == scrap).map_or(0, |s| s.count);
    if paid < recipe.research_cost {
        return Err(format!("Needs {} scrap in the second slot", recipe.research_cost));
    }
    // Studying destroys the item.
    inv.slots[0] = None;
    if let Some(s) = inv.slots[1].as_mut() {
        s.count -= recipe.research_cost;
        if s.count == 0 {
            inv.slots[1] = None;
        }
    }
    known.insert(recipe.id);
    Ok(data.items.get(recipe.output).name.clone())
}

#[cfg(test)]
mod research_tests {
    use super::*;
    use corrosion_items::{GameData, ItemStack};

    #[test]
    fn research_teaches_a_recipe_for_scrap_and_consumes_the_item() {
        let mut state = ServerState::new(crate::ServerConfig::default(), GameData::builtin());
        let items = &state.data.items;
        let (crossbow, scrap) = (items.id("crossbow").unwrap(), items.id("scrap").unwrap());
        let mut table = Deployable::new(DeployableId(7), DeployableKind::ResearchTable, Vec3::ZERO, 0.0, "me");
        let inv = table.container.as_mut().unwrap();
        inv.slots[0] = Some(ItemStack::new(crossbow, 1));
        inv.slots[1] = Some(ItemStack::new(scrap, 50));
        state.deployables.insert(table.id, table);
        let mut known = state.data.recipes.default_known();
        let recipe = state.data.recipes.id("crossbow").unwrap();
        assert!(!known.contains(&recipe), "crossbow starts locked");
        // Not enough scrap (costs 75).
        assert!(research(&mut state, DeployableId(7), Vec3::ZERO, &mut known).unwrap_err().contains("75 scrap"));
        state.deployables.get_mut(&DeployableId(7)).unwrap().container.as_mut().unwrap().slots[1] = Some(ItemStack::new(scrap, 80));
        assert_eq!(research(&mut state, DeployableId(7), Vec3::ZERO, &mut known).unwrap(), "Crossbow");
        assert!(known.contains(&recipe));
        let inv = state.deployables[&DeployableId(7)].container.clone().unwrap();
        assert!(inv.slots[0].is_none(), "the studied item is used up");
        assert_eq!(inv.slots[1].unwrap().count, 5, "75 scrap paid");
        // Nothing left to study; too far away fails too.
        assert!(research(&mut state, DeployableId(7), Vec3::ZERO, &mut known).is_err());
        assert!(research(&mut state, DeployableId(7), Vec3::new(50.0, 0.0, 0.0), &mut known).is_err());
    }
}

#[cfg(test)]
mod farming_tests {
    use super::*;
    use corrosion_gameplay::deployables::{BERRY_GROWTH_SECS, CropKind, HEMP_GROWTH_SECS, MUSHROOM_GROWTH_SECS};
    use corrosion_items::{GameData, ItemStack};

    #[test]
    fn harvest_is_atomic_when_inventory_is_full() {
        let data = GameData::builtin();
        let stone = data.items.expect_id("stone");
        let mut inventory = PlayerInventory::default();
        for slot in inventory.main.slots.iter_mut().chain(inventory.hotbar.slots.iter_mut()) {
            *slot = Some(ItemStack::new(stone, data.items.max_stack(stone)));
        }
        let before = inventory.clone();
        let crop = CropState { kind: CropKind::RedBerry, growth_secs: BERRY_GROWTH_SECS, moisture: 0.0 };
        assert!(harvest_crop(&mut inventory, &data.items, crop).is_err());
        assert_eq!(inventory, before, "failed harvest changed inventory");
    }

    #[test]
    fn ripe_crop_yields_berries_and_replacement_seeds() {
        let data = GameData::builtin();
        let mut inventory = PlayerInventory::default();
        let crop = CropState { kind: CropKind::RedBerry, growth_secs: BERRY_GROWTH_SECS, moisture: 0.0 };
        harvest_crop(&mut inventory, &data.items, crop).unwrap();
        assert_eq!(inventory.count(data.items.expect_id("red_berries")), 6);
        assert_eq!(inventory.count(data.items.expect_id("berry_seed")), 2);
    }

    #[test]
    fn ripe_mushroom_crop_yields_mushrooms_and_spores() {
        let data = GameData::builtin();
        let mut inventory = PlayerInventory::default();
        let crop = CropState { kind: CropKind::Mushroom, growth_secs: MUSHROOM_GROWTH_SECS, moisture: 0.0 };
        harvest_crop(&mut inventory, &data.items, crop).unwrap();
        assert_eq!(inventory.count(data.items.expect_id("mushroom")), 4);
        assert_eq!(inventory.count(data.items.expect_id("mushroom_spore")), 2);
    }

    #[test]
    fn ripe_hemp_crop_yields_cloth_and_replacement_seeds() {
        let data = GameData::builtin();
        let mut inventory = PlayerInventory::default();
        let crop = CropState { kind: CropKind::Hemp, growth_secs: HEMP_GROWTH_SECS, moisture: 0.0 };
        harvest_crop(&mut inventory, &data.items, crop).unwrap();
        assert_eq!(inventory.count(data.items.expect_id("cloth")), 8);
        assert_eq!(inventory.count(data.items.expect_id("hemp_seed")), 2);
    }
}
