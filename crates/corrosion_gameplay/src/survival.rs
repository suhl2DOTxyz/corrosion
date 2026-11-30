//! Player vitals: health, hunger, hydration, stamina, body temperature,
//! bleeding and radiation. Pure, deterministic rules run by the server.

use corrosion_items::def::ConsumableDef;
use serde::{Deserialize, Serialize};

pub const MAX_HEALTH: f32 = 100.0;
pub const MAX_FOOD: f32 = 100.0;
pub const MAX_WATER: f32 = 100.0;
pub const MAX_STAMINA: f32 = 100.0;

/// Comfortable "feels like" temperature range in degrees Celsius.
pub const COMFORT_MIN_C: f32 = 8.0;
pub const COMFORT_MAX_C: f32 = 32.0;

/// Tunable survival rates (per second unless noted).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SurvivalRules {
    pub food_decay: f32,
    pub water_decay: f32,
    pub starvation_damage: f32,
    pub dehydration_damage: f32,
    pub passive_regen: f32,
    pub sprint_stamina_cost: f32,
    pub jump_stamina_cost: f32,
    pub stamina_regen: f32,
    pub cold_damage_per_degree: f32,
    pub heat_damage_per_degree: f32,
    pub bleed_damage: f32,
}

impl Default for SurvivalRules {
    fn default() -> Self {
        Self {
            // ~55 minutes from full to empty at rest.
            food_decay: MAX_FOOD / (55.0 * 60.0),
            // ~38 minutes from full to empty at rest.
            water_decay: MAX_WATER / (38.0 * 60.0),
            starvation_damage: 0.3,
            dehydration_damage: 0.4,
            passive_regen: 0.12,
            sprint_stamina_cost: 11.0,
            jump_stamina_cost: 7.0,
            stamina_regen: 16.0,
            cold_damage_per_degree: 0.04,
            heat_damage_per_degree: 0.05,
            bleed_damage: 0.8,
        }
    }
}

/// Environmental conditions affecting a player this tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Exposure {
    /// Air temperature in degrees Celsius at the player's position.
    pub air_temperature_c: f32,
    /// Extra warmth from nearby fires (degrees).
    pub heat_sources_c: f32,
    /// Sum of insulation of worn clothing (degrees of cold protection).
    pub insulation_c: f32,
    pub in_water: bool,
    /// 0..1 rain intensity when exposed to the sky.
    pub rain: f32,
    pub sprinting: bool,
    pub jumped: bool,
    /// Radiation dose rate (units per second).
    pub radiation: f32,
}

/// The vital statistics of a living player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    pub health: f32,
    pub food: f32,
    pub water: f32,
    pub stamina: f32,
    /// Perceived temperature in degrees Celsius (after clothing, wetness, fires).
    pub feels_like_c: f32,
    /// 0..1 how soaked the player is.
    pub wetness: f32,
    /// Bleeding intensity (0 = none). Decays slowly; bandages stop it.
    pub bleeding: f32,
    /// Health still to be restored by heal-over-time effects.
    pub heal_pool: f32,
    pub radiation: f32,
    /// Prevents sprinting until stamina recovers after exhaustion.
    pub exhausted: bool,
}

impl Default for Vitals {
    fn default() -> Self {
        Self::spawn()
    }
}

/// Things that happened during a tick that the game may want to react to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VitalsReport {
    pub damage_taken: f32,
    pub died: bool,
}

impl Vitals {
    /// Fresh-spawn values: hurt and a little hungry, like waking on a beach.
    pub fn spawn() -> Self {
        Self {
            health: 60.0,
            food: 45.0,
            water: 40.0,
            stamina: MAX_STAMINA,
            feels_like_c: 20.0,
            wetness: 0.0,
            bleeding: 0.0,
            heal_pool: 0.0,
            radiation: 0.0,
            exhausted: false,
        }
    }

    pub fn is_dead(&self) -> bool {
        self.health <= 0.0
    }

    pub fn can_sprint(&self) -> bool {
        !self.exhausted && self.stamina > 1.0
    }

    pub fn can_jump(&self, rules: &SurvivalRules) -> bool {
        self.stamina >= rules.jump_stamina_cost * 0.5
    }

    /// Movement speed multiplier from injuries and exhaustion.
    pub fn speed_multiplier(&self) -> f32 {
        let injured = if self.health < 20.0 { 0.85 } else { 1.0 };
        let cold = if self.feels_like_c < -5.0 { 0.9 } else { 1.0 };
        injured * cold
    }

    /// Applies damage (already reduced by armour). Returns true if it was lethal.
    pub fn damage(&mut self, amount: f32) -> bool {
        if amount <= 0.0 || self.is_dead() {
            return false;
        }
        self.health = (self.health - amount).max(0.0);
        self.heal_pool = 0.0;
        self.is_dead()
    }

