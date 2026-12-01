//! Damage rules: player hits with armour and hit zones, structure damage by
//! material, and projectile ballistics.

use corrosion_shared::Vec3;
use serde::{Deserialize, Serialize};

use crate::building::Tier;

/// How a hit was delivered (affects structure damage and bleeding).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DamageKind {
    /// Blunt or sharp melee weapon.
    Melee,
    /// Arrows and bullets.
    Projectile,
    /// Animal bites and claws.
    Bite,
    /// Blasts from explosive charges.
    Explosive,
}

/// Body region of a hit, from the hit height relative to the feet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HitZone {
    Head,
    Body,
    Legs,
}

impl HitZone {
    /// `height` = hit point y minus feet y; `stature` = character height.
    pub fn from_height(height: f32, stature: f32) -> Self {
        let t = height / stature.max(0.1);
        if t > 0.83 {
            HitZone::Head
        } else if t > 0.45 {
            HitZone::Body
        } else {
            HitZone::Legs
        }
    }

    pub fn multiplier(self) -> f32 {
        match self {
            HitZone::Head => 1.6,
            HitZone::Body => 1.0,
            HitZone::Legs => 0.75,
        }
    }
}

/// Result of damaging a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterDamage {
    pub amount: f32,
    pub bleeding: f32,
}

/// Damage to a player after zone multiplier and armour (protection is 0..0.7).
pub fn character_damage(base: f32, zone: HitZone, protection: f32, kind: DamageKind) -> CharacterDamage {
    let raw = base * zone.multiplier();
    let amount = raw * (1.0 - protection.clamp(0.0, 0.7));
    let bleed_chance = match kind {
        DamageKind::Melee => 0.25,
        DamageKind::Projectile | DamageKind::Bite => 0.5,
        DamageKind::Explosive => 0.6,
    };
    let bleeding = if amount >= 12.0 { bleed_chance } else { 0.0 };
    CharacterDamage { amount, bleeding }
}

/// Fraction of damage that structures of a tier take from a damage kind.
pub fn structure_multiplier(tier: Tier, kind: DamageKind) -> f32 {
    match (tier, kind) {
        (Tier::Twig, _) => 1.0,
        // Explosives are what stone and metal are for: 1 charge for wood, 3 for stone, 8 for metal.
        (Tier::Wood, DamageKind::Explosive) => 1.0,
        (Tier::Stone, DamageKind::Explosive) => 0.6,
        (Tier::Metal, DamageKind::Explosive) => 0.45,
        (Tier::Wood, DamageKind::Melee) => 0.25,
        (Tier::Wood, _) => 0.1,
        (Tier::Stone, DamageKind::Melee) => 0.02,
        (Tier::Stone, _) => 0.01,
        (Tier::Metal, DamageKind::Melee) => 0.01,
        (Tier::Metal, _) => 0.005,
    }
}

/// Blast damage at `distance` from an explosion: full within 1 m, falling to 0 at `radius`.
pub fn blast_damage(damage: f32, distance: f32, radius: f32) -> f32 {
    let t = ((distance - 1.0) / (radius - 1.0).max(0.1)).clamp(0.0, 1.0);
    damage * (1.0 - t)
}

/// A thrown explosive charge: flies under gravity, sticks to what it hits and
/// explodes when its fuse runs out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Charge {
    pub position: Vec3,
    pub velocity: Vec3,
    pub fuse: f32,
    pub stuck: bool,
}

impl Charge {
    /// Advances the flight by `dt`; `hit(from, dir, len)` returns the distance to the
    /// first surface along the segment. Returns true when it sticks this step.
    pub fn step(&mut self, dt: f32, hit: impl Fn(Vec3, Vec3, f32) -> Option<f32>) -> bool {
        self.fuse -= dt;
        if self.stuck {
            return false;
        }
        self.velocity.y -= PROJECTILE_GRAVITY * dt;
        let seg = self.velocity * dt;
        let len = seg.length();
        if len > 1e-6
            && let Some(d) = hit(self.position, seg / len, len)
        {
            // Stop just in front of the surface (backing off if it already touches it).
            self.position += seg / len * (d - 0.06);
            self.velocity = Vec3::ZERO;
            self.stuck = true;
            return true;
        }
        self.position += seg;
        false
    }
}

/// Gravity applied to projectiles (m/s²).
pub const PROJECTILE_GRAVITY: f32 = 9.81;

/// A projectile in flight.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Projectile {
    pub position: Vec3,
    pub velocity: Vec3,
    pub damage: f32,
    /// Bullets drop less than arrows.
    pub gravity_scale: f32,
    pub age: f32,
}

impl Projectile {
    pub const MAX_AGE: f32 = 4.0;

    /// Advances by `dt`; returns the segment travelled (from, to).
    pub fn step(&mut self, dt: f32) -> (Vec3, Vec3) {
        let from = self.position;
        self.velocity.y -= PROJECTILE_GRAVITY * self.gravity_scale * dt;
        self.position += self.velocity * dt;
        self.age += dt;
        (from, self.position)
    }

