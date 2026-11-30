//! Wildlife on the server: population control, AI ticking at distance-based
//! rates, movement with obstacle/water avoidance, attacks and corpses.

use bevy::prelude::*;
use bevy_renet::RenetServer;
use corrosion_gameplay::ai::{Brain, Intent, Perception, Species};
use corrosion_gameplay::combat::{DamageKind, HitZone, character_damage};
use corrosion_gameplay::survival::total_protection;
use corrosion_network::{Channel, NetId, ServerMessage};
use corrosion_shared::rng::{Pcg32, splitmix64};
use corrosion_shared::{Vec3, WATER_LEVEL};
use corrosion_world::collision::{CollisionWorld, cylinder_vs_shape};

use crate::net::send;
use crate::state::*;

/// A living animal.
#[derive(Component)]
pub struct Animal {
    pub net_id: NetId,
    pub species: Species,
    pub brain: Brain,
    pub health: f32,
    pub position: Vec3,
    pub yaw: f32,
    pub intent: Intent,
    pub next_think: f64,
    pub attack_ready: f64,
    pub attacking_until: f64,
    pub last_attacked: Option<Vec3>,
}

/// A carcass that can be harvested.
#[derive(Component)]
pub struct Corpse {
    pub net_id: NetId,
    pub species: Species,
    pub position: Vec3,
    pub yaw: f32,
    pub health: f32,
    pub max_health: f32,
    pub despawn_at: f64,
}

/// Target population for a 2048 m map; scaled by map area.
fn target_population(species: Species, size: f32) -> usize {
    let base = match species {
        Species::Deer => 40.0,
        Species::Rabbit => 30.0,
        Species::Wolf => 16.0,
        Species::Bear => 6.0,
        // Placed at ruins by `ruin_sites`, never by biome.
        Species::Scavenger | Species::Trader => 0.0,
    };
    (base * (size / 2048.0).powi(2)).round() as usize
}

/// Keeps populations topped up, spawning out of sight of players.
pub fn manage_population(
    mut commands: Commands,
    mut state: ResMut<ServerState>,
    animals: Query<&Animal>,
    players: Query<&Body, With<ServerPlayer>>,
    mut timer: Local<f64>,
) {
    if state.clock < *timer || std::env::var_os("CORROSION_PERF_NO_ANIMALS").is_some() {
        return;
    }
    *timer = state.clock + 5.0;
    let size = state.generator.size();
    let player_pos: Vec<Vec3> = players.iter().map(|b| b.position).collect();
    let mut rng = Pcg32::new(splitmix64(state.tick ^ 0xA11_A1A1));
    for species in Species::ALL {
        let have = animals.iter().filter(|a| a.species == species).count();
        let want = target_population(species, size);
        // Spawn a few per cycle so populations recover gradually.
        for _ in 0..want.saturating_sub(have).min(4) {
            for _attempt in 0..20 {
                let x = rng.range(size * 0.08, size * 0.92);
                let z = rng.range(size * 0.08, size * 0.92);
                let s = state.generator.sample(x, z);
                if s.height < WATER_LEVEL + 1.0 || species.biome_weight(s.biome) <= 0.0 {
                    continue;
                }
                if rng.next_f32() > species.biome_weight(s.biome) / 3.0 {
                    continue;
                }
                let pos = Vec3::new(x, state.generator.ground_height(x, z), z);
                if player_pos.iter().any(|p| p.distance(pos) < 90.0) {
                    continue;
                }
                let net_id = state.alloc_net_id();
                let def = species.def();
                commands.spawn(Animal {
                    net_id,
                    species,
                    brain: Brain::new(species, pos, rng.next_u32() as u64),
                    health: def.health,
                    position: pos,
                    yaw: rng.range(0.0, std::f32::consts::TAU),
                    intent: Intent { heading: Vec3::ZERO, speed: 0.0, attack: false },
                    next_think: 0.0,
                    attack_ready: 0.0,
                    attacking_until: 0.0,
                    last_attacked: None,
                });
                break;
            }
        }
    }
}