    /// Eats/drinks/applies an item.
    pub fn consume(&mut self, c: &ConsumableDef) {
        self.health = (self.health + c.health).clamp(0.0, MAX_HEALTH);
        self.heal_pool = (self.heal_pool + c.heal_over_time).min(MAX_HEALTH);
        self.food = (self.food + c.hunger).clamp(0.0, MAX_FOOD);
        self.water = (self.water + c.thirst).clamp(0.0, MAX_WATER);
        self.radiation = (self.radiation + c.radiation).max(0.0);
        if c.bandage {
            self.bleeding = 0.0;
        }
    }

    /// Drinks from a natural water source.
    pub fn drink(&mut self, amount: f32) {
        self.water = (self.water + amount).min(MAX_WATER);
    }

    /// Advances all vitals by `dt` seconds.
    pub fn tick(&mut self, rules: &SurvivalRules, env: &Exposure, dt: f32) -> VitalsReport {
        let mut report = VitalsReport::default();
        if self.is_dead() {
            return report;
        }
        let health_before = self.health;

        // Wetness: water soaks instantly, rain slowly; drying depends on warmth.
        if env.in_water {
            self.wetness = 1.0;
        } else {
            self.wetness = (self.wetness + env.rain * 0.03 * dt).min(1.0);
            // Nothing dries while it is still raining on you.
            let dry_rate = (0.008 + (env.air_temperature_c + env.heat_sources_c).max(0.0) * 0.0008) * (1.0 - env.rain);
            self.wetness = (self.wetness - dry_rate * dt).max(0.0);
        }

        // Perceived temperature: clothing only protects against cold; wetness chills.
        let ambient = env.air_temperature_c + env.heat_sources_c;
        let chill = self.wetness * 9.0;
        let insulation = env.insulation_c.max(0.0) * (1.0 - self.wetness * 0.5);
        let mut feels = ambient - chill;
        if feels < COMFORT_MIN_C {
            feels = (feels + insulation).min(COMFORT_MIN_C.max(feels));
        } else if env.insulation_c < 0.0 {
            feels += env.insulation_c;
        }
        // Smoothly approach the target so stepping into shade is not instant.
        self.feels_like_c += (feels - self.feels_like_c) * (dt * 0.25).min(1.0);

        // Metabolism.
        let cold = (COMFORT_MIN_C - self.feels_like_c).max(0.0);
        let heat = (self.feels_like_c - COMFORT_MAX_C).max(0.0);
        let exertion = if env.sprinting { 1.8 } else { 1.0 };
        self.food = (self.food - rules.food_decay * exertion * (1.0 + cold * 0.03) * dt).max(0.0);
        self.water = (self.water - rules.water_decay * exertion * (1.0 + heat * 0.06) * dt).max(0.0);

        // Stamina.
        if env.sprinting {
            self.stamina = (self.stamina - rules.sprint_stamina_cost * dt).max(0.0);
        } else {
            let regen = if self.food < 5.0 || self.water < 5.0 { 0.5 } else { 1.0 };
            self.stamina = (self.stamina + rules.stamina_regen * regen * dt).min(MAX_STAMINA);
        }
        if env.jumped {
            self.stamina = (self.stamina - rules.jump_stamina_cost).max(0.0);
        }
        if self.stamina <= 0.5 {
            self.exhausted = true;
        } else if self.stamina >= 25.0 {
            self.exhausted = false;
        }

        // Damage over time.
        let mut dmg = 0.0;
        if self.food <= 0.0 {
            dmg += rules.starvation_damage;
        }
        if self.water <= 0.0 {
            dmg += rules.dehydration_damage;
        }
        dmg += cold.clamp(0.0, 40.0) * rules.cold_damage_per_degree * (cold > 3.0) as u8 as f32;
        dmg += heat * rules.heat_damage_per_degree * (heat > 4.0) as u8 as f32;
        if self.bleeding > 0.0 {
            dmg += rules.bleed_damage * self.bleeding;
            self.bleeding = (self.bleeding - 0.02 * dt).max(0.0);
        }
        self.radiation = (self.radiation + env.radiation * dt - 0.05 * dt).max(0.0);
        if self.radiation > 25.0 {
            dmg += (self.radiation - 25.0) * 0.01;
        }

        // Healing: heal-over-time pool, then slow passive regeneration when well fed.
        let mut heal = 0.0;
        if self.heal_pool > 0.0 {
            let h = (4.0 * dt).min(self.heal_pool);
            self.heal_pool -= h;
            heal += h;
        }
        if self.food > 60.0 && self.water > 50.0 && cold <= 0.0 && self.bleeding <= 0.0 {
            heal += rules.passive_regen * dt;
        }
        self.health = (self.health - dmg * dt + heal).clamp(0.0, MAX_HEALTH);
        report.damage_taken = (health_before - self.health).max(0.0);
        report.died = self.is_dead();
        report
    }
}

