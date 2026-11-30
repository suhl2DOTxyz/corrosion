//! Deterministic world generator: terrain height, climate and biomes.
//!
//! Every value is a pure function of `(seed, size, x, z)` so the server and all
//! clients agree on the terrain without ever sending it over the network.

use corrosion_shared::math::{lerp, smoothstep};
use corrosion_shared::rng::{Pcg32, splitmix64};
use corrosion_shared::{Vec3, WATER_LEVEL};
use serde::{Deserialize, Serialize};

use crate::biome::Biome;
use crate::noise::Simplex2;

/// Parameters that fully determine a world.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldSettings {
    pub seed: u64,
    /// Edge length of the square map in metres.
    pub size: f32,
}

impl Default for WorldSettings {
    fn default() -> Self {
        Self {
            seed: 1337,
            size: 2048.0,
        }
    }
}

/// Everything the generator knows about a single world column.
#[derive(Clone, Copy, Debug)]
pub struct ColumnSample {
    pub height: f32,
    pub biome: Biome,
    /// Normalised temperature, ~0 (arctic) .. ~1 (desert).
    pub temperature: f32,
    /// Normalised moisture `[0, 1]`.
    pub moisture: f32,
    /// Strength of mountain influence `[0, 1]`.
    pub mountain: f32,
    /// Strength of swamp influence `[0, 1]`.
    pub swamp: f32,
    /// 1 on the island interior, 0 in the open ocean.
    pub island: f32,
}

/// The procedural world generator.
#[derive(Clone)]
pub struct WorldGen {
    pub settings: WorldSettings,
    warp_x: Simplex2,
    warp_z: Simplex2,
    continent: Simplex2,
    hills: Simplex2,
    mountain_mask: Simplex2,
    ridges: Simplex2,
    detail: Simplex2,
    temperature: Simplex2,
    moisture: Simplex2,
    /// Ruins, laid out on first use (they depend on the terrain).
    ruins: std::sync::OnceLock<std::sync::Arc<crate::ruins::Ruins>>,
}

impl WorldGen {
    /// Abandoned ruins of this world (generated once, then cached).
    pub fn ruins(&self) -> &crate::ruins::Ruins {
        self.ruins.get_or_init(|| std::sync::Arc::new(crate::ruins::Ruins::generate(self)))
    }

    pub fn new(settings: WorldSettings) -> Self {
        let s = settings.seed;
        let n = |salt: u64| Simplex2::new(splitmix64(s ^ splitmix64(salt)));
        Self {
            settings,
            warp_x: n(1),
            warp_z: n(2),
            continent: n(3),
            hills: n(4),
            mountain_mask: n(5),
            ridges: n(6),
            detail: n(7),
            temperature: n(8),
            moisture: n(9),
            ruins: std::sync::OnceLock::new(),
        }
    }

    pub fn seed(&self) -> u64 {
        self.settings.seed
    }

    pub fn size(&self) -> f32 {
        self.settings.size
    }

    /// Full column evaluation. This is the single source of truth for terrain.
    pub fn sample(&self, x: f32, z: f32) -> ColumnSample {
        let size = self.settings.size;
        let half = size * 0.5;

        // Domain-warped "squircle" distance from the map centre gives an
        // irregular island that still fills the square map well.
        let wx = self.warp_x.fbm(x / 700.0, z / 700.0, 3) * size * 0.09;
        let wz = self.warp_z.fbm(x / 700.0, z / 700.0, 3) * size * 0.09;
        let dx = (x - half + wx) / half;
        let dz = (z - half + wz) / half;
        let d = (dx * dx * dx * dx + dz * dz * dz * dz).sqrt().sqrt();
        let island = smoothstep(0.92, 0.70, d);
        let inland = smoothstep(0.86, 0.50, d);

        let moisture = (self.moisture.fbm(x / 820.0, z / 820.0, 3) * 0.65 + 0.5).clamp(0.0, 1.0);
        let continent = self.continent.fbm(x / 1000.0, z / 1000.0, 3);
        let hills = self.hills.fbm(x / 260.0, z / 260.0, 4);
        let mountain = smoothstep(
            0.05,
            0.50,
            self.mountain_mask.fbm(x / 1300.0 + 11.0, z / 1300.0 - 7.0, 2),
        ) * inland;
        let ridge = self.ridges.ridged(x / 520.0, z / 520.0, 4);
        let detail = self.detail.fbm(x / 32.0, z / 32.0, 2);

        let land = 10.0 + continent * 11.0 + hills * 13.0 * (0.55 + 0.45 * continent.abs());
        let mountains = mountain * (ridge * ridge * 150.0 + ridge * 18.0);
        let mut h = land + mountains + detail * (1.0 + mountain * 2.5);

        // Swamps: flat terrain hugging the water line.
        let swamp = smoothstep(0.64, 0.78, moisture)
            * (1.0 - mountain * 2.0).max(0.0)
            * smoothstep(0.35, 0.9, island);
        let swamp_h = 0.9 + detail * 0.7 + hills * 1.6;
        h = lerp(h, swamp_h, swamp * smoothstep(32.0, 6.0, h));

        // Fade into the sea floor away from the island.
        let sea_floor = -30.0 + continent * 8.0 + detail;
        h = lerp(sea_floor, h, island);

        // Climate: north (low z) is cold, south is hot; altitude cools.
        let lat = z / size;
        let temperature = (lat - 0.14) / 0.72 + self.temperature.fbm(x / 700.0, z / 700.0, 3) * 0.32
            - (h - 20.0).max(0.0) / 260.0;

        let biome = classify(h, temperature, moisture, mountain, swamp);
        ColumnSample {
            height: h,
            biome,
            temperature,
            moisture,
            mountain,
            swamp,
            island,
        }
    }

