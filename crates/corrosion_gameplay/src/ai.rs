//! Wildlife: species definitions and a deterministic, cheap AI state machine.
//!
//! The AI only *decides* in `think`, which the server calls a few times per
//! second for animals near players (rarely for distant ones). Every tick it
//! just moves along the decided heading.

use corrosion_shared::Vec3;
use corrosion_shared::rng::Pcg32;
use corrosion_world::Biome;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Species {
    Deer,
    Rabbit,
    Wolf,
    Bear,
    /// Hostile human guarding a ruin (never spawns naturally).
    Scavenger,
    /// Friendly trader at a village trading post (never spawns naturally).
    Trader,
}

/// How an animal reacts to players.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Temperament {
    /// Always flees.
    Passive,
    /// Attacks when approached or hurt.
    Defensive,
    /// Hunts players on sight.
    Hostile,
    /// Ignores players entirely (traders).
    Neutral,
}

/// Static data about a species.
#[derive(Clone, Copy, Debug)]
pub struct SpeciesDef {
    pub name: &'static str,
    pub temperament: Temperament,
    pub health: f32,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub detect_radius: f32,
    pub attack_damage: f32,
    pub attack_range: f32,
    pub attack_cooldown: f32,
    /// Collision radius and height (vertical cylinder).
    pub radius: f32,
    pub height: f32,
    /// What a corpse yields in total (item id, amount).
    pub harvest: &'static [(&'static str, u32)],
    /// Harvest "health" of the corpse.
    pub corpse_health: f32,
    /// Gives up a chase this far from home (metres).
    pub leash: f32,
    /// Wanders between these distances from home.
    pub roam: (f32, f32),
    /// Leaves a loot bag instead of a harvestable corpse.
    pub drops_loot: bool,
    /// Cannot be harmed.
    pub invulnerable: bool,
}

impl Species {
    pub const ALL: [Species; 6] = [Species::Deer, Species::Rabbit, Species::Wolf, Species::Bear, Species::Scavenger, Species::Trader];

    pub fn def(self) -> SpeciesDef {
        match self {
            Species::Deer => SpeciesDef {
                name: "Deer",
                temperament: Temperament::Passive,
                health: 120.0,
                walk_speed: 1.6,
                run_speed: 8.0,
                detect_radius: 22.0,
                attack_damage: 0.0,
                attack_range: 0.0,
                attack_cooldown: 1.0,
                radius: 0.45,
                height: 1.5,
                harvest: &[("raw_meat", 6), ("leather", 6), ("bone_fragments", 15), ("animal_fat", 4)],
                corpse_health: 80.0,
                leash: 120.0,
                roam: (6.0, 28.0),
                drops_loot: false,
                invulnerable: false,
            },
            Species::Rabbit => SpeciesDef {
                name: "Rabbit",
                temperament: Temperament::Passive,
                health: 25.0,
                walk_speed: 1.2,
                run_speed: 7.5,
                detect_radius: 12.0,
                attack_damage: 0.0,
                attack_range: 0.0,
                attack_cooldown: 1.0,
                radius: 0.2,
                height: 0.4,
                harvest: &[("raw_meat", 1), ("leather", 1), ("bone_fragments", 3)],
                corpse_health: 15.0,
                leash: 120.0,
                roam: (6.0, 28.0),
                drops_loot: false,
                invulnerable: false,
            },
            Species::Wolf => SpeciesDef {
                name: "Wolf",
                temperament: Temperament::Hostile,
                health: 110.0,
                walk_speed: 2.2,
                run_speed: 7.2,
                detect_radius: 28.0,
                attack_damage: 14.0,
                attack_range: 1.9,
                attack_cooldown: 1.3,
                radius: 0.4,
                height: 1.0,
                harvest: &[("raw_meat", 4), ("leather", 5), ("bone_fragments", 12), ("animal_fat", 3)],
                corpse_health: 70.0,
                leash: 120.0,
                roam: (6.0, 28.0),
                drops_loot: false,
                invulnerable: false,
            },
            Species::Bear => SpeciesDef {
                name: "Bear",
                temperament: Temperament::Defensive,
                health: 400.0,
                walk_speed: 1.8,
                run_speed: 6.6,
                detect_radius: 9.0,
                attack_damage: 30.0,
                attack_range: 2.4,
                attack_cooldown: 1.8,
                radius: 0.8,
                height: 1.6,
                harvest: &[("raw_meat", 14), ("leather", 14), ("bone_fragments", 30), ("animal_fat", 12)],
                corpse_health: 200.0,
                leash: 120.0,
                roam: (6.0, 28.0),
                drops_loot: false,
                invulnerable: false,
            },
            Species::Scavenger => SpeciesDef {
                name: "Scavenger",
                temperament: Temperament::Hostile,
                health: 140.0,
                walk_speed: 1.5,
                run_speed: 5.6,
                detect_radius: 22.0,
                attack_damage: 10.0,
                attack_range: 2.1,
                attack_cooldown: 1.6,
                radius: 0.35,
                height: 1.8,
                harvest: &[],
                corpse_health: 1.0,
                leash: 45.0,
                roam: (1.5, 9.0),
                drops_loot: true,
                invulnerable: false,
            },
            Species::Trader => SpeciesDef {
                name: "Trader",
                temperament: Temperament::Neutral,
                health: 1000.0,
                walk_speed: 1.0,
                run_speed: 1.0,
                detect_radius: 0.0,
                attack_damage: 0.0,
                attack_range: 0.0,
                attack_cooldown: 1.0,
                radius: 0.35,
                height: 1.8,
                harvest: &[],
                corpse_health: 1.0,
                leash: 10.0,
                roam: (0.3, 1.5),
                drops_loot: false,
                invulnerable: true,
            },
        }
    }

