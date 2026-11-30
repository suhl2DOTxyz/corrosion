//! Authoritative combat: melee swings, ranged weapons, projectiles, damage to
//! players, animals, corpses and structures, plus resource gathering hits.

use bevy::prelude::*;
use bevy_renet::RenetServer;
use bevy_renet::renet::ClientId;
use corrosion_gameplay::building::PieceId;
use corrosion_gameplay::combat::{DamageKind, HitZone, Projectile, apply_spread, character_damage, structure_multiplier};
use corrosion_gameplay::deployables::DeployableId;
use corrosion_gameplay::gathering::{BARE_HANDS, yield_for_damage};
use corrosion_gameplay::structures::StructureHit;
use corrosion_gameplay::survival::total_protection;
use corrosion_items::ItemStack;
use corrosion_items::def::MeleeDef;
use corrosion_items::inventory::MAX_CONDITION;
use corrosion_network::{Channel, ClientMessage, ServerMessage};
use corrosion_shared::Vec3;
use corrosion_world::collision::{Shape, ray_shape};
use corrosion_world::objects::ObjectId;
use corrosion_world::store::HitTarget;

use crate::animals::{Animal, Corpse};
use crate::net::{broadcast, send};
use crate::players::give;
use crate::state::*;
use crate::structures::{publish_building_pub, remove_deployable_pub};

/// A shot in flight.
pub struct LiveProjectile {
    pub projectile: Projectile,
    pub shooter: Entity,
    pub shooter_name: String,
}

/// Snapshot of a potential player target.
struct TargetPlayer {
    entity: Entity,
    client: ClientId,
    position: Vec3,
    height: f32,
    protection: f32,
    dead: bool,
}

#[derive(Clone, Copy, Debug)]
enum Hit {
    Player(usize),
    Animal(Entity),
    Corpse(Entity),
    Piece(PieceId),
    Deployable(DeployableId),
    Object(ObjectId),
    World,
}

/// What a hit does once resolved.
struct Effect {
    attacker: Option<Entity>,
    attacker_name: String,
    hit: Hit,
    point: Vec3,
    from: Vec3,
    damage: f32,
    kind: DamageKind,
    melee: Option<MeleeDef>,
}

fn resolve_hit(
    state: &ServerState,
    origin: Vec3,
    dir: Vec3,
    max: f32,
    targets: &[TargetPlayer],
    animals: &[(Entity, Vec3, f32, f32)],
    corpses: &[(Entity, Vec3)],
    exclude: Option<Entity>,
) -> Option<(f32, Vec3, Hit)> {
    let mut best: Option<(f32, Vec3, Hit)> = None;
    let mut consider = |d: f32, p: Vec3, h: Hit| {
        if best.is_none_or(|b| d < b.0) {
            best = Some((d, p, h));
        }
    };
    if let Some((rh, t)) = state.with_collision(|c| c.raycast(origin, dir, max)) {
        consider(rh.distance, rh.point, if let HitTarget::Object(id) = t { Hit::Object(id) } else { Hit::World });
    }
    // Structures are also in the world ray cast as anonymous shapes; identify them (slightly preferred).
    if let Some((rh, s)) = state.structures.raycast(origin, dir, max) {
        let h = match s {
            StructureHit::Piece(_, p) => Hit::Piece(p),
            StructureHit::Deployable(d) => Hit::Deployable(d),
        };
        consider(rh.distance - 1e-3, rh.point, h);
    }
    for (i, t) in targets.iter().enumerate() {
        if Some(t.entity) == exclude || t.dead {
            continue;
        }
        let s = Shape::Cylinder { base: t.position, radius: 0.4, height: t.height };
        if let Some(h) = ray_shape(origin, dir, max, &s) {
            consider(h.distance, h.point, Hit::Player(i));
        }
    }
    for (e, pos, r, h) in animals {
        if let Some(hit) = ray_shape(origin, dir, max, &Shape::Cylinder { base: *pos, radius: *r + 0.1, height: *h }) {
            consider(hit.distance, hit.point, Hit::Animal(*e));
        }
    }
    for (e, pos) in corpses {
        if let Some(hit) = ray_shape(origin, dir, max, &Shape::Sphere { center: *pos + Vec3::Y * 0.3, radius: 0.7 }) {
            consider(hit.distance, hit.point, Hit::Corpse(*e));
        }
    }
    best
}

