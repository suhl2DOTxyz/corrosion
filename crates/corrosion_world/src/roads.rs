//! Dirt roads between ruins: a minimum spanning tree over the ruin sites,
//! each link routed with A* across the terrain (avoiding water and steep
//! slopes), smoothed, and indexed in a grid for fast "is this on a road"
//! queries during terrain, object and grass generation.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use corrosion_shared::{Vec3, WATER_LEVEL};

use crate::generator::WorldGen;

/// Half width of the worn track in metres.
pub const ROAD_HALF_WIDTH: f32 = 2.2;
const GRID: f32 = 16.0;
const INDEX_CELL: f32 = 32.0;

#[derive(Clone, Debug, Default)]
pub struct Roads {
    /// Each road as a polyline (XZ in x/z, ground height in y).
    pub paths: Vec<Vec<Vec3>>,
    index: HashMap<(i32, i32), Vec<(u32, u32)>>,
}

#[derive(Copy, Clone, PartialEq)]
struct Open {
    f: f32,
    cell: (i32, i32),
}
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then_with(|| o.cell.cmp(&self.cell))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// A* over a coarse grid; `None` if the sites cannot be linked over land.
fn route(wg: &WorldGen, a: Vec3, b: Vec3) -> Option<Vec<Vec3>> {
    let n = (wg.size() / GRID) as i32;
    let cell = |p: Vec3| ((p.x / GRID) as i32, (p.z / GRID) as i32);
    let centre = |c: (i32, i32)| ((c.0 as f32 + 0.5) * GRID, (c.1 as f32 + 0.5) * GRID);
    let height = |c: (i32, i32)| {
        let (x, z) = centre(c);
        wg.ground_height(x, z)
    };
    let (start, goal) = (cell(a), cell(b));
    let h = |c: (i32, i32)| (((c.0 - goal.0) as f32).hypot((c.1 - goal.1) as f32)) * GRID;
    let mut open = BinaryHeap::new();
    let mut g: HashMap<(i32, i32), f32> = HashMap::new();
    let mut came: HashMap<(i32, i32), (i32, i32)> = HashMap::new();
    g.insert(start, 0.0);
    open.push(Open { f: h(start), cell: start });
    let mut expanded = 0;
    while let Some(Open { cell: c, .. }) = open.pop() {
        if c == goal {
            let mut out = vec![b];
            let mut cur = c;
            while let Some(&prev) = came.get(&cur) {
                let (x, z) = centre(prev);
                out.push(Vec3::new(x, wg.ground_height(x, z), z));
                cur = prev;
            }
            out.pop();
            out.push(a);
            out.reverse();
            return Some(out);
        }
        expanded += 1;
        if expanded > 40_000 {
            return None;
        }
        let gc = g[&c];
        let hc = height(c);
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let nb = (c.0 + dx, c.1 + dz);
            if nb.0 < 2 || nb.1 < 2 || nb.0 >= n - 2 || nb.1 >= n - 2 {
                continue;
            }
            let hn = height(nb);
            if hn < WATER_LEVEL + 0.8 {
                continue;
            }
            let run = if dx != 0 && dz != 0 { GRID * std::f32::consts::SQRT_2 } else { GRID };
            let slope = (hn - hc).abs() / run;
            if slope > 0.35 {
                continue;
            }
            // Roads prefer gentle ground.
            let cost = gc + run * (1.0 + slope * slope * 60.0);
            if g.get(&nb).is_none_or(|&old| cost < old) {
                g.insert(nb, cost);
                came.insert(nb, c);
                open.push(Open { f: cost + h(nb), cell: nb });
            }
        }
    }
    None
}

/// Chaikin corner cutting, twice: turns the grid staircase into curves.
fn smooth(path: &[Vec3], wg: &WorldGen) -> Vec<Vec3> {
    let mut p = path.to_vec();
    for _ in 0..2 {
        if p.len() < 3 {
            break;
        }
        let mut q = vec![p[0]];
        for w in p.windows(2) {
            q.push(w[0] * 0.75 + w[1] * 0.25);
            q.push(w[0] * 0.25 + w[1] * 0.75);
        }
        q.push(*p.last().unwrap_or(&p[0]));
        p = q;
    }
    for v in &mut p {
        v.y = wg.ground_height(v.x, v.z);
    }
    p
}