    /// Relative spawn weight in a biome (0 = never).
    pub fn biome_weight(self, biome: Biome) -> f32 {
        use Biome::*;
        match (self, biome) {
            (_, Ocean) => 0.0,
            (Species::Deer, TemperateForest | Grassland) => 3.0,
            (Species::Deer, DenseWoodland | Swamp) => 1.0,
            (Species::Rabbit, Grassland | Coastal) => 3.0,
            (Species::Rabbit, TemperateForest | Desert) => 1.0,
            (Species::Wolf, DenseWoodland | Snow) => 2.5,
            (Species::Wolf, TemperateForest | RockyMountains) => 1.0,
            (Species::Bear, DenseWoodland | RockyMountains) => 1.5,
            (Species::Bear, Snow | Swamp) => 0.8,
            (Species::Deer, AutumnWoodland) => 3.0,
            (Species::Deer, Tundra) => 0.8,
            (Species::Rabbit, Tundra | AutumnWoodland) => 1.0,
            (Species::Wolf, Tundra) => 2.0,
            (Species::Wolf, AutumnWoodland) => 0.5,
            (Species::Bear, AutumnWoodland) => 1.0,
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum AiState {
    Idle { until: f64 },
    Roam { target: Vec3 },
    Flee { from: Vec3, until: f64 },
    Chase,
    Return,
}

/// What the animal perceives during `think`.
#[derive(Clone, Copy, Debug)]
pub struct Perception {
    /// Nearest visible player: (position, distance, crouching).
    pub nearest_player: Option<(Vec3, f32, bool)>,
    /// Attacked since the last think, from this position.
    pub attacked_from: Option<Vec3>,
}

/// The decision for the next ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Intent {
    /// Desired horizontal direction (unit) and speed; zero speed = stand still.
    pub heading: Vec3,
    pub speed: f32,
    /// Attack the chased player this think.
    pub attack: bool,
}

/// One animal's brain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Brain {
    pub species: Species,
    pub state: AiState,
    pub home: Vec3,
    pub angry: bool,
    seed: u64,
}

impl Brain {
    pub fn new(species: Species, home: Vec3, seed: u64) -> Self {
        Self { species, state: AiState::Idle { until: 0.0 }, home, angry: false, seed }
    }

    fn rng(&mut self) -> Pcg32 {
        self.seed = corrosion_shared::rng::splitmix64(self.seed);
        Pcg32::new(self.seed)
    }

    /// Decides what to do. `pos` is the animal's position, `now` the world clock.
    pub fn think(&mut self, pos: Vec3, perception: &Perception, now: f64) -> Intent {
        let def = self.species.def();
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z).normalize_or_zero();
        let mut rng = self.rng();

