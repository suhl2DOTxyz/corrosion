//! Abandoned ruins: deterministic sites of broken concrete, brick and rusted
//! metal, with loot crate spots and guard posts for scavengers.
//!
//! Like everything in the world, ruins are a pure function of the seed and
//! size, so clients and servers agree without sending them over the network.
//! Rotations are quarter turns only, which keeps every coordinate exact.

use corrosion_shared::rng::{Pcg32, splitmix64};
use corrosion_shared::{Vec3, WATER_LEVEL};
use serde::{Deserialize, Serialize};

use crate::Biome;
use crate::collision::Shape;
use crate::generator::WorldGen;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuinKind {
    /// A single broken concrete house.
    Outpost,
    /// A large rusted-metal shed with concrete pillars.
    Warehouse,
    /// A few brick houses around a yard.
    Village,
}

impl RuinKind {
    pub fn display_name(self) -> &'static str {
        match self {
            RuinKind::Outpost => "Abandoned Outpost",
            RuinKind::Warehouse => "Rusted Warehouse",
            RuinKind::Village => "Ruined Village",
        }
    }

    /// Footprint radius in metres (nothing natural grows inside).
    pub fn radius(self) -> f32 {
        match self {
            RuinKind::Outpost => 9.0,
            RuinKind::Warehouse => 14.0,
            RuinKind::Village => 20.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuinMaterial {
    Concrete,
    Brick,
    RustedMetal,
}

/// One solid box of a ruin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuinPiece {
    pub center: Vec3,
    pub half: Vec3,
    /// Quarter turns only.
    pub yaw: f32,
    pub material: RuinMaterial,
}

impl RuinPiece {
    pub fn shape(&self) -> Shape {
        Shape::Box { center: self.center, half: self.half, yaw: self.yaw }
    }
}

#[derive(Clone, Debug)]
pub struct Ruin {
    pub index: u32,
    pub kind: RuinKind,
    /// Centre at ground level.
    pub center: Vec3,
    /// Quarter turns: 0..4.
    pub turns: u8,
    pub pieces: Vec<RuinPiece>,
    /// Loot crate spots: position (on the floor) and yaw.
    pub crates: Vec<(Vec3, f32)>,
    /// Where scavengers stand guard.
    pub guards: Vec<Vec3>,
    /// Villages are trading posts: a trader stands here and nobody guards it.
    pub trader: Option<Vec3>,
}

impl Ruin {
    pub fn radius(&self) -> f32 {
        self.kind.radius()
    }
}

/// Every ruin of a world, and the dirt roads between them.
#[derive(Clone, Debug, Default)]
pub struct Ruins {
    pub sites: Vec<Ruin>,
    pub roads: crate::roads::Roads,
}

/// Rotates a local XZ offset by quarter turns (exact).
fn turn(x: f32, z: f32, turns: u8) -> (f32, f32) {
    match turns % 4 {
        0 => (x, z),
        1 => (z, -x),
        2 => (-x, -z),
        _ => (-z, x),
    }
}

struct Builder<'a> {
    center: Vec3,
    turns: u8,
    rng: &'a mut Pcg32,
    pieces: Vec<RuinPiece>,
    crates: Vec<(Vec3, f32)>,
    guards: Vec<Vec3>,
    trader: Option<Vec3>,
}

/// Walls reach this far into the ground so they never float on slopes.
const SINK: f32 = 1.0;

