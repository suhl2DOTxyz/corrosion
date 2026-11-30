//! Engine-agnostic terrain chunk mesh generation with LOD and skirts.

use corrosion_shared::math::smoothstep;
use corrosion_shared::{CHUNK_CELLS, ChunkCoord, WATER_LEVEL};

use crate::biome::Biome;
use crate::generator::WorldGen;

/// Number of terrain LOD levels. LOD `n` uses a grid spacing of `2^n` metres.
pub const TERRAIN_LODS: u32 = 4;

/// Raw vertex data for a terrain chunk; positions are relative to the chunk origin.
#[derive(Default, Debug, Clone)]
pub struct TerrainMeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// RGB: linear tint multiplier (≈1) for the texture layers. A: mud weight.
    pub colors: Vec<[f32; 4]>,
    /// Texture layer weights: (forest floor, sand).
    pub uvs: Vec<[f32; 2]>,
    /// Texture layer weights: (rock, snow). Grass is whatever remains.
    pub uv1: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub min_height: f32,
    pub max_height: f32,
}

/// Grid spacing in metres for a LOD level.
pub fn lod_step(lod: u32) -> i32 {
    1 << lod.min(TERRAIN_LODS - 1)
}

/// Builds the render mesh for one chunk at the requested LOD.
pub fn build_terrain_mesh(wg: &WorldGen, coord: ChunkCoord, lod: u32) -> TerrainMeshData {
    let step = lod_step(lod);
    let n = CHUNK_CELLS / step; // cells per edge
    let ox = coord.x * CHUNK_CELLS;
    let oz = coord.z * CHUNK_CELLS;

    // Heights on a grid with a one-cell border (for normals).
    let gw = (n + 3) as usize;
    let mut heights = vec![0.0f32; gw * gw];
    for gz in 0..gw {
        for gx in 0..gw {
            let wx = (ox + (gx as i32 - 1) * step) as f32;
            let wz = (oz + (gz as i32 - 1) * step) as f32;
            heights[gz * gw + gx] = wg.raw_height(wx, wz);
        }
    }
    let h_at = |ix: i32, iz: i32| heights[((iz + 1) as usize) * gw + (ix + 1) as usize];

    let vw = (n + 1) as usize;
    let skirt_count = 4 * n as usize;
    let mut out = TerrainMeshData {
        positions: Vec::with_capacity(vw * vw + skirt_count + 4),
        normals: Vec::with_capacity(vw * vw + skirt_count + 4),
        colors: Vec::with_capacity(vw * vw + skirt_count + 4),
        uvs: Vec::with_capacity(vw * vw + skirt_count + 4),
        uv1: Vec::with_capacity(vw * vw + skirt_count + 4),
        indices: Vec::with_capacity((n * n * 6) as usize + skirt_count * 12),
        min_height: f32::MAX,
        max_height: f32::MIN,
    };

    let blur = (step as f32).max(5.0);
    for iz in 0..=n {
        for ix in 0..=n {
            let h = h_at(ix, iz);
            let lx = (ix * step) as f32;
            let lz = (iz * step) as f32;
            let wx = ox as f32 + lx;
            let wz = oz as f32 + lz;

            let hl = h_at(ix - 1, iz);
            let hr = h_at(ix + 1, iz);
            let hd = h_at(ix, iz - 1);
            let hu = h_at(ix, iz + 1);
            let nx = hl - hr;
            let ny = 2.0 * step as f32;
            let nz = hd - hu;
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            let normal = [nx / len, ny / len, nz / len];

            let (tint, w) = ground_layers(wg, wx, wz, h, normal[1], blur);
            out.positions.push([lx, h, lz]);
            out.normals.push(normal);
            out.colors.push([tint[0], tint[1], tint[2], w[LAYER_MUD]]);
            out.uvs.push([w[LAYER_FOREST], w[LAYER_SAND]]);
            out.uv1.push([w[LAYER_ROCK], w[LAYER_SNOW]]);
            out.min_height = out.min_height.min(h);
            out.max_height = out.max_height.max(h);
        }
    }

    let idx = |ix: i32, iz: i32| (iz as u32) * (n as u32 + 1) + ix as u32;
    for iz in 0..n {
        for ix in 0..n {
            let a = idx(ix, iz);
            let b = idx(ix + 1, iz);
            let c = idx(ix, iz + 1);
            let d = idx(ix + 1, iz + 1);
            // Split along the (0,0)-(1,1) diagonal to match `WorldGen::ground_height`.
            out.indices.extend_from_slice(&[a, d, b, a, c, d]);
        }
    }

    // Skirts hide cracks between neighbouring chunks with different LODs.
    let skirt_depth = step as f32 * 2.0 + 1.5;
    let mut border: Vec<(i32, i32)> = Vec::with_capacity(skirt_count + 1);
    for ix in 0..n {
        border.push((ix, 0));
    }
    for iz in 0..n {
        border.push((n, iz));
    }
    for ix in (1..=n).rev() {
        border.push((ix, n));
    }
    for iz in (1..=n).rev() {
        border.push((0, iz));
    }
    let skirt_base = out.positions.len() as u32;
    for &(ix, iz) in &border {
        let top = idx(ix, iz) as usize;
        let mut p = out.positions[top];
        p[1] -= skirt_depth;
        out.positions.push(p);
        out.normals.push(out.normals[top]);
        out.colors.push(out.colors[top]);
        out.uvs.push(out.uvs[top]);
        out.uv1.push(out.uv1[top]);
    }
    let count = border.len() as u32;
    for i in 0..count {
        let j = (i + 1) % count;
        let (ax, az) = border[i as usize];
        let (bx, bz) = border[j as usize];
        let ta = idx(ax, az);
        let tb = idx(bx, bz);
        let sa = skirt_base + i;
        let sb = skirt_base + j;
        // Both windings, so the skirt is visible from either side.
        out.indices.extend_from_slice(&[ta, sa, tb, tb, sa, sb, ta, tb, sa, tb, sb, sa]);
    }
    out.min_height -= skirt_depth;
    out
}