pub fn handle_combat(
    mut commands: Commands,
    time: Res<Time>,
    mut incoming: MessageReader<Incoming>,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    mut sets: ParamSet<(
        Query<(Entity, &ServerPlayer, &Body, &PlayerInv, Has<Dead>)>,
        Query<(Entity, &ServerPlayer, &mut Body, &mut PlayerInv, &mut SyncState, &mut Cooldowns, Has<Dead>)>,
    )>,
    mut vitals: Query<&mut PlayerVitals>,
    mut animals: Query<(Entity, &mut Animal)>,
    mut corpses: Query<(Entity, &mut Corpse)>,
) {
    let now = state.clock;
    // Snapshot of every player as a potential target.
    let targets: Vec<TargetPlayer> = sets
        .p0()
        .iter()
        .map(|(e, p, b, inv, dead)| TargetPlayer {
            entity: e,
            client: p.client_id,
            position: b.position,
            height: if b.crouch > 0.5 { 1.15 } else { 1.8 },
            protection: total_protection(inv.inv.worn(&state.data.items).map(|(_, w)| w.protection)),
            dead,
        })
        .collect();
    let animal_list: Vec<(Entity, Vec3, f32, f32)> = animals.iter().map(|(e, a)| (e, a.position, a.species.def().radius, a.species.def().height)).collect();
    let corpse_list: Vec<(Entity, Vec3)> = corpses.iter().map(|(e, c)| (e, c.position)).collect();
    let mut effects: Vec<Effect> = Vec::new();

    for msg in incoming.read() {
        let is_attack = matches!(msg.msg, ClientMessage::Primary { .. } | ClientMessage::Reload);
        if !is_attack {
            continue;
        }
        let mut q = sets.p1();
        let Ok((entity, player, mut body, mut inv, mut sync, mut cd, dead)) = q.get_mut(msg.entity) else { continue };
        if dead {
            continue;
        }
        let state = &mut *state;
        let slot = inv.active as usize;
        let held = inv.inv.hotbar.get(slot).copied();
        let def = held.map(|s| state.data.items.get(s.item).clone());
        match &msg.msg {
            ClientMessage::Reload => {
                let (Some(stack), Some(ranged)) = (held, def.as_ref().and_then(|d| d.ranged.clone())) else { continue };
                if now + 0.05 < cd.next_primary || stack.ammo >= ranged.magazine {
                    continue;
                }
                let Some(ammo_item) = state.data.items.id(&ranged.ammo) else { continue };
                let wanted = (ranged.magazine - stack.ammo) as u32;
                let taken = inv.inv.remove(ammo_item, wanted);
                if taken == 0 {
                    send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice("No ammunition".into()));
                    continue;
                }
                if let Some(s) = inv.inv.hotbar.slots[slot].as_mut() {
                    s.ammo += taken as u16;
                }
                cd.next_primary = now + ranged.reload_time as f64;
                sync.inventory = true;
            }
            ClientMessage::Primary { origin, dir } => {
                let eye = body.eye(&state.move_params);
                let dir = dir.normalize_or_zero();
                if origin.distance(eye) > 1.5 || dir == Vec3::ZERO {
                    continue;
                }
                // Ranged weapons fire projectiles.
                if let (Some(stack), Some(ranged)) = (held, def.as_ref().and_then(|d| d.ranged.clone())) {
                    if now + 0.05 < cd.next_primary {
                        continue;
                    }
                    if stack.ammo == 0 {
                        send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice("Out of ammo (reload)".into()));
                        cd.next_primary = now + 0.3;
                        continue;
                    }
                    cd.next_primary = now + ranged.fire_time as f64;
                    body.swing_until = now + 0.2;
                    let arrow = ranged.velocity < 120.0;
                    let seed = (now * 1e6) as u64 ^ player.net_id.0 as u64;
                    let spread = ranged.spread * if body.crouch > 0.5 { 0.5 } else { 1.0 } * if body.velocity.length() > 1.0 { 2.0 } else { 1.0 };
                    // Shotguns fire several pellets, each with its own spread.
                    for pellet in 0..ranged.pellets.max(1) {
                        let aim = apply_spread(dir, spread, seed.wrapping_add(pellet as u64 * 0x9E37_79B9));
                        let projectile = Projectile {
                            position: eye + aim * 0.5,
                            velocity: aim * ranged.velocity,
                            damage: ranged.damage,
                            gravity_scale: if arrow { 1.0 } else { 0.15 },
                            age: 0.0,
                        };
                        state.projectiles.push(LiveProjectile { projectile, shooter: entity, shooter_name: player.name.clone() });
                        if pellet > 0 {
                            let fired = ServerMessage::ProjectileFired { origin: projectile.position, velocity: projectile.velocity, gravity_scale: projectile.gravity_scale, arrow };
                            broadcast(&mut server, Channel::Unreliable, &fired);
                        }
                    }
                    let aim = apply_spread(dir, spread, seed);
                    let projectile = Projectile {
                        position: eye + aim * 0.5,
                        velocity: aim * ranged.velocity,
                        damage: 0.0,
                        gravity_scale: if arrow { 1.0 } else { 0.15 },
                        age: 0.0,
                    };
                    if let Some(s) = inv.inv.hotbar.slots[slot].as_mut() {
                        s.ammo -= 1;
                        let wear = (ranged.wear_per_shot * MAX_CONDITION as f32).round() as u16;
                        s.condition = s.condition.saturating_sub(wear);
                        if s.condition == 0 {
                            inv.inv.hotbar.slots[slot] = None;
                        }
                    }
                    sync.inventory = true;
                    let fired = ServerMessage::ProjectileFired { origin: projectile.position, velocity: projectile.velocity, gravity_scale: projectile.gravity_scale, arrow };
                    broadcast(&mut server, Channel::Unreliable, &fired);
                    continue;
                }
                // Melee.
                let melee = def.as_ref().and_then(|d| d.melee.clone()).unwrap_or(BARE_HANDS);
                if now + 0.08 < cd.next_primary {
                    continue;
                }
                cd.next_primary = now + melee.swing_time as f64;
                body.swing_until = now + 0.3;
                let Some((_, point, hit)) = resolve_hit(state, eye, dir, melee.range + 0.3, &targets, &animal_list, &corpse_list, Some(entity)) else {
                    continue;
                };
                // Tool wear on anything solid.
                if !matches!(hit, Hit::World)
                    && let Some(s) = inv.inv.hotbar.slots.get_mut(slot).and_then(|s| s.as_mut())
                    && state.data.items.get(s.item).durable
                {
                    let wear = (melee.wear_per_hit * MAX_CONDITION as f32).round() as u16;
                    s.condition = s.condition.saturating_sub(wear.max(1));
                    if s.condition == 0 {
                        inv.inv.hotbar.slots[slot] = None;
                        send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice("Your tool broke".into()));
                    }
                    sync.inventory = true;
                }
                effects.push(Effect {
                    attacker: Some(entity),
                    attacker_name: player.name.clone(),
                    hit,
                    point,
                    from: body.position,
                    damage: melee.damage,
                    kind: DamageKind::Melee,
                    melee: Some(melee),
                });
            }
            _ => {}
        }
    }

    // Advance projectiles in sub-steps of at most ~1.5 m.
    let dt = time.delta_secs();
    let mut live = std::mem::take(&mut state.projectiles);
    live.retain_mut(|lp| {
        let speed = lp.projectile.velocity.length().max(1.0);
        let steps = ((speed * dt) / 1.5).ceil().max(1.0) as u32;
        for _ in 0..steps {
            let (from, to) = lp.projectile.step(dt / steps as f32);
            let seg = to - from;
            let len = seg.length();
            if len <= 0.0 {
                continue;
            }
            // The shooter cannot hit themself during the first moments of flight.
            let exclude = (lp.projectile.age < 0.25).then_some(lp.shooter);
            if let Some((_, point, hit)) = resolve_hit(&state, from, seg / len, len, &targets, &animal_list, &corpse_list, exclude) {
                effects.push(Effect {
                    attacker: Some(lp.shooter),
                    attacker_name: lp.shooter_name.clone(),
                    hit,
                    point,
                    from,
                    damage: lp.projectile.damage,
                    kind: DamageKind::Projectile,
                    melee: None,
                });
                return false;
            }
        }
        !lp.projectile.expired()
    });
    state.projectiles = live;

    // Apply effects.
    for fx in effects {
        let mut confirm: Option<bool> = None;
        match fx.hit {
            Hit::Player(i) => {
                let t = &targets[i];
                if !state.config.pvp {
                    continue;
                }
                let zone = HitZone::from_height(fx.point.y - t.position.y, t.height);
                let dmg = character_damage(fx.damage, zone, t.protection, fx.kind);
                if let Ok(mut v) = vitals.get_mut(t.entity)
                    && !v.0.is_dead()
                {
                    let killed = v.0.damage(dmg.amount);
                    v.0.bleeding = v.0.bleeding.max(dmg.bleeding);
                    v.1 = Some(format!("Killed by {}", fx.attacker_name));
                    send(&mut server, t.client, Channel::Reliable, &ServerMessage::Damaged { amount: dmg.amount, from: fx.from });
                    confirm = Some(killed);
                }
            }
            Hit::Animal(e) => {
                if let Ok((_, mut a)) = animals.get_mut(e) {
                    if a.species.def().invulnerable {
                        continue;
                    }
                    a.health -= fx.damage;
                    a.last_attacked = Some(fx.from);
                    confirm = Some(a.health <= 0.0);
                }
            }
            Hit::Corpse(e) => {
                let Some(melee) = &fx.melee else { continue };
                if let Ok((_, mut c)) = corpses.get_mut(e) {
                    let power = fx.damage * melee.flesh.max(0.2) * 1.2;
                    let before = c.health;
                    c.health = (c.health - power).max(0.0);
                    let harvest: Vec<(corrosion_items::ItemId, u32)> =
                        c.species.def().harvest.iter().filter_map(|(n, k)| state.data.items.id(n).map(|i| (i, *k))).collect();
                    let items = yield_for_damage(&harvest, 1.0, c.max_health, before, c.health);
                    if let Some(attacker) = fx.attacker {
                        let mut q = sets.p1();
                        if let Ok((_, _, body, mut inv, mut sync, _, _)) = q.get_mut(attacker) {
                            for s in items {
                                give(&mut commands, &mut state, &mut inv, &mut sync, body.position, s);
                            }
                        }
                    }
                }
            }
            Hit::Piece(piece) => {
                let Some((b, idx)) = state.buildings.find_piece_mut(piece) else { continue };
                let tier = b.pieces[idx].tier;
                b.pieces[idx].health -= fx.damage * structure_multiplier(tier, fx.kind);
                let bid = b.id;
                if b.pieces[idx].health <= 0.0 {
                    b.remove_with_collapse(&[piece]);
                }
                publish_building_pub(&mut state, &mut server, bid);
            }
            Hit::Deployable(id) => {
                let Some(d) = state.deployables.get_mut(&id) else { continue };
                if d.kind.indestructible() {
                    continue;
                }
                d.health -= fx.damage * if d.kind.is_door() { structure_multiplier(corrosion_gameplay::building::Tier::Wood, fx.kind) } else { 0.6 };
                if d.health <= 0.0 {
                    remove_deployable_pub(&mut state, &mut server, id);
                }
            }
            Hit::Object(id) => {
                let (Some(melee), Some(attacker)) = (&fx.melee, fx.attacker) else { continue };
                let Some(object) = state.objects.get(id) else { continue };
                let st = &mut *state;
                let Some(result) = st.nodes.gather(&st.node_table, &object, melee, false, now) else { continue };
                let rate = state.config.gather_rate;
                let mut q = sets.p1();
                if let Ok((_, player, body, mut inv, mut sync, _, _)) = q.get_mut(attacker) {
                    for mut s in result.items {
                        s.count = ((s.count as f32) * rate).round().max(1.0) as u16;
                        give(&mut commands, &mut state, &mut inv, &mut sync, body.position, s);
                    }
                    send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::NodeHit { id, point: fx.point, health_fraction: result.health_fraction });
                }
                if result.depleted {
                    broadcast(&mut server, Channel::Reliable, &ServerMessage::ObjectsRemoved(vec![id]));
                }
            }
            Hit::World => {}
        }
        if let (Some(killed), Some(attacker)) = (confirm, fx.attacker)
            && let Some(t) = targets.iter().find(|t| t.entity == attacker)
        {
            send(&mut server, t.client, Channel::Reliable, &ServerMessage::HitConfirm { killed });
        }
    }
    let _ = ItemStack::new;
}