    pub fn expired(&self) -> bool {
        self.age >= Self::MAX_AGE || self.position.y < -60.0
    }
}

/// Deterministic pseudo-random spread: rotates `dir` by up to `degrees` using `seed`.
pub fn apply_spread(dir: Vec3, degrees: f32, seed: u64) -> Vec3 {
    if degrees <= 0.0 {
        return dir;
    }
    let mut rng = corrosion_shared::rng::Pcg32::new(seed);
    let up = if dir.y.abs() < 0.95 { Vec3::Y } else { Vec3::X };
    let right = dir.cross(up).normalize();
    let up = right.cross(dir).normalize();
    let max = degrees.to_radians();
    let a = rng.range(0.0, std::f32::consts::TAU);
    let r = max * rng.next_f32().sqrt();
    (dir + (right * a.cos() + up * a.sin()) * r.tan()).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headshots_hurt_more_and_armour_reduces_damage() {
        let body = character_damage(40.0, HitZone::Body, 0.0, DamageKind::Projectile);
        let head = character_damage(40.0, HitZone::Head, 0.0, DamageKind::Projectile);
        let armoured = character_damage(40.0, HitZone::Body, 0.3, DamageKind::Projectile);
        assert!(head.amount > body.amount);
        assert!((armoured.amount - 28.0).abs() < 1e-4);
        assert!(body.bleeding > 0.0);
        assert_eq!(character_damage(5.0, HitZone::Body, 0.0, DamageKind::Melee).bleeding, 0.0);
    }

    #[test]
    fn hit_zones_follow_height() {
        assert_eq!(HitZone::from_height(1.7, 1.8), HitZone::Head);
        assert_eq!(HitZone::from_height(1.1, 1.8), HitZone::Body);
        assert_eq!(HitZone::from_height(0.4, 1.8), HitZone::Legs);
    }

    #[test]
    fn stronger_tiers_resist_melee() {
        assert!(structure_multiplier(Tier::Twig, DamageKind::Melee) > structure_multiplier(Tier::Wood, DamageKind::Melee));
        assert!(structure_multiplier(Tier::Wood, DamageKind::Melee) > structure_multiplier(Tier::Stone, DamageKind::Melee));
        assert!(structure_multiplier(Tier::Stone, DamageKind::Melee) > structure_multiplier(Tier::Metal, DamageKind::Melee));
    }

    #[test]
    fn arrows_drop_with_gravity() {
        let mut p = Projectile { position: Vec3::ZERO, velocity: Vec3::new(50.0, 0.0, 0.0), damage: 40.0, gravity_scale: 1.0, age: 0.0 };
        for _ in 0..60 {
            p.step(1.0 / 60.0);
        }
        assert!((p.position.x - 50.0).abs() < 0.01);
        assert!((p.position.y + 4.9).abs() < 0.15, "dropped {}", p.position.y);
    }

    #[test]
    fn spread_stays_within_cone() {
        let dir = Vec3::new(0.0, 0.0, -1.0);
        for seed in 0..200 {
            let d = apply_spread(dir, 2.0, seed);
            let angle = d.dot(dir).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(angle <= 2.01, "angle {angle}");
            assert!((d.length() - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn charges_needed_per_tier() {
        let charges = |tier: Tier| (tier.max_health() / (300.0 * structure_multiplier(tier, DamageKind::Explosive))).ceil() as u32;
        assert_eq!(charges(Tier::Wood), 1);
        assert_eq!(charges(Tier::Stone), 3);
        assert_eq!(charges(Tier::Metal), 8);
        assert_eq!(blast_damage(300.0, 0.5, 4.0), 300.0);
        assert_eq!(blast_damage(300.0, 4.0, 4.0), 0.0);
        assert!((blast_damage(300.0, 2.5, 4.0) - 150.0).abs() < 1e-3);
    }

    #[test]
    fn charges_fly_and_stick_to_walls() {
        let mut c = Charge { position: Vec3::new(0.0, 1.5, 0.0), velocity: Vec3::new(10.0, 0.0, 0.0), fuse: 5.0, stuck: false };
        // A wall at x = 3.
        let wall = |from: Vec3, dir: Vec3, len: f32| {
            let t = (3.0 - from.x) / dir.x;
            (dir.x > 0.0 && t >= 0.0 && t <= len).then_some(t)
        };
        let mut stuck_at = None;
        for i in 0..100 {
            if c.step(1.0 / 30.0, wall) {
                stuck_at = Some(i);
            }
        }
        assert!(stuck_at.is_some() && c.stuck, "never stuck");
        assert!((c.position.x - 2.94).abs() < 0.01, "stuck at {:?}", c.position);
        assert!(c.fuse < 5.0 - 3.0, "fuse did not burn");
    }
}