/// Terrain texture layers (indices into the client's texture array).
pub const LAYER_GRASS: usize = 0;
pub const LAYER_FOREST: usize = 1;
pub const LAYER_SAND: usize = 2;
pub const LAYER_ROCK: usize = 3;
pub const LAYER_SNOW: usize = 4;
pub const LAYER_MUD: usize = 5;
pub const LAYERS: usize = 6;

/// Texture layer mix for a biome: grass, forest floor, sand, rock, snow, mud.
pub fn biome_layers(b: Biome) -> [f32; LAYERS] {
    match b {
        Biome::Ocean => [0.0, 0.0, 0.7, 0.0, 0.0, 0.3],
        Biome::Coastal => [0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
        Biome::Grassland => [0.85, 0.15, 0.0, 0.0, 0.0, 0.0],
        Biome::TemperateForest => [0.45, 0.55, 0.0, 0.0, 0.0, 0.0],
        Biome::DenseWoodland => [0.15, 0.75, 0.0, 0.0, 0.0, 0.1],
        Biome::Swamp => [0.25, 0.1, 0.0, 0.0, 0.0, 0.65],
        Biome::Desert => [0.0, 0.0, 0.9, 0.1, 0.0, 0.0],
        Biome::RockyMountains => [0.0, 0.25, 0.1, 0.65, 0.0, 0.0],
        Biome::Snow => [0.0, 0.0, 0.0, 0.05, 0.95, 0.0],
        // Patchy snow is added per vertex (see `ground_layers`).
        Biome::Tundra => [0.55, 0.05, 0.0, 0.2, 0.0, 0.2],
        Biome::AutumnWoodland => [0.2, 0.8, 0.0, 0.0, 0.0, 0.0],
    }
}

/// Subtle per-biome colour shift applied on top of the photographic textures.
fn biome_tint(b: Biome) -> [f32; 3] {
    match b {
        Biome::Grassland => [0.98, 1.02, 0.9],
        Biome::DenseWoodland => [0.82, 0.9, 0.84],
        Biome::Swamp => [0.82, 0.88, 0.72],
        Biome::Desert => [1.08, 0.98, 0.88],
        Biome::Snow => [0.97, 1.0, 1.04],
        Biome::Tundra => [0.9, 0.94, 0.92],
        Biome::AutumnWoodland => [1.12, 0.96, 0.78],
        _ => [1.0, 1.0, 1.0],
    }
}

/// Tint and texture layer weights for a vertex.
fn ground_layers(wg: &WorldGen, x: f32, z: f32, h: f32, normal_y: f32, blur: f32) -> ([f32; 3], [f32; LAYERS]) {
    let center = wg.sample(x, z);
    // Soft biome borders: average with offset samples.
    let mut w = biome_layers(center.biome);
    let mut tint = biome_tint(center.biome);
    for (dx, dz) in [(blur, 0.0), (-blur, 0.0), (0.0, blur), (0.0, -blur)] {
        let b = wg.biome_at(x + dx, z + dz);
        for (acc, v) in w.iter_mut().zip(biome_layers(b)) {
            *acc += v;
        }
        let t = biome_tint(b);
        for k in 0..3 {
            tint[k] += t[k];
        }
    }
    for v in &mut w {
        *v /= 5.0;
    }
    for t in &mut tint {
        *t /= 5.0;
    }
    let lerp_to = |w: &mut [f32; LAYERS], layer: usize, t: f32| {
        for (i, v) in w.iter_mut().enumerate() {
            *v = *v * (1.0 - t) + if i == layer { t } else { 0.0 };
        }
    };

    // Large-scale tonal variation so fields are not a flat colour.
    let v = wg.color_variation(x, z);
    let k = 0.9 + 0.2 * v;
    tint = [tint[0] * k, tint[1] * k, tint[2] * (0.93 + 0.14 * v)];

    // Tundra: snow lingers in patches.
    if center.biome == Biome::Tundra {
        let patch = smoothstep(0.55, 0.7, v);
        lerp_to(&mut w, LAYER_SNOW, patch * 0.85);
    }
    // Snow caps on high, flat-ish ground.
    let snow_line = 105.0 + v * 12.0;
    if center.biome != Biome::Desert {
        let snow = smoothstep(snow_line, snow_line + 8.0, h) * smoothstep(0.62, 0.8, normal_y);
        lerp_to(&mut w, LAYER_SNOW, snow);
    }
    // Trampled dirt around ruins.
    let ruins = wg.ruins();
    let dirt = ruins.dirt(x, z);
    if dirt > 0.0 {
        lerp_to(&mut w, LAYER_MUD, dirt * 0.7);
    }
    // Worn dirt roads: packed mud with sandy wheel ruts.
    let wear = ruins.roads.wear(x, z);
    if wear > 0.0 {
        lerp_to(&mut w, LAYER_MUD, wear * 0.75);
        lerp_to(&mut w, LAYER_SAND, wear * 0.2);
    }
    // Exposed rock on steep slopes (snow does not stick to cliffs either).
    let cliff = smoothstep(0.82, 0.68, normal_y);
    lerp_to(&mut w, LAYER_ROCK, cliff);

    // Darker, wet ground at the waterline and with depth.
    if h < WATER_LEVEL + 0.7 {
        let wet = smoothstep(WATER_LEVEL + 0.7, WATER_LEVEL, h) * 0.28;
        tint = [tint[0] * (1.0 - wet), tint[1] * (1.0 - wet), tint[2] * (1.0 - wet * 0.8)];
    }
    if h < WATER_LEVEL {
        let depth = smoothstep(0.0, 25.0, WATER_LEVEL - h) * 0.5;
        tint = [tint[0] * (1.0 - depth), tint[1] * (1.0 - depth * 0.8), tint[2] * (1.0 - depth * 0.6)];
    }
    (tint, w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::WorldSettings;

    #[test]
    fn mesh_has_expected_topology_for_each_lod() {
        let wg = WorldGen::new(WorldSettings::default());
        for lod in 0..TERRAIN_LODS {
            let m = build_terrain_mesh(&wg, ChunkCoord::new(12, 14), lod);
            let n = (CHUNK_CELLS / lod_step(lod)) as usize;
            let grid_verts = (n + 1) * (n + 1);
            assert_eq!(m.positions.len(), grid_verts + 4 * n);
            assert_eq!(m.positions.len(), m.normals.len());
            assert_eq!(m.positions.len(), m.colors.len());
            assert_eq!(m.positions.len(), m.uvs.len());
            assert_eq!(m.positions.len(), m.uv1.len());
            // Explicit layer weights never exceed 1 (grass takes the remainder).
            for i in 0..m.positions.len() {
                let sum = m.uvs[i][0] + m.uvs[i][1] + m.uv1[i][0] + m.uv1[i][1] + m.colors[i][3];
                assert!(sum <= 1.0001, "weights sum to {sum}");
            }
            assert_eq!(m.indices.len(), n * n * 6 + 4 * n * 12);
            assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
        }
    }

    #[test]
    fn lod0_mesh_matches_collision_heights() {
        let wg = WorldGen::new(WorldSettings::default());
        let coord = ChunkCoord::new(15, 16);
        let m = build_terrain_mesh(&wg, coord, 0);
        let origin = coord.origin();
        for &i in &[0usize, 65, 130, 1000, 4224] {
            let p = m.positions[i];
            let h = wg.ground_height(origin.x + p[0], origin.y + p[2]);
            assert!((h - p[1]).abs() < 1e-4, "vertex {i}: mesh {} vs ground {h}", p[1]);
        }
    }

    #[test]
    fn adjacent_chunks_share_edge_heights() {
        let wg = WorldGen::new(WorldSettings::default());
        let a = build_terrain_mesh(&wg, ChunkCoord::new(10, 10), 0);
        let b = build_terrain_mesh(&wg, ChunkCoord::new(11, 10), 0);
        let vw = CHUNK_CELLS as usize + 1;
        for iz in 0..vw {
            let right_edge_of_a = a.positions[iz * vw + vw - 1][1];
            let left_edge_of_b = b.positions[iz * vw][1];
            assert_eq!(right_edge_of_a, left_edge_of_b);
        }
    }

    #[test]
    fn terrain_triangles_face_up() {
        let wg = WorldGen::new(WorldSettings::default());
        let m = build_terrain_mesh(&wg, ChunkCoord::new(14, 14), 1);
        let n = (CHUNK_CELLS / lod_step(1)) as usize;
        for tri in m.indices[..n * n * 6].chunks(3) {
            let p = |i: u32| corrosion_shared::Vec3::from(m.positions[i as usize]);
            let normal = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            assert!(normal.y > 0.0, "downward-facing terrain triangle");
        }
    }
}