/// Thinks (at distance-based rates), moves and attacks.
pub fn tick_animals(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    mut animals: Query<(Entity, &mut Animal)>,
    players: Query<(Entity, &ServerPlayer, &Body, &PlayerInv, Has<Dead>)>,
    mut vitals: Query<&mut PlayerVitals>,
    mut corpses: Query<(Entity, &Corpse)>,
    mut scratch: Local<Vec<corrosion_world::collision::Shape>>,
) {
    let now = state.clock;
    let dt = time.delta_secs();
    let living: Vec<(Entity, Vec3, bool)> = players.iter().filter(|p| !p.4).map(|(e, _, b, _, _)| (e, b.position, b.crouch > 0.5)).collect();
    for (entity, mut a) in &mut animals {
        let def = a.species.def();
        if a.health <= 0.0 && def.drops_loot {
            // Scavengers leave their belongings in a bag.
            let mut rng = Pcg32::new(splitmix64(a.net_id.0 as u64 ^ state.tick));
            let items: Vec<corrosion_items::ItemStack> = corrosion_gameplay::loot::scavenger_loot(&mut rng)
                .into_iter()
                .filter_map(|(id, n)| state.data.items.id(id).map(|item| corrosion_items::ItemStack::new(item, n)))
                .collect();
            let pos = a.position;
            crate::structures::spawn_loot_bag(&mut state, &mut server, pos, items, "");
            commands.entity(entity).despawn();
            continue;
        }
        if a.health <= 0.0 {
            // Becomes a corpse.
            let net_id = state.alloc_net_id();
            commands.spawn(Corpse {
                net_id,
                species: a.species,
                position: a.position,
                yaw: a.yaw,
                health: def.corpse_health,
                max_health: def.corpse_health,
                despawn_at: now + 300.0,
            });
            commands.entity(entity).despawn();
            continue;
        }
        let nearest = living.iter().map(|(e, p, c)| (*e, *p, p.distance(a.position), *c)).min_by(|x, y| x.2.total_cmp(&y.2));
        let nearest_dist = nearest.map_or(f32::MAX, |n| n.2);
        // Far from everyone: sleep.
        if nearest_dist > 350.0 {
            continue;
        }
        if now >= a.next_think {
            a.next_think = now + if nearest_dist < 120.0 { 0.25 } else { 2.0 };
            let perception = Perception {
                nearest_player: nearest.map(|n| (n.1, n.2, n.3)),
                attacked_from: a.last_attacked.take(),
            };
            let pos = a.position;
            a.intent = a.brain.think(pos, &perception, now);
            // Bite / claw.
            if a.intent.attack
                && now >= a.attack_ready
                && let Some((victim, ppos, dist, _)) = nearest
                && dist <= def.attack_range + 0.3
            {
                a.attack_ready = now + def.attack_cooldown as f64;
                a.attacking_until = now + 0.4;
                let protection = players
                    .get(victim)
                    .map(|(_, _, _, inv, _)| total_protection(inv.inv.worn(&state.data.items).map(|(_, w)| w.protection)))
                    .unwrap_or(0.0);
                let kind = if a.species == Species::Scavenger { DamageKind::Melee } else { DamageKind::Bite };
                let dmg = character_damage(def.attack_damage, HitZone::Body, protection, kind);
                if let Ok(mut v) = vitals.get_mut(victim) {
                    v.0.damage(dmg.amount);
                    v.0.bleeding = v.0.bleeding.max(dmg.bleeding);
                    v.1 = Some(format!("Killed by a {}", def.name.to_lowercase()));
                }
                if let Ok((_, p, _, _, _)) = players.get(victim) {
                    send(&mut server, p.client_id, Channel::Reliable, &ServerMessage::Damaged { amount: dmg.amount, from: a.position });
                }
                let _ = ppos;
            }
        }
        // Move along the intent, stepping onto low surfaces and steering
        // around obstacles (walls, trees, buildings) when the way is blocked.
        if a.intent.speed > 0.0 {
            let size = state.generator.size();
            let r = def.radius;
            let (height, from) = (def.height, a.position);
            let mut moved = None;
            for turn in [0.0f32, 0.6, -0.6, 1.2, -1.2, 1.9, -1.9] {
                let (s, c) = turn.sin_cos();
                let h = a.intent.heading;
                let heading = Vec3::new(h.x * c - h.z * s, 0.0, h.x * s + h.z * c);
                let step = heading * a.intent.speed * dt;
                let mut next = from + step;
                let ground = state.generator.ground_height(next.x, next.z);
                next.y = ground;
                let in_bounds = next.x > 5.0 && next.z > 5.0 && next.x < size - 5.0 && next.z < size - 5.0;
                let wet = ground < WATER_LEVEL + 0.3;
                let steep = (ground - from.y) / step.length().max(1e-3) > 1.2;
                if wet || steep || !in_bounds {
                    continue;
                }
                let blocked = state.with_collision(|col| {
                    scratch.clear();
                    col.collect_shapes(next - Vec3::new(r, 1.0, r), next + Vec3::new(r, height + 0.6, r), &mut scratch);
                    // Stand on floors and slabs whose top is within a step.
                    for sh in scratch.iter() {
                        let (lo, hi) = sh.aabb();
                        let over = lo.x <= next.x + r * 0.5 && hi.x >= next.x - r * 0.5 && lo.z <= next.z + r * 0.5 && hi.z >= next.z - r * 0.5;
                        if over && hi.y > next.y && hi.y <= from.y.max(next.y) + 0.45 {
                            next.y = hi.y;
                        }
                    }
                    scratch.iter().any(|sh| cylinder_vs_shape(next + Vec3::Y * 0.3, r, height - 0.3, 0.0, false, sh).is_some_and(|c| c.push.length() > 0.05))
                });
                if !blocked {
                    moved = Some((next, heading));
                    break;
                }
            }
            match moved {
                Some((next, heading)) => {
                    a.position = next;
                    a.yaw = (-heading.x).atan2(-heading.z);
                }
                None => {
                    let pos = a.position;
                    a.brain.blocked(pos, now);
                    a.next_think = now;
                }
            }
        } else if a.intent.attack
            && let Some((_, ppos, _, _)) = nearest
        {
            let to = ppos - a.position;
            a.yaw = (-to.x).atan2(-to.z);
        }
    }
    for (e, c) in &mut corpses {
        if now >= c.despawn_at || c.health <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}