        // Reactions to players.
        let threat = perception.nearest_player.filter(|(_, d, crouch)| {
            let radius = if *crouch { def.detect_radius * 0.5 } else { def.detect_radius };
            *d <= radius
        });
        if let Some(from) = perception.attacked_from {
            match def.temperament {
                Temperament::Neutral => {}
                Temperament::Passive => self.state = AiState::Flee { from, until: now + 8.0 },
                _ => {
                    self.angry = true;
                    self.state = AiState::Chase;
                }
            }
        }
        match (def.temperament, threat, self.state) {
            (Temperament::Passive, Some((p, _, _)), _) => {
                self.state = AiState::Flee { from: p, until: now + 6.0 + rng.range(0.0, 3.0) as f64 };
            }
            (Temperament::Hostile, Some(_), _) => self.state = AiState::Chase,
            (Temperament::Defensive, Some(_), _) => {
                self.angry = true;
                self.state = AiState::Chase;
            }
            _ => {}
        }

        match self.state {
            AiState::Flee { from, until } => {
                if now >= until {
                    self.state = AiState::Idle { until: now + 2.0 };
                    return Intent { heading: Vec3::ZERO, speed: 0.0, attack: false };
                }
                let away = flat(pos - from);
                let jitter = Vec3::new(rng.range(-0.3, 0.3), 0.0, rng.range(-0.3, 0.3));
                Intent { heading: flat(away + jitter), speed: def.run_speed, attack: false }
            }
            AiState::Chase => match perception.nearest_player {
                Some((p, d, _)) if d < def.detect_radius * 2.5 && pos.distance(self.home) < def.leash => {
                    let attack = d <= def.attack_range;
                    let speed = if attack { 0.0 } else { def.run_speed };
                    Intent { heading: flat(p - pos), speed, attack }
                }
                _ => {
                    self.angry = false;
                    self.state = AiState::Return;
                    Intent { heading: flat(self.home - pos), speed: def.walk_speed, attack: false }
                }
            },
            AiState::Return => {
                if pos.distance(self.home) < 6.0 {
                    self.state = AiState::Idle { until: now + rng.range(2.0, 6.0) as f64 };
                    Intent { heading: Vec3::ZERO, speed: 0.0, attack: false }
                } else {
                    Intent { heading: flat(self.home - pos), speed: def.walk_speed, attack: false }
                }
            }
            AiState::Idle { until } => {
                if now >= until {
                    let a = rng.range(0.0, std::f32::consts::TAU);
                    let r = rng.range(def.roam.0, def.roam.1);
                    self.state = AiState::Roam { target: self.home + Vec3::new(a.cos() * r, 0.0, a.sin() * r) };
                }
                Intent { heading: Vec3::ZERO, speed: 0.0, attack: false }
            }
            AiState::Roam { target } => {
                if Vec3::new(target.x - pos.x, 0.0, target.z - pos.z).length() < 1.5 {
                    self.state = AiState::Idle { until: now + rng.range(3.0, 9.0) as f64 };
                    Intent { heading: Vec3::ZERO, speed: 0.0, attack: false }
                } else {
                    Intent { heading: flat(target - pos), speed: def.walk_speed, attack: false }
                }
            }
        }
    }