fn dist_to_segment(x: f32, z: f32, a: Vec3, b: Vec3) -> f32 {
    let (abx, abz) = (b.x - a.x, b.z - a.z);
    let len2 = abx * abx + abz * abz;
    let t = if len2 > 0.0 { (((x - a.x) * abx + (z - a.z) * abz) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (px, pz) = (a.x + abx * t, a.z + abz * t);
    ((x - px).powi(2) + (z - pz).powi(2)).sqrt()
}

impl Roads {
    /// Links `sites` (ruin centres) with a minimum spanning tree of land routes.
    pub fn generate(wg: &WorldGen, sites: &[Vec3]) -> Roads {
        let mut roads = Roads::default();
        if sites.len() < 2 {
            return roads;
        }
        // Prim's algorithm on straight-line distances.
        let mut in_tree = vec![false; sites.len()];
        in_tree[0] = true;
        for _ in 1..sites.len() {
            let mut best: Option<(f32, usize, usize)> = None;
            for (i, a) in sites.iter().enumerate().filter(|(i, _)| in_tree[*i]) {
                for (j, b) in sites.iter().enumerate().filter(|(j, _)| !in_tree[*j]) {
                    let d = a.distance(*b);
                    if best.is_none_or(|(bd, _, _)| d < bd) {
                        best = Some((d, i, j));
                    }
                }
            }
            let Some((_, i, j)) = best else { break };
            in_tree[j] = true;
            if let Some(path) = route(wg, sites[i], sites[j]) {
                roads.paths.push(smooth(&path, wg));
            }
        }
        // Index segments by the grid cells they touch.
        for (pi, path) in roads.paths.iter().enumerate() {
            for (si, w) in path.windows(2).enumerate() {
                let (lo_x, hi_x) = (w[0].x.min(w[1].x) - ROAD_HALF_WIDTH * 2.0, w[0].x.max(w[1].x) + ROAD_HALF_WIDTH * 2.0);
                let (lo_z, hi_z) = (w[0].z.min(w[1].z) - ROAD_HALF_WIDTH * 2.0, w[0].z.max(w[1].z) + ROAD_HALF_WIDTH * 2.0);
                for cx in (lo_x / INDEX_CELL).floor() as i32..=(hi_x / INDEX_CELL).floor() as i32 {
                    for cz in (lo_z / INDEX_CELL).floor() as i32..=(hi_z / INDEX_CELL).floor() as i32 {
                        roads.index.entry((cx, cz)).or_default().push((pi as u32, si as u32));
                    }
                }
            }
        }
        roads
    }

    /// Distance from (x, z) to the nearest road centre line (∞ if far).
    pub fn distance(&self, x: f32, z: f32) -> f32 {
        let key = ((x / INDEX_CELL).floor() as i32, (z / INDEX_CELL).floor() as i32);
        let Some(segs) = self.index.get(&key) else { return f32::INFINITY };
        segs.iter()
            .map(|&(p, s)| {
                let path = &self.paths[p as usize];
                dist_to_segment(x, z, path[s as usize], path[s as usize + 1])
            })
            .fold(f32::INFINITY, f32::min)
    }

    /// 0..1 how much of a worn track is at (x, z).
    pub fn wear(&self, x: f32, z: f32) -> f32 {
        let d = self.distance(x, z);
        corrosion_shared::math::smoothstep(ROAD_HALF_WIDTH * 1.6, ROAD_HALF_WIDTH * 0.6, d)
    }

    /// Total length of all roads in metres.
    pub fn length(&self) -> f32 {
        self.paths.iter().map(|p| p.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::WorldSettings;

    #[test]
    fn roads_link_ruins_over_dry_land() {
        let wg = WorldGen::new(WorldSettings::default());
        let ruins = wg.ruins();
        let roads = &ruins.roads;
        assert!(!roads.paths.is_empty(), "no roads");
        assert!(roads.length() > 500.0, "roads are only {} m long", roads.length());
        for path in &roads.paths {
            for p in path {
                assert!(p.y > WATER_LEVEL, "road dips into water at {p:?}");
            }
            // Each road starts and ends at a ruin.
            for end in [path[0], *path.last().unwrap()] {
                assert!(ruins.sites.iter().any(|s| s.center.distance(end) < 1.0));
            }
        }
        // Queries agree with the geometry.
        let p = roads.paths[0][roads.paths[0].len() / 2];
        assert!(roads.wear(p.x, p.z) > 0.99);
        assert_eq!(roads.wear(p.x + 30.0, p.z + 30.0).min(roads.wear(p.x - 400.0, p.z)), 0.0);
    }
}