    /// Analytic terrain height at an arbitrary point (not grid-interpolated).
    #[inline]
    pub fn raw_height(&self, x: f32, z: f32) -> f32 {
        self.sample(x, z).height
    }

    /// Height of the terrain *surface* as rendered and collided with: the
    /// analytic height sampled on the 1 m grid and interpolated over the same
    /// triangles the full-detail terrain mesh uses.
    pub fn ground_height(&self, x: f32, z: f32) -> f32 {
        let fx0 = x.floor();
        let fz0 = z.floor();
        let fx = x - fx0;
        let fz = z - fz0;
        let h00 = self.raw_height(fx0, fz0);
        let h11 = self.raw_height(fx0 + 1.0, fz0 + 1.0);
        // Quads are split along the (0,0)-(1,1) diagonal.
        if fx > fz {
            let h10 = self.raw_height(fx0 + 1.0, fz0);
            h00 + fx * (h10 - h00) + fz * (h11 - h10)
        } else {
            let h01 = self.raw_height(fx0, fz0 + 1.0);
            h00 + fz * (h01 - h00) + fx * (h11 - h01)
        }
    }

    /// Surface normal of the interpolated terrain.
    pub fn ground_normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        let hl = self.ground_height(x - e, z);
        let hr = self.ground_height(x + e, z);
        let hd = self.ground_height(x, z - e);
        let hu = self.ground_height(x, z + e);
        Vec3::new(hl - hr, 2.0 * e, hd - hu).normalize()
    }

    /// Low-frequency value in `[0, 1]` used to vary ground colour.
    pub fn color_variation(&self, x: f32, z: f32) -> f32 {
        (self.detail.fbm(x / 23.0 + 101.0, z / 23.0 - 37.0, 2) * 0.6 + 0.5).clamp(0.0, 1.0)
    }

    pub fn biome_at(&self, x: f32, z: f32) -> Biome {
        self.sample(x, z).biome
    }

    /// Ambient air temperature in degrees Celsius before weather and time of day.
    pub fn base_temperature_c(&self, x: f32, z: f32) -> f32 {
        let s = self.sample(x, z);
        -12.0 + s.temperature.clamp(-0.3, 1.3) * 42.0 + s.biome.temperature_offset_c()
    }

    /// True if the point is inside the playable map square.
    pub fn in_bounds(&self, x: f32, z: f32) -> bool {
        let s = self.settings.size;
        (0.0..=s).contains(&x) && (0.0..=s).contains(&z)
    }

    /// Picks a deterministic beach spawn point. Different `attempt` values give
    /// different locations, so players do not all spawn on top of each other.
    pub fn find_spawn_point(&self, attempt: u64) -> Vec3 {
        let size = self.settings.size;
        let center = size * 0.5;
        let mut rng = Pcg32::new(splitmix64(self.settings.seed ^ 0x5EED_0000 ^ attempt));
        for _ in 0..64 {
            // March from the centre outwards along a random ray until we hit a beach.
            let a = rng.range(0.0, std::f32::consts::TAU);
            let (sin, cos) = (fast_sin(a), fast_sin(a + std::f32::consts::FRAC_PI_2));
            let mut r = 0.0;
            while r < center {
                let x = center + cos * r;
                let z = center + sin * r;
                let s = self.sample(x, z);
                if s.biome == Biome::Coastal && s.height > WATER_LEVEL + 0.6 && s.height < 4.0 {
                    let normal = self.ground_normal(x, z);
                    if normal.y > 0.92 {
                        return Vec3::new(x, self.ground_height(x, z), z);
                    }
                }
                r += 4.0;
            }
        }
        // Fallback: highest point near the centre.
        let mut best = Vec3::new(center, self.ground_height(center, center), center);
        for i in 0..64 {
            let x = center + (i % 8) as f32 * 16.0 - 64.0;
            let z = center + (i / 8) as f32 * 16.0 - 64.0;
            let h = self.ground_height(x, z);
            if h > best.y {
                best = Vec3::new(x, h, z);
            }
        }
        best
    }
}