impl Builder<'_> {
    fn world(&self, x: f32, y: f32, z: f32) -> Vec3 {
        let (rx, rz) = turn(x, z, self.turns);
        Vec3::new(self.center.x + rx, self.center.y + y, self.center.z + rz)
    }

    /// Axis-aligned (in local space) box from `min` to `max`.
    fn block(&mut self, min: Vec3, max: Vec3, material: RuinMaterial) {
        let c = (min + max) * 0.5;
        let h = (max - min) * 0.5;
        // A quarter turn swaps the box's X and Z extents.
        let half = if self.turns % 2 == 1 { Vec3::new(h.z, h.y, h.x) } else { h };
        self.pieces.push(RuinPiece { center: self.world(c.x, c.y, c.z), half, yaw: 0.0, material });
    }

    /// A damaged wall along local X (`along_x`) or Z, split into ~2 m segments
    /// of varying height; `gap` leaves a doorway (start, end) along the wall.
    fn wall(&mut self, a: (f32, f32), length: f32, along_x: bool, height: f32, thick: f32, material: RuinMaterial, gap: Option<(f32, f32)>) {
        let segments = (length / 2.0).ceil().max(1.0) as i32;
        for s in 0..segments {
            let t0 = length * s as f32 / segments as f32;
            let t1 = length * (s + 1) as f32 / segments as f32;
            if let Some((g0, g1)) = gap
                && t1 > g0
                && t0 < g1
            {
                continue;
            }
            // Ruined: some segments are low stumps, a few are missing.
            let roll = self.rng.next_f32();
            if roll < 0.12 {
                continue;
            }
            let h = if roll < 0.35 { height * self.rng.range(0.25, 0.55) } else { height * self.rng.range(0.85, 1.0) };
            let (min, max) = if along_x {
                (Vec3::new(a.0 + t0, -SINK, a.1 - thick * 0.5), Vec3::new(a.0 + t1, h, a.1 + thick * 0.5))
            } else {
                (Vec3::new(a.0 - thick * 0.5, -SINK, a.1 + t0), Vec3::new(a.0 + thick * 0.5, h, a.1 + t1))
            };
            self.block(min, max, material);
        }
    }

    /// A rectangular room with walls on all four sides and a door in the front (-Z) wall.
    fn room(&mut self, x0: f32, z0: f32, w: f32, d: f32, height: f32, material: RuinMaterial, floor: bool) {
        let t = if material == RuinMaterial::RustedMetal { 0.15 } else { 0.35 };
        let door = (w * 0.5 - 0.7, w * 0.5 + 0.7);
        self.wall((x0, z0), w, true, height, t, material, Some(door));
        self.wall((x0, z0 + d), w, true, height, t, material, None);
        self.wall((x0, z0), d, false, height, t, material, None);
        self.wall((x0 + w, z0), d, false, height, t, material, None);
        if floor {
            self.block(Vec3::new(x0, -SINK, z0), Vec3::new(x0 + w, 0.12, z0 + d), RuinMaterial::Concrete);
        }
    }

    fn crate_at(&mut self, x: f32, z: f32, floor: f32) {
        let yaw = (self.turns as f32) * std::f32::consts::FRAC_PI_2;
        let p = self.world(x, floor, z);
        self.crates.push((p, yaw));
    }

    fn guard_at(&mut self, x: f32, z: f32) {
        let p = self.world(x, 0.0, z);
        self.guards.push(p);
    }
}