    /// Called when the next step would hit an obstacle or water: pick a new direction.
    pub fn blocked(&mut self, pos: Vec3, now: f64) {
        let mut rng = self.rng();
        let a = rng.range(0.0, std::f32::consts::TAU);
        match self.state {
            AiState::Flee { until, .. } => {
                // Keep fleeing, but from a point that sends us sideways.
                self.state = AiState::Flee { from: pos - Vec3::new(a.cos(), 0.0, a.sin()) * 5.0, until };
            }
            AiState::Chase => {}
            _ => self.state = AiState::Roam { target: pos + Vec3::new(a.cos(), 0.0, a.sin()) * 10.0 },
        }
        let _ = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sees(p: Vec3, d: f32) -> Perception {
        Perception { nearest_player: Some((p, d, false)), attacked_from: None }
    }

    const NOBODY: Perception = Perception { nearest_player: None, attacked_from: None };

    #[test]
    fn deer_flee_from_players() {
        let mut b = Brain::new(Species::Deer, Vec3::ZERO, 1);
        let i = b.think(Vec3::ZERO, &sees(Vec3::new(10.0, 0.0, 0.0), 10.0), 0.0);
        assert!(i.heading.x < -0.5, "deer should run away: {:?}", i.heading);
        assert_eq!(i.speed, Species::Deer.def().run_speed);
        assert!(!i.attack);
    }

    #[test]
    fn crouching_halves_detection() {
        let mut b = Brain::new(Species::Deer, Vec3::ZERO, 2);
        let p = Perception { nearest_player: Some((Vec3::new(15.0, 0.0, 0.0), 15.0, true)), attacked_from: None };
        let i = b.think(Vec3::ZERO, &p, 0.0);
        assert_eq!(i.speed, 0.0, "a crouching player 15 m away is not noticed");
    }

    #[test]
    fn wolves_chase_and_attack_in_range() {
        let mut b = Brain::new(Species::Wolf, Vec3::ZERO, 3);
        let i = b.think(Vec3::ZERO, &sees(Vec3::new(20.0, 0.0, 0.0), 20.0), 0.0);
        assert!(i.heading.x > 0.9 && i.speed > 5.0);
        let i = b.think(Vec3::new(18.5, 0.0, 0.0), &sees(Vec3::new(20.0, 0.0, 0.0), 1.5), 1.0);
        assert!(i.attack);
    }

    #[test]
    fn bears_ignore_distant_players_but_retaliate() {
        let mut b = Brain::new(Species::Bear, Vec3::ZERO, 4);
        let i = b.think(Vec3::ZERO, &sees(Vec3::new(20.0, 0.0, 0.0), 20.0), 0.0);
        assert!(i.speed <= Species::Bear.def().walk_speed, "bear should not charge from 20 m");
        let p = Perception { nearest_player: Some((Vec3::new(20.0, 0.0, 0.0), 20.0, false)), attacked_from: Some(Vec3::new(20.0, 0.0, 0.0)) };
        let i = b.think(Vec3::ZERO, &p, 1.0);
        assert!(i.speed > 5.0 && i.heading.x > 0.9, "bear should charge its attacker");
    }

    #[test]
    fn chasers_give_up_and_go_home() {
        let mut b = Brain::new(Species::Wolf, Vec3::ZERO, 5);
        b.think(Vec3::ZERO, &sees(Vec3::new(10.0, 0.0, 0.0), 10.0), 0.0);
        let i = b.think(Vec3::new(30.0, 0.0, 0.0), &NOBODY, 2.0);
        assert_eq!(b.state, AiState::Return);
        assert!(i.heading.x < -0.9);
    }

    #[test]
    fn idle_animals_eventually_roam() {
        let mut b = Brain::new(Species::Deer, Vec3::ZERO, 6);
        let mut roamed = false;
        for t in 0..40 {
            let i = b.think(Vec3::ZERO, &NOBODY, t as f64);
            roamed |= i.speed > 0.0;
        }
        assert!(roamed);
    }

    #[test]
    fn every_wild_species_lives_somewhere() {
        for s in Species::ALL {
            if s.def().drops_loot || s.def().invulnerable {
                // Scavengers and traders are placed at ruins, never spawned by biome.
                assert!(Biome::ALL.iter().all(|b| s.biome_weight(*b) == 0.0));
                continue;
            }
            assert!(Biome::ALL.iter().any(|b| s.biome_weight(*b) > 0.0), "{s:?} has no habitat");
            assert!(!s.def().harvest.is_empty());
        }
    }

    #[test]
    fn scavengers_guard_their_post() {
        let home = Vec3::new(100.0, 0.0, 100.0);
        let mut b = Brain::new(Species::Scavenger, home, 3);
        // A player close by is attacked.
        let near = Perception { nearest_player: Some((home + Vec3::X * 10.0, 10.0, false)), attacked_from: None };
        assert!(b.think(home, &near, 0.0).speed > 0.0);
        // Lured 50 m from home, it gives up and walks back.
        let far_pos = home + Vec3::X * 50.0;
        let lure = Perception { nearest_player: Some((far_pos + Vec3::X * 5.0, 5.0, false)), attacked_from: None };
        let i = b.think(far_pos, &lure, 1.0);
        assert!(i.heading.x < 0.0, "heads back towards home");
        // Wandering stays close to the post.
        for t in 0..200 {
            if let AiState::Roam { target } = b.state {
                assert!(target.distance(home) <= Species::Scavenger.def().roam.1 + 0.01);
            }
            b.think(home, &NOBODY, 10.0 + t as f64);
        }
    }
}