/// Polynomial sine; deterministic across platforms (unlike `f32::sin`).
pub fn fast_sin(x: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    // Wrap into [-PI, PI].
    let mut x = x - (x / TAU).floor() * TAU;
    if x > PI {
        x -= TAU;
    }
    // Bhaskara-style parabola with one refinement step (max error ~0.001).
    let y = 4.0 / PI * x - 4.0 / (PI * PI) * x * x.abs();
    0.225 * (y * y.abs() - y) + y
}

fn classify(h: f32, temperature: f32, moisture: f32, mountain: f32, swamp: f32) -> Biome {
    if h < WATER_LEVEL - 4.0 {
        return Biome::Ocean;
    }
    if h < WATER_LEVEL + 2.2 && swamp < 0.5 {
        return Biome::Coastal;
    }
    if temperature < 0.16 {
        return Biome::Snow;
    }
    if h > 72.0 || (mountain > 0.55 && h > 38.0) {
        return Biome::RockyMountains;
    }
    if temperature < 0.27 {
        return Biome::Tundra;
    }
    if temperature > 0.74 && moisture < 0.5 {
        return Biome::Desert;
    }
    if swamp > 0.5 {
        return Biome::Swamp;
    }
    // Cooler forests have turned.
    if moisture > 0.42 && temperature < 0.4 {
        return Biome::AutumnWoodland;
    }
    if moisture > 0.6 {
        return Biome::DenseWoodland;
    }
    if moisture > 0.42 {
        return Biome::TemperateForest;
    }
    Biome::Grassland
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(seed: u64) -> WorldGen {
        WorldGen::new(WorldSettings { seed, size: 2048.0 })
    }

    #[test]
    fn same_seed_gives_identical_terrain() {
        let a = world(9001);
        let b = world(9001);
        for i in 0..500 {
            let x = (i * 37 % 2048) as f32 + 0.25;
            let z = (i * 91 % 2048) as f32 + 0.75;
            assert_eq!(a.ground_height(x, z).to_bits(), b.ground_height(x, z).to_bits());
            assert_eq!(a.biome_at(x, z), b.biome_at(x, z));
        }
    }

    #[test]
    fn different_seeds_give_different_terrain() {
        let a = world(1);
        let b = world(2);
        let differing = (0..200)
            .filter(|i| {
                let x = (i * 53 % 2048) as f32;
                let z = (i * 29 % 2048) as f32;
                (a.raw_height(x, z) - b.raw_height(x, z)).abs() > 0.5
            })
            .count();
        assert!(differing > 150, "only {differing} samples differ");
    }

    #[test]
    fn map_edges_are_ocean_and_centre_region_is_land() {
        for seed in [1u64, 42, 777, 123_456] {
            let w = world(seed);
            for i in 0..64 {
                let t = i as f32 / 63.0 * 2048.0;
                for (x, z) in [(t, 0.0), (t, 2048.0), (0.0, t), (2048.0, t)] {
                    assert!(w.raw_height(x, z) < WATER_LEVEL, "edge ({x},{z}) is land for seed {seed}");
                }
            }
            let land = (0..400)
                .filter(|i| {
                    let x = 700.0 + (i % 20) as f32 * 32.0;
                    let z = 700.0 + (i / 20) as f32 * 32.0;
                    w.raw_height(x, z) > WATER_LEVEL
                })
                .count();
            assert!(land > 280, "seed {seed}: centre has only {land}/400 land samples");
        }
    }

    #[test]
    fn worlds_contain_many_biomes() {
        use std::collections::HashSet;
        let mut union = HashSet::new();
        for seed in [3u64, 1337, 4242] {
            let w = world(seed);
            let mut seen = HashSet::new();
            for i in 0..(96 * 96) {
                let x = (i % 96) as f32 * 21.3;
                let z = (i / 96) as f32 * 21.3;
                seen.insert(w.biome_at(x, z));
            }
            assert!(seen.len() >= 6, "seed {seed}: only {} biomes: {seen:?}", seen.len());
            union.extend(seen);
        }
        assert_eq!(union.len(), Biome::ALL.len(), "missing biomes: {union:?}");
    }

    #[test]
    fn ground_height_matches_grid_at_integer_points() {
        let w = world(5);
        for i in 0..100 {
            let x = (300 + i * 7) as f32;
            let z = (400 + i * 3) as f32;
            assert_eq!(w.ground_height(x, z), w.raw_height(x, z));
        }
    }

    #[test]
    fn spawn_points_are_dry_land() {
        let w = world(77);
        for attempt in 0..8 {
            let p = w.find_spawn_point(attempt);
            assert!(p.y > WATER_LEVEL, "spawn {p} is underwater");
            assert!(w.in_bounds(p.x, p.z));
        }
    }

    #[test]
    fn fast_sin_is_accurate() {
        for i in -100..100 {
            let x = i as f32 * 0.137;
            assert!((fast_sin(x) - x.sin()).abs() < 0.002, "{x}");
        }
    }
}