impl Ruins {
    /// Finds sites and lays out every ruin (a few milliseconds).
    pub fn generate(wg: &WorldGen) -> Ruins {
        let size = wg.size();
        let wanted = ((size / 2048.0).powi(2) * 10.0).round().max(1.0) as usize;
        let mut rng = Pcg32::new(splitmix64(wg.seed() ^ 0x0052_0115));
        let mut sites: Vec<Ruin> = Vec::new();
        for _ in 0..6000 {
            if sites.len() >= wanted {
                break;
            }
            // Every fourth site is a village (trading post), so every map has traders.
            let roll = rng.next_f32();
            let kind = if sites.len() % 4 == 1 {
                RuinKind::Village
            } else if roll < 0.6 {
                RuinKind::Outpost
            } else {
                RuinKind::Warehouse
            };
            let radius = kind.radius();
            let x = rng.range(size * 0.1, size * 0.9);
            let z = rng.range(size * 0.1, size * 0.9);
            if sites.iter().any(|s| (s.center.x - x).powi(2) + (s.center.z - z).powi(2) < 260.0f32.powi(2)) {
                continue;
            }
            let s = wg.sample(x, z);
            if matches!(s.biome, Biome::Ocean | Biome::Coastal | Biome::Snow) || s.height < WATER_LEVEL + 3.0 {
                continue;
            }
            // Flat ground only.
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for k in 0..12 {
                let a = k as f32 / 12.0 * std::f32::consts::TAU;
                for r in [radius * 0.5, radius] {
                    let h = wg.ground_height(x + a.cos() * r, z + a.sin() * r);
                    lo = lo.min(h);
                    hi = hi.max(h);
                }
            }
            if hi - lo > 2.2 || lo < WATER_LEVEL + 1.5 {
                continue;
            }
            let center = Vec3::new(x, wg.ground_height(x, z), z);
            let turns = rng.below(4) as u8;
            let mut site_rng = Pcg32::new(splitmix64(wg.seed() ^ ((sites.len() as u64 + 1) << 20)));
            let mut b = Builder { center, turns, rng: &mut site_rng, pieces: Vec::new(), crates: Vec::new(), guards: Vec::new(), trader: None };
            match kind {
                RuinKind::Outpost => {
                    b.room(-3.5, -3.5, 7.0, 7.0, 3.0, RuinMaterial::Concrete, true);
                    // Half a roof still standing.
                    b.block(Vec3::new(-3.5, 2.85, 0.5), Vec3::new(3.5, 3.15, 3.5), RuinMaterial::Concrete);
                    b.crate_at(-2.4, 2.4, 0.12);
                    b.crate_at(2.4, 2.4, 0.12);
                    b.guard_at(-1.5, -6.0);
                    b.guard_at(2.0, -6.5);
                }
                RuinKind::Warehouse => {
                    b.room(-8.0, -5.0, 16.0, 10.0, 5.0, RuinMaterial::RustedMetal, true);
                    for (px, pz) in [(-4.0, -1.5), (0.0, -1.5), (4.0, -1.5), (-4.0, 1.5), (0.0, 1.5), (4.0, 1.5)] {
                        b.block(Vec3::new(px - 0.25, -SINK, pz - 0.25), Vec3::new(px + 0.25, 5.0, pz + 0.25), RuinMaterial::Concrete);
                    }
                    // Fallen roof sheets leaning inside.
                    b.block(Vec3::new(-7.0, 0.12, 3.0), Vec3::new(-2.0, 0.4, 4.6), RuinMaterial::RustedMetal);
                    for (cx, cz) in [(-6.5, 3.5), (6.5, 3.5), (6.5, -3.5), (-2.0, 0.0)] {
                        b.crate_at(cx, cz, 0.12);
                    }
                    for (gx, gz) in [(0.0, -8.0), (-10.0, 0.0), (10.0, 2.0)] {
                        b.guard_at(gx, gz);
                    }
                }
                RuinKind::Village => {
                    for (k, (hx, hz)) in [(-11.0, -11.0), (6.0, -12.0), (-3.0, 8.0)].into_iter().enumerate() {
                        b.room(hx, hz, 5.0, 5.0, 2.8, RuinMaterial::Brick, true);
                        b.crate_at(hx + 1.2 + k as f32 * 0.8, hz + 3.8, 0.12);
                    }
                    // Low yard walls.
                    b.wall((-16.0, 14.0), 30.0, true, 1.1, 0.4, RuinMaterial::Brick, Some((13.0, 17.0)));
                    b.wall((15.0, -15.0), 26.0, false, 1.1, 0.4, RuinMaterial::Brick, None);
                    b.crate_at(1.0, 0.0, 0.0);
                    // A trading post: one trader, no guards.
                    b.trader = Some(b.world(-2.0, 0.0, 3.0));
                }
            }
            let Builder { pieces, crates, guards, trader, .. } = b;
            sites.push(Ruin { index: sites.len() as u32, kind, center, turns, pieces, crates, guards, trader });
        }
        let centers: Vec<Vec3> = sites.iter().map(|s| s.center).collect();
        let roads = crate::roads::Roads::generate(wg, &centers);
        Ruins { sites, roads }
    }

    /// True where a road or ruin keeps trees, rocks and grass away.
    pub fn clear_ground(&self, x: f32, z: f32) -> bool {
        self.site_at(x, z).is_some() || self.roads.distance(x, z) < crate::roads::ROAD_HALF_WIDTH * 1.4
    }