/// Total armour protection fraction from worn items (capped at 70%).
pub fn total_protection(values: impl Iterator<Item = f32>) -> f32 {
    // fold from +0.0: an empty `sum` of floats is -0.0, which prints as "-0".
    values.fold(0.0, |a, b| a + b).clamp(0.0, 0.7)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mild() -> Exposure {
        Exposure { air_temperature_c: 18.0, ..Default::default() }
    }

    fn run(v: &mut Vitals, env: &Exposure, secs: f32) -> f32 {
        let rules = SurvivalRules::default();
        let mut dmg = 0.0;
        let steps = (secs / 0.5) as u32;
        for _ in 0..steps {
            dmg += v.tick(&rules, env, 0.5).damage_taken;
        }
        dmg
    }

    #[test]
    fn hunger_and_thirst_decay_over_time() {
        let mut v = Vitals { food: 100.0, water: 100.0, ..Vitals::spawn() };
        run(&mut v, &mild(), 600.0);
        assert!(v.food < 85.0 && v.food > 75.0, "food {}", v.food);
        assert!(v.water < 78.0 && v.water > 70.0, "water {}", v.water);
    }

    #[test]
    fn starving_player_eventually_dies() {
        let mut v = Vitals { food: 0.0, water: 0.0, health: 50.0, ..Vitals::spawn() };
        run(&mut v, &mild(), 120.0);
        assert!(v.is_dead(), "health {}", v.health);
    }

    #[test]
    fn well_fed_player_regenerates() {
        let mut v = Vitals { food: 90.0, water: 90.0, health: 50.0, ..Vitals::spawn() };
        run(&mut v, &mild(), 100.0);
        assert!(v.health > 60.0, "health {}", v.health);
    }

    #[test]
    fn cold_hurts_and_clothing_protects() {
        let freezing = Exposure { air_temperature_c: -15.0, ..Default::default() };
        let mut naked = Vitals { food: 100.0, water: 100.0, health: 100.0, ..Vitals::spawn() };
        let mut dressed = naked.clone();
        let naked_dmg = run(&mut naked, &freezing, 120.0);
        let dressed_dmg = run(&mut dressed, &Exposure { insulation_c: 20.0, ..freezing }, 120.0);
        assert!(naked_dmg > 5.0, "naked took {naked_dmg}");
        assert!(dressed_dmg < naked_dmg * 0.5, "dressed took {dressed_dmg} vs {naked_dmg}");
        assert!(naked.food < dressed.food, "cold should burn calories faster");
    }

    #[test]
    fn swimming_makes_you_wet_and_cold() {
        let mut v = Vitals::spawn();
        run(&mut v, &Exposure { in_water: true, air_temperature_c: 14.0, ..Default::default() }, 60.0);
        // Steady rain soaks you even on a warm day.
        let mut dry = Vitals::spawn();
        run(&mut dry, &Exposure { rain: 1.0, air_temperature_c: 22.0, ..Default::default() }, 20.0);
        assert!(dry.wetness > 0.4, "rain did not soak: {}", dry.wetness);
        assert_eq!(v.wetness, 1.0);
        assert!(v.feels_like_c < 8.0, "feels {}", v.feels_like_c);
    }

    #[test]
    fn sprinting_drains_stamina_until_exhausted() {
        let mut v = Vitals::spawn();
        let sprint = Exposure { sprinting: true, ..mild() };
        run(&mut v, &sprint, 12.0);
        assert!(v.exhausted && !v.can_sprint());
        run(&mut v, &mild(), 3.0);
        assert!(v.can_sprint());
    }

    #[test]
    fn consumables_apply_effects_and_bandage_stops_bleeding() {
        let mut v = Vitals { bleeding: 1.0, health: 40.0, ..Vitals::spawn() };
        v.consume(&ConsumableDef { health: 5.0, heal_over_time: 10.0, bandage: true, ..Default::default() });
        assert_eq!(v.bleeding, 0.0);
        assert_eq!(v.health, 45.0);
        run(&mut v, &mild(), 5.0);
        assert!(v.health >= 54.9, "heal over time applied: {}", v.health);
        let food_before = v.food;
        v.consume(&ConsumableDef { hunger: 30.0, ..Default::default() });
        assert!((v.food - (food_before + 30.0).min(100.0)).abs() < 1e-4);
    }

    #[test]
    fn bleeding_causes_damage() {
        let mut v = Vitals { bleeding: 1.0, food: 100.0, water: 100.0, health: 100.0, ..Vitals::spawn() };
        let dmg = run(&mut v, &mild(), 10.0);
        assert!(dmg > 5.0, "bleeding damage {dmg}");
    }
}
