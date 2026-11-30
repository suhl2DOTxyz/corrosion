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
                let dmg = character_damage(def.attack_damage, HitZone::Body, protection, DamageKind::Bite);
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
        // Move along the intent.
        if a.intent.speed > 0.0 {
            let step = a.intent.heading * a.intent.speed * dt;
            let mut next = a.position + step;
            let ground = state.generator.ground_height(next.x, next.z);
            next.y = ground;
            let size = state.generator.size();
            let in_bounds = next.x > 5.0 && next.z > 5.0 && next.x < size - 5.0 && next.z < size - 5.0;
            let wet = ground < WATER_LEVEL + 0.3;
            let steep = (ground - a.position.y) / step.length().max(1e-3) > 1.2;
            let blocked = state.with_collision(|col| {
                scratch.clear();
                let r = def.radius;
                col.collect_shapes(next - Vec3::new(r, 0.0, r), next + Vec3::new(r, def.height, r), &mut scratch);
                scratch.iter().any(|s| cylinder_vs_shape(next + Vec3::Y * 0.3, r, def.height - 0.3, 0.0, false, s).is_some_and(|c| c.push.length() > 0.05))
            });
            if blocked || wet || steep || !in_bounds {
                let pos = a.position;
                a.brain.blocked(pos, now);
                a.next_think = now;
            } else {
                a.position = next;
                a.yaw = (-a.intent.heading.x).atan2(-a.intent.heading.z);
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