    /// Appends the boxes overlapping `[min, max]`.
    pub fn shapes_in(&self, min: Vec3, max: Vec3, out: &mut Vec<Shape>) {
        for site in &self.sites {
            let r = site.radius() + 2.0;
            if site.center.x + r < min.x || site.center.x - r > max.x || site.center.z + r < min.z || site.center.z - r > max.z {
                continue;
            }
            for p in &site.pieces {
                let reach = p.half.x.max(p.half.z);
                if p.center.x + reach >= min.x
                    && p.center.x - reach <= max.x
                    && p.center.z + reach >= min.z
                    && p.center.z - reach <= max.z
                    && p.center.y + p.half.y >= min.y
                    && p.center.y - p.half.y <= max.y
                {
                    out.push(p.shape());
                }
            }
        }
    }

    /// The ruin whose footprint contains (x, z), if any.
    pub fn site_at(&self, x: f32, z: f32) -> Option<&Ruin> {
        self.sites.iter().find(|s| (s.center.x - x).powi(2) + (s.center.z - z).powi(2) < s.radius().powi(2))
    }

    /// 0..1: how trampled the ground is near a ruin (dirt instead of grass).
    pub fn dirt(&self, x: f32, z: f32) -> f32 {
        self.sites
            .iter()
            .map(|s| {
                let d = ((s.center.x - x).powi(2) + (s.center.z - z).powi(2)).sqrt();
                corrosion_shared::math::smoothstep(s.radius() * 1.3, s.radius() * 0.6, d)
            })
            .fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::WorldSettings;

    #[test]
    fn ruins_are_deterministic_spread_out_and_on_dry_flat_land() {
        let wg = WorldGen::new(WorldSettings::default());
        let a = Ruins::generate(&wg);
        let b = Ruins::generate(&wg);
        assert!(a.sites.len() >= 6, "only {} ruins", a.sites.len());
        assert!(a.sites.iter().any(|s| s.kind == RuinKind::Village), "every map has a trading post");
        assert_eq!(a.sites.len(), b.sites.len());
        for (x, y) in a.sites.iter().zip(&b.sites) {
            assert_eq!(x.center, y.center);
            assert_eq!(x.pieces, y.pieces);
        }
        for (i, s) in a.sites.iter().enumerate() {
            assert!(s.center.y > WATER_LEVEL + 1.0);
            assert!(!s.pieces.is_empty() && !s.crates.is_empty());
            // Villages are trading posts; everything else is guarded.
            if s.kind == RuinKind::Village {
                assert!(s.trader.is_some() && s.guards.is_empty());
            } else {
                assert!(s.trader.is_none() && !s.guards.is_empty());
            }
            for t in &a.sites[i + 1..] {
                assert!(s.center.distance(t.center) > 250.0);
            }
            // Crates sit inside the footprint.
            for (c, _) in &s.crates {
                assert!(Vec3::new(c.x - s.center.x, 0.0, c.z - s.center.z).length() < s.radius());
            }
        }
    }

    #[test]
    fn walls_are_found_by_shape_queries_and_footprints_block_growth() {
        let wg = WorldGen::new(WorldSettings::default());
        let ruins = Ruins::generate(&wg);
        let s = &ruins.sites[0];
        let mut out = Vec::new();
        ruins.shapes_in(s.center - Vec3::splat(30.0), s.center + Vec3::splat(30.0), &mut out);
        assert_eq!(out.len(), s.pieces.len());
        out.clear();
        ruins.shapes_in(s.center + Vec3::new(500.0, 0.0, 500.0), s.center + Vec3::new(510.0, 5.0, 510.0), &mut out);
        assert!(out.iter().all(|sh| matches!(sh, Shape::Box { .. })));
        assert!(ruins.site_at(s.center.x, s.center.z).is_some());
        assert!(ruins.dirt(s.center.x, s.center.z) > 0.99);
    }

    #[test]
    fn quarter_turns_are_exact() {
        assert_eq!(turn(1.5, -2.0, 0), (1.5, -2.0));
        assert_eq!(turn(1.5, -2.0, 1), (-2.0, -1.5));
        assert_eq!(turn(1.5, -2.0, 2), (-1.5, 2.0));
        assert_eq!(turn(1.5, -2.0, 3), (2.0, 1.5));
    }
}
