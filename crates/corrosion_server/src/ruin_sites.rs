//! Keeps the world's ruins stocked: a loot crate at every crate spot (refilled
//! some time after it is emptied) and a scavenger at every guard post
//! (replaced some time after it is killed).

use std::collections::HashMap;

use bevy::prelude::*;
use bevy_renet::RenetServer;
use corrosion_gameplay::ai::{Brain, Intent, Species};
use corrosion_gameplay::deployables::{Deployable, DeployableId, DeployableKind};
use corrosion_items::ItemStack;
use corrosion_shared::Vec3;
use corrosion_shared::rng::{Pcg32, splitmix64};

use crate::animals::Animal;
use crate::state::ServerState;

/// Seconds before an emptied crate is restocked.
pub const CRATE_RESPAWN: f64 = 600.0;
/// Seconds before a killed guard is replaced.
pub const GUARD_RESPAWN: f64 = 300.0;

/// A trader at a village trading post.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TraderPost {
    pub ruin: u32,
}

/// A scavenger posted at a ruin.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Guard {
    pub ruin: u32,
    pub post: u8,
}

#[derive(Resource, Default)]
pub struct RuinSites {
    crates: HashMap<(u32, u8), DeployableId>,
    crate_due: HashMap<(u32, u8), f64>,
    guard_due: HashMap<(u32, u8), f64>,
    alive_last: HashMap<(u32, u8), bool>,
    next_check: f64,
    adopted: bool,
}

pub fn manage_ruins(
    mut commands: Commands,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    mut sites: ResMut<RuinSites>,
    guards: Query<&Guard, With<Animal>>,
    traders: Query<&TraderPost, With<Animal>>,
) {
    let now = state.clock;
    if now < sites.next_check {
        return;
    }
    sites.next_check = now + 2.0;
    let generator = std::sync::Arc::clone(&state.generator);
    let ruins = generator.ruins();

    // After loading a save, adopt crates that already stand at crate spots.
    if !sites.adopted {
        sites.adopted = true;
        for ruin in &ruins.sites {
            for (i, (spot, _)) in ruin.crates.iter().enumerate() {
                if let Some(d) = state.deployables.values().find(|d| d.kind == DeployableKind::LootCrate && d.position.distance(*spot) < 0.6) {
                    sites.crates.insert((ruin.index, i as u8), d.id);
                }
            }
        }
    }

    // Crates.
    for ruin in &ruins.sites {
        for (i, (spot, yaw)) in ruin.crates.iter().enumerate() {
            let key = (ruin.index, i as u8);
            match sites.crates.get(&key).copied() {
                Some(id) => match state.deployables.get(&id) {
                    Some(d) if d.container.as_ref().is_some_and(|c| c.is_empty()) => {
                        crate::structures::remove_deployable_pub(&mut state, &mut server, id);
                        sites.crates.remove(&key);
                        sites.crate_due.insert(key, now + CRATE_RESPAWN);
                    }
                    Some(_) => {}
                    None => {
                        sites.crates.remove(&key);
                        sites.crate_due.insert(key, now + CRATE_RESPAWN);
                    }
                },
                None => {
                    if sites.crate_due.get(&key).is_some_and(|due| now < *due) {
                        continue;
                    }
                    sites.crate_due.remove(&key);
                    let mut rng = Pcg32::new(splitmix64(state.tick ^ ((ruin.index as u64) << 12) ^ i as u64));
                    let loot = corrosion_gameplay::loot::crate_loot(ruin.kind, &mut rng);
                    state.next_deployable += 1;
                    let mut d = Deployable::new(DeployableId(state.next_deployable), DeployableKind::LootCrate, *spot, *yaw, "");
                    if let Some(inv) = d.container.as_mut() {
                        for (item, n) in loot {
                            if let Some(id) = state.data.items.id(item) {
                                let _ = inv.add(&state.data.items, ItemStack::new(id, n));
                            }
                        }
                    }
                    let id = d.id;
                    state.deployables.insert(id, d);
                    crate::structures::publish_deployable_pub(&mut state, &mut server, id);
                    sites.crates.insert(key, id);
                }
            }
        }
    }

    // Traders never leave their post (they cannot be hurt); spawn any missing one.
    let present: std::collections::HashSet<u32> = traders.iter().map(|t| t.ruin).collect();
    for ruin in &ruins.sites {
        let Some(post) = ruin.trader else { continue };
        if present.contains(&ruin.index) {
            continue;
        }
        let pos = Vec3::new(post.x, generator.ground_height(post.x, post.z).max(post.y), post.z);
        let net_id = state.alloc_net_id();
        commands.spawn((
            Animal {
                net_id,
                species: Species::Trader,
                brain: Brain::new(Species::Trader, pos, net_id.0 as u64),
                health: Species::Trader.def().health,
                position: pos,
                yaw: 0.0,
                intent: Intent { heading: Vec3::ZERO, speed: 0.0, attack: false },
                next_think: now + 1.0,
                attack_ready: 0.0,
                attacking_until: 0.0,
                last_attacked: None,
            },
            TraderPost { ruin: ruin.index },
        ));
    }

    // Guards.
    let alive: std::collections::HashSet<Guard> = guards.iter().copied().collect();
    for ruin in &ruins.sites {
        for (i, post) in ruin.guards.iter().enumerate() {
            let key = (ruin.index, i as u8);
            let guard = Guard { ruin: ruin.index, post: i as u8 };
            let is_alive = alive.contains(&guard);
            let was_alive = sites.alive_last.insert(key, is_alive).unwrap_or(false);
            if is_alive {
                continue;
            }
            if was_alive {
                // Just killed: a replacement comes later.
                sites.guard_due.insert(key, now + GUARD_RESPAWN);
                continue;
            }
            if sites.guard_due.get(&key).is_some_and(|due| now < *due) {
                continue;
            }
            sites.guard_due.remove(&key);
            let pos = Vec3::new(post.x, generator.ground_height(post.x, post.z).max(post.y), post.z);
            let net_id = state.alloc_net_id();
            let def = Species::Scavenger.def();
            commands.spawn((
                Animal {
                    net_id,
                    species: Species::Scavenger,
                    brain: Brain::new(Species::Scavenger, pos, splitmix64(net_id.0 as u64 ^ 0x5CA7)),
                    health: def.health,
                    position: pos,
                    yaw: 0.0,
                    intent: Intent { heading: Vec3::ZERO, speed: 0.0, attack: false },
                    next_think: now + 1.0,
                    attack_ready: 0.0,
                    attacking_until: 0.0,
                    last_attacked: None,
                },
                guard,
            ));
            sites.alive_last.insert(key, true);
        }
    }
}
