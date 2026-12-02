//! Procedural low-poly model library for natural objects.
//!
//! Every model is flat-shaded and vertex coloured so the whole object layer of
//! a chunk can be merged into a single mesh with one shared material. Models
//! are generated once at startup for several variants and three LOD levels.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use bevy::math::{Mat3, Vec3};
use corrosion_shared::rng::Pcg32;
use corrosion_world::objects::{ObjectKind, WorldObject};

/// Number of visual variants generated per object kind.
pub const VARIANTS: u8 = 4;
/// Number of object LOD levels.
pub const OBJECT_LODS: u8 = 3;

/// Surface material of a triangle: selects a photographic detail texture
/// (and normal map) in the object shader. Vertex colours still set the hue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Surface {
    /// Untextured vertex colour.
    #[default]
    Plain = 0,
    Bark = 1,
    Wood = 2,
    Stone = 3,
    Metal = 4,
    Foliage = 5,
    Cloth = 6,
    Hide = 7,
}

impl Surface {
    /// Texture array layers, in order (layer = surface - 1).
    pub const TEXTURED: [Surface; 7] = [Surface::Bark, Surface::Wood, Surface::Stone, Surface::Metal, Surface::Foliage, Surface::Cloth, Surface::Hide];
}

/// CPU-side mesh under construction (linear vertex colours, flat normals).
///
/// Texture coordinates are generated per triangle by box projection in model
/// space (metres), so models need no hand-made UVs. `surface` and `grain`
/// apply to the triangles added after they are set.
#[derive(Default, Clone, Debug)]
pub struct MeshBuilder {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 4]>,
    /// Box-projected texture coordinates in metres.
    pub uvs: Vec<[f32; 2]>,
    /// x: `Surface` as a float, y: wind sway weight (0 = rigid).
    pub surfaces: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// Surface for subsequently added triangles.
    pub surface: Surface,
    /// Model-space axis (0 = X, 1 = Y, 2 = Z) the texture's U direction
    /// (wood grain) should follow where possible; `None` = default projection.
    pub grain: Option<usize>,
}

#[inline]
fn lin(c: [f32; 3]) -> [f32; 3] {
    // Colours below are authored in sRGB.
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    [f(c[0]), f(c[1]), f(c[2])]
}

fn shade(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

impl MeshBuilder {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Flat-shaded triangle (counter-clockwise = front). `color` is sRGB.
    pub fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, color: [f32; 3]) {
        let n = (b - a).cross(c - a).normalize_or_zero();
        let base = self.positions.len() as u32;
        let col = lin(color);
        // Box projection onto the plane of the dominant normal axis. Side
        // faces map V to -Y so vertical texture features stay vertical.
        let an = n.abs();
        let d = if an.x >= an.y && an.x >= an.z {
            0
        } else if an.y >= an.z {
            1
        } else {
            2
        };
        let (ua, va) = match self.grain {
            Some(g) if g != d && g < 3 => (g, 3 - d - g),
            _ => match d {
                0 => (2, 1),
                1 => (0, 2),
                _ => (0, 1),
            },
        };
        let surface = self.surface as u8 as f32;
        for p in [a, b, c] {
            self.positions.push(p.to_array());
            self.normals.push(n.to_array());
            self.colors.push([col[0], col[1], col[2], 1.0]);
            self.uvs.push([p[ua], if va == 1 { -p[va] } else { p[va] }]);
            self.surfaces.push([surface, 0.0]);
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    /// Runs `f` with `surface` set, restoring the previous surface afterwards.
    pub fn with_surface(&mut self, surface: Surface, f: impl FnOnce(&mut Self)) {
        let prev = std::mem::replace(&mut self.surface, surface);
        f(self);
        self.surface = prev;
    }

    pub fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: [f32; 3]) {
        self.tri(a, b, c, color);
        self.tri(a, c, d, color);
    }

    /// Tapered cylinder between two points (no caps unless `cap`).
    pub fn cylinder(&mut self, bottom: Vec3, top: Vec3, r0: f32, r1: f32, sides: u32, color: [f32; 3], rng: &mut Pcg32, cap: bool) {
        let axis = (top - bottom).normalize_or(Vec3::Y);
        let side = if axis.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let u = axis.cross(side).normalize();
        let v = axis.cross(u);
        let ring = |center: Vec3, r: f32, i: u32| {
            let a = i as f32 / sides as f32 * TAU;
            center + (u * a.cos() + v * a.sin()) * r
        };
        for i in 0..sides {
            let k = rng.range(0.88, 1.08);
            let (b0, b1) = (ring(bottom, r0, i), ring(bottom, r0, i + 1));
            let (t0, t1) = (ring(top, r1, i), ring(top, r1, i + 1));
            self.quad(b0, b1, t1, t0, shade(color, k));
            if cap {
                self.tri(top, t0, t1, shade(color, k * 0.95));
            }
        }
    }

    /// Cone with its base centred at `base`.
    pub fn cone(&mut self, base: Vec3, radius: f32, height: f32, sides: u32, color: [f32; 3], tip_color: Option<[f32; 3]>, rng: &mut Pcg32, bottom: bool) {
        let tip = base + Vec3::Y * height;
        let phase = rng.range(0.0, TAU);
        for i in 0..sides {
            let a0 = phase + i as f32 / sides as f32 * TAU;
            let a1 = phase + (i + 1) as f32 / sides as f32 * TAU;
            let droop = rng.range(-0.15, 0.1) * height;
            let p0 = base + Vec3::new(a0.cos() * radius, droop, a0.sin() * radius);
            let p1 = base + Vec3::new(a1.cos() * radius, droop, a1.sin() * radius);
            let k = rng.range(0.85, 1.1);
            let c = match tip_color {
                Some(t) => mix(color, t, rng.range(0.55, 0.9)),
                None => color,
            };
            self.tri(p0, tip, p1, shade(c, k));
            if bottom {
                self.tri(p0, p1, base, shade(color, 0.6));
            }
        }
    }

    /// Low-poly rock or foliage blob: an icosahedron (optionally subdivided once)
    /// with jittered vertices. `patch` returns an optional overlay colour per face.
    pub fn blob(
        &mut self,
        center: Vec3,
        radii: Vec3,
        subdivide: bool,
        jitter: f32,
        color: [f32; 3],
        rng: &mut Pcg32,
        mut patch: impl FnMut(&mut Pcg32, Vec3) -> Option<[f32; 3]>,
    ) {
        let (verts, faces) = icosphere(subdivide);
        let verts: Vec<Vec3> = verts
            .into_iter()
            .map(|v| {
                let j = 1.0 + rng.range(-jitter, jitter);
                center + v * radii * j
            })
            .collect();
        for [a, b, c] in faces {
            let (pa, pb, pc) = (verts[a], verts[b], verts[c]);
            let n = (pb - pa).cross(pc - pa).normalize_or_zero();
            // Fake ambient occlusion: darker underneath.
            let ao = 0.72 + 0.28 * (n.y * 0.5 + 0.5);
            let base = patch(rng, n).unwrap_or(color);
            self.tri(pa, pb, pc, shade(base, ao * rng.range(0.9, 1.08)));
        }
    }

    /// Appends `other` transformed by yaw rotation, uniform scale and translation.
    pub fn append_transformed(&mut self, other: &MeshBuilder, translation: Vec3, yaw: f32, scale: f32) {
        self.append_tinted(other, translation, yaw, scale, [1.0, 1.0, 1.0]);
    }

    /// Like `append_transformed`, multiplying vertex colours by `tint` (linear).
    pub fn append_tinted(&mut self, other: &MeshBuilder, translation: Vec3, yaw: f32, scale: f32, tint: [f32; 3]) {
        let rot = Mat3::from_rotation_y(yaw);
        let base = self.positions.len() as u32;
        self.positions
            .extend(other.positions.iter().map(|p| (rot * Vec3::from(*p) * scale + translation).to_array()));
        self.normals.extend(other.normals.iter().map(|n| (rot * Vec3::from(*n)).to_array()));
        self.colors.extend(other.colors.iter().map(|c| [c[0] * tint[0], c[1] * tint[1], c[2] * tint[2], c[3]]));
        // Texture coordinates stay in model space, so textures move with objects.
        self.uvs.extend(other.uvs.iter().map(|uv| [uv[0] * scale, uv[1] * scale]));
        // Sway weights grow with height, so scaled-up trees bend a little more.
        self.surfaces.extend(other.surfaces.iter().map(|s| [s[0], s[1] * scale]));
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
}

/// Unit icosahedron, optionally subdivided once (80 faces).
fn icosphere(subdivide: bool) -> (Vec<Vec3>, Vec<[usize; 3]>) {
    let t = (1.0 + 5.0f32.sqrt()) / 2.0;
    let mut v: Vec<Vec3> = [
        (-1.0, t, 0.0),
        (1.0, t, 0.0),
        (-1.0, -t, 0.0),
        (1.0, -t, 0.0),
        (0.0, -1.0, t),
        (0.0, 1.0, t),
        (0.0, -1.0, -t),
        (0.0, 1.0, -t),
        (t, 0.0, -1.0),
        (t, 0.0, 1.0),
        (-t, 0.0, -1.0),
        (-t, 0.0, 1.0),
    ]
    .iter()
    .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
    .collect();
    let mut f: Vec<[usize; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    if subdivide {
        let mut cache: HashMap<(usize, usize), usize> = HashMap::new();
        let mut mid = |a: usize, b: usize, v: &mut Vec<Vec3>| {
            let key = (a.min(b), a.max(b));
            *cache.entry(key).or_insert_with(|| {
                v.push(((v[a] + v[b]) * 0.5).normalize());
                v.len() - 1
            })
        };
        let mut nf = Vec::with_capacity(80);
        for [a, b, c] in f {
            let ab = mid(a, b, &mut v);
            let bc = mid(b, c, &mut v);
            let ca = mid(c, a, &mut v);
            nf.extend_from_slice(&[[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        f = nf;
    }
    (v, f)
}

const BARK: [f32; 3] = [0.30, 0.21, 0.14];
const DARK_BARK: [f32; 3] = [0.2, 0.15, 0.11];
const PINE_GREEN: [f32; 3] = [0.13, 0.25, 0.13];
const LEAF_GREEN: [f32; 3] = [0.22, 0.36, 0.13];
const BIRCH_LEAF: [f32; 3] = [0.42, 0.52, 0.2];
const SNOW: [f32; 3] = [0.86, 0.89, 0.93];
const ROCK: [f32; 3] = [0.44, 0.42, 0.4];

/// Builds the model for `kind` at a variant and LOD (0 = full detail).
pub fn build_model(kind: ObjectKind, variant: u8, lod: u8) -> MeshBuilder {
    if lod == 0
        && let Some(model) = blender_world_model(kind, variant)
    {
        return model.clone();
    }
    let mut m = MeshBuilder::default();
    let mut rng = Pcg32::new(0xA11CE ^ ((kind as u64) << 16) ^ ((variant as u64) << 8) ^ lod as u64);
    let hi = lod == 0;
    let far = lod >= 2;
    m.surface = match kind.class() {
        corrosion_world::objects::ObjectClass::Rock => Surface::Stone,
        corrosion_world::objects::ObjectClass::Plant => Surface::Foliage,
        _ => Surface::Bark,
    };
    match kind {
        ObjectKind::PineTree | ObjectKind::SnowPine => {
            let snow = kind == ObjectKind::SnowPine;
            let h = rng.range(8.0, 11.0);
            let tiers = if far { 1 } else if hi { 4 } else { 2 };
            if !far {
                m.cylinder(Vec3::ZERO, Vec3::Y * h * 0.3, 0.32, 0.22, if hi { 6 } else { 4 }, BARK, &mut rng, false);
            }
            let sides = if far { 4 } else if hi { 7 } else { 5 };
            let green = shade(PINE_GREEN, rng.range(0.85, 1.1));
            m.surface = Surface::Foliage;
            for t in 0..tiers {
                let f = t as f32 / tiers as f32;
                let base_y = if far { h * 0.15 } else { h * (0.18 + f * 0.62) };
                let radius = if far { 2.3 } else { 2.7 * (1.0 - f * 0.62) };
                let height = if far { h * 0.85 } else { h * 0.36 * (1.0 - f * 0.25) };
                m.cone(Vec3::Y * base_y, radius, height, sides, green, snow.then_some(SNOW), &mut rng, hi);
            }
        }
        ObjectKind::OakTree | ObjectKind::AutumnOak => {
            let h = rng.range(3.0, 3.8);
            if !far {
                m.cylinder(Vec3::ZERO, Vec3::Y * h, 0.45, 0.3, if hi { 7 } else { 4 }, BARK, &mut rng, false);
            }
            if hi {
                for i in 0..3 {
                    let a = i as f32 / 3.0 * TAU + rng.range(0.0, 1.0);
                    let end = Vec3::new(a.cos() * 1.6, h + 1.2, a.sin() * 1.6);
                    m.cylinder(Vec3::Y * (h * 0.75), end, 0.18, 0.08, 4, BARK, &mut rng, false);
                }
            }
            let blobs = if far { 1 } else if hi { 5 } else { 2 };
            let leaf = if kind == ObjectKind::AutumnOak {
                // Each tree turns its own shade of orange, red or bronze.
                let t = rng.next_f32();
                shade(mix([0.72, 0.3, 0.08], [0.62, 0.16, 0.08], t), rng.range(0.85, 1.1))
            } else {
                shade(LEAF_GREEN, rng.range(0.85, 1.12))
            };
            m.surface = Surface::Foliage;
            for i in 0..blobs {
                let a = i as f32 / blobs as f32 * TAU + rng.range(0.0, 0.8);
                let off = if blobs == 1 { Vec3::ZERO } else { Vec3::new(a.cos() * 1.5, rng.range(-0.4, 0.8), a.sin() * 1.5) };
                let r = if blobs == 1 { 3.0 } else { rng.range(1.7, 2.3) };
                m.blob(Vec3::Y * (h + 1.6) + off, Vec3::new(r, r * 0.8, r), hi, 0.18, leaf, &mut rng, |_, _| None);
            }
        }
        ObjectKind::BirchTree | ObjectKind::AutumnBirch => {
            let h = rng.range(6.0, 7.5);
            if !far {
                let segs = if hi { 5 } else { 2 };
                for s in 0..segs {
                    let y0 = h * s as f32 / segs as f32;
                    let y1 = h * (s + 1) as f32 / segs as f32;
                    let c = if s % 2 == 1 && hi { [0.28, 0.26, 0.24] } else { [0.82, 0.8, 0.74] };
                    let r = |y: f32| 0.2 - 0.1 * y / h;
                    m.cylinder(Vec3::Y * y0, Vec3::Y * y1, r(y0), r(y1), if hi { 6 } else { 4 }, c, &mut rng, false);
                }
            }
            let blobs = if far { 1 } else if hi { 4 } else { 2 };
            m.surface = Surface::Foliage;
            for i in 0..blobs {
                let y = h * (0.6 + 0.4 * i as f32 / blobs as f32);
                let off = Vec3::new(rng.range(-0.8, 0.8), 0.0, rng.range(-0.8, 0.8));
                let r = if blobs == 1 { 2.0 } else { rng.range(1.1, 1.6) };
                let leaf = if kind == ObjectKind::AutumnBirch { [0.82, 0.62, 0.14] } else { BIRCH_LEAF };
                m.blob(Vec3::Y * y + off, Vec3::new(r, r * 1.2, r), hi, 0.2, leaf, &mut rng, |_, _| None);
            }
        }
        ObjectKind::DeadTree => {
            let h = rng.range(4.5, 6.0);
            let grey = [0.36, 0.32, 0.28];
            m.cylinder(Vec3::ZERO, Vec3::Y * h, 0.3, 0.12, if hi { 6 } else { 4 }, grey, &mut rng, true);
            if !far {
                for i in 0..if hi { 4 } else { 2 } {
                    let a = rng.range(0.0, TAU);
                    let y = h * rng.range(0.35, 0.8);
                    let len = rng.range(1.2, 2.2) + i as f32 * 0.1;
                    let end = Vec3::new(a.cos() * len, y + len * 0.7, a.sin() * len);
                    m.cylinder(Vec3::Y * y, end, 0.1, 0.03, 3, grey, &mut rng, false);
                }
            }
        }
        ObjectKind::SwampTree => {
            let h = rng.range(3.5, 4.5);
            m.cylinder(Vec3::ZERO, Vec3::Y * h, 0.6, 0.38, if hi { 7 } else { 4 }, DARK_BARK, &mut rng, false);
            if hi {
                for i in 0..5 {
                    let a = i as f32 / 5.0 * TAU + rng.range(0.0, 0.6);
                    let foot = Vec3::new(a.cos() * 1.3, -0.3, a.sin() * 1.3);
                    m.cylinder(Vec3::Y * 0.9, foot, 0.16, 0.08, 4, DARK_BARK, &mut rng, false);
                }
            }
            let blobs = if far { 1 } else if hi { 4 } else { 2 };
            let leaf = [0.19, 0.25, 0.1];
            m.surface = Surface::Foliage;
            for i in 0..blobs {
                let a = i as f32 / blobs as f32 * TAU;
                let off = if blobs == 1 { Vec3::ZERO } else { Vec3::new(a.cos() * 1.8, rng.range(-0.3, 0.3), a.sin() * 1.8) };
                let r = if blobs == 1 { 3.4 } else { rng.range(2.0, 2.6) };
                m.blob(Vec3::Y * (h + 0.8) + off, Vec3::new(r, r * 0.55, r), hi, 0.2, leaf, &mut rng, |_, _| None);
            }
        }
        ObjectKind::Cactus => {
            m.surface = Surface::Plain;
            let green = [0.24, 0.4, 0.18];
            let h = rng.range(2.2, 3.2);
            let sides = if hi { 8 } else { 4 };
            m.cylinder(Vec3::ZERO, Vec3::Y * h, 0.3, 0.27, sides, green, &mut rng, true);
            if !far {
                for side in [-1.0f32, 1.0] {
                    let y = h * rng.range(0.35, 0.6);
                    let elbow = Vec3::new(side * 0.75, y, 0.0);
                    m.cylinder(Vec3::new(side * 0.2, y, 0.0), elbow, 0.16, 0.16, sides.min(6), green, &mut rng, false);
                    m.cylinder(elbow, elbow + Vec3::Y * rng.range(0.6, 1.1), 0.16, 0.14, sides.min(6), green, &mut rng, true);
                }
            }
        }
        ObjectKind::PalmTree => {
            let h = rng.range(5.5, 7.0);
            let segs = if hi { 5 } else { 2 };
            let lean = rng.range(0.6, 1.4);
            let point = |t: f32| Vec3::new(lean * t * t, h * t, 0.0);
            for s in 0..segs {
                let (t0, t1) = (s as f32 / segs as f32, (s + 1) as f32 / segs as f32);
                m.cylinder(point(t0), point(t1), 0.28 - 0.1 * t0, 0.28 - 0.1 * t1, if hi { 6 } else { 4 }, [0.45, 0.36, 0.24], &mut rng, false);
            }
            let top = point(1.0);
            let leaves = if far { 4 } else { 7 };
            m.surface = Surface::Foliage;
            for i in 0..leaves {
                let a = i as f32 / leaves as f32 * TAU;
                let dir = Vec3::new(a.cos(), 0.0, a.sin());
                let tip = top + dir * 2.8 - Vec3::Y * 1.2;
                let mid = top + dir * 1.5 + Vec3::Y * 0.35;
                let w = dir.cross(Vec3::Y) * 0.45;
                let c = [0.25, 0.42, 0.15];
                m.tri(top, mid + w, mid - w, c);
                m.tri(top, mid - w, mid + w, c);
                m.tri(mid + w, tip, mid - w, shade(c, 0.9));
                m.tri(mid - w, tip, mid + w, shade(c, 0.9));
            }
        }
        ObjectKind::Bush | ObjectKind::BerryBush => {
            let leaf = shade([0.2, 0.33, 0.13], rng.range(0.85, 1.1));
            let blobs = if hi { 3 } else { 1 };
            for i in 0..blobs {
                let a = i as f32 / blobs as f32 * TAU;
                let off = if blobs == 1 { Vec3::ZERO } else { Vec3::new(a.cos() * 0.45, 0.0, a.sin() * 0.45) };
                let r = rng.range(0.55, 0.8);
                let berries = kind == ObjectKind::BerryBush;
                m.blob(Vec3::Y * 0.45 + off, Vec3::new(r, r * 0.8, r), hi, 0.2, leaf, &mut rng, |rng, n| {
                    (berries && n.y > -0.3 && rng.chance(0.16)).then_some([0.55, 0.07, 0.12])
                });
            }
        }
        ObjectKind::DryShrub => {
            m.surface = Surface::Bark;
            let c = [0.5, 0.42, 0.26];
            for _ in 0..if hi { 7 } else { 3 } {
                let a = rng.range(0.0, TAU);
                let r = rng.range(0.35, 0.7);
                let end = Vec3::new(a.cos() * r, rng.range(0.5, 0.9), a.sin() * r);
                m.cylinder(Vec3::ZERO, end, 0.04, 0.015, 3, c, &mut rng, false);
            }
        }
        ObjectKind::Hemp => {
            let stalk = [0.36, 0.5, 0.2];
            let leaf = [0.3, 0.52, 0.18];
            for _ in 0..if hi { 6 } else { 3 } {
                let base = Vec3::new(rng.range(-0.25, 0.25), 0.0, rng.range(-0.25, 0.25));
                let top = base + Vec3::new(rng.range(-0.1, 0.1), rng.range(1.0, 1.5), rng.range(-0.1, 0.1));
                m.cylinder(base, top, 0.03, 0.02, 3, stalk, &mut rng, false);
                if hi {
                    m.cone(top - Vec3::Y * 0.45, 0.3, 0.55, 4, leaf, None, &mut rng, true);
                } else {
                    m.cone(top - Vec3::Y * 0.4, 0.3, 0.5, 3, leaf, None, &mut rng, false);
                }
            }
        }
        ObjectKind::Mushroom => {
            // A small cluster of pale stems with brown caps.
            for k in 0..if hi { 5 } else { 3 } {
                let a = k as f32 * 2.4 + rng.range(0.0, 0.6);
                let d = if k == 0 { 0.0 } else { rng.range(0.08, 0.22) };
                let base = Vec3::new(a.cos() * d, 0.0, a.sin() * d);
                let h = rng.range(0.07, 0.16);
                m.surface = Surface::Plain;
                m.cylinder(base, base + Vec3::Y * h, 0.018, 0.014, 5, [0.86, 0.82, 0.72], &mut rng, false);
                m.surface = Surface::Hide;
                let cap = mix([0.55, 0.36, 0.2], [0.68, 0.48, 0.3], rng.next_f32());
                m.blob(base + Vec3::Y * h, Vec3::new(0.05, 0.03, 0.05) * rng.range(0.8, 1.4), false, 0.1, cap, &mut rng, |_, _| None);
            }
        }
        ObjectKind::Boulder => {
            let r = Vec3::new(rng.range(1.6, 2.0), rng.range(1.1, 1.5), rng.range(1.4, 1.9));
            m.blob(Vec3::Y * 0.4, r, !far, 0.16, shade(ROCK, 0.85), &mut rng, |_, _| None);
        }
        ObjectKind::StoneNode => {
            m.blob(Vec3::Y * 0.25, Vec3::new(1.0, 0.8, 0.95), !far, 0.22, [0.56, 0.55, 0.52], &mut rng, |_, _| None);
            if hi {
                for _ in 0..3 {
                    let a = rng.range(0.0, TAU);
                    m.blob(Vec3::new(a.cos() * 0.9, 0.0, a.sin() * 0.9), Vec3::splat(0.3), false, 0.2, [0.5, 0.49, 0.47], &mut rng, |_, _| None);
                }
            }
        }
        ObjectKind::MetalNode => {
            m.blob(Vec3::Y * 0.25, Vec3::new(1.0, 0.82, 0.95), !far, 0.22, [0.28, 0.26, 0.25], &mut rng, |rng, _| {
                rng.chance(0.35).then(|| mix([0.55, 0.27, 0.11], [0.62, 0.45, 0.3], rng.next_f32() * 0.4))
            });
        }
        ObjectKind::SulfurNode => {
            m.blob(Vec3::Y * 0.25, Vec3::new(1.0, 0.8, 0.95), !far, 0.22, [0.6, 0.57, 0.47], &mut rng, |rng, n| {
                (n.y > -0.2 && rng.chance(0.4)).then(|| mix([0.85, 0.74, 0.16], [0.75, 0.6, 0.1], rng.next_f32()))
            });
        }
    }
    let _ = PI;
    // Trees and plants bend in the wind: more the higher a vertex is, so trunk
    // and canopy move together. Rocks stay rigid.
    if kind.class() != corrosion_world::objects::ObjectClass::Rock {
        for (s, p) in m.surfaces.iter_mut().zip(&m.positions) {
            s[1] = sway_weight(p[1]);
        }
    }
    m
}

const WORLD_MODELS: &str = include_str!("../../../assets/models/world_objects.obj");
static WORLD_CATALOG: OnceLock<HashMap<String, MeshBuilder>> = OnceLock::new();

fn blender_world_model(kind: ObjectKind, variant: u8) -> Option<&'static MeshBuilder> {
    WORLD_CATALOG
        .get_or_init(|| parse_world_catalog(WORLD_MODELS).unwrap_or_else(|error| panic!("invalid Blender world-object catalog: {error}")))
        .get(&format!("world_{}_{}", object_kind_key(kind), variant % VARIANTS))
}

fn object_kind_key(kind: ObjectKind) -> String {
    let mut name = String::new();
    for character in format!("{kind:?}").chars() {
        if character.is_uppercase() {
            if !name.is_empty() {
                name.push('_');
            }
            name.push(character.to_ascii_lowercase());
        } else {
            name.push(character);
        }
    }
    name
}

fn parse_world_catalog(source: &str) -> Result<HashMap<String, MeshBuilder>, String> {
    let mut positions = Vec::new();
    let mut models = HashMap::new();
    let mut current: Option<String> = None;
    let mut mesh = MeshBuilder::default();
    let mut color = [0.4, 0.3, 0.2];

    for (line_index, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("o") => {
                finish_world_model(&mut models, current.take(), std::mem::take(&mut mesh), line_index)?;
                let name = fields.next().ok_or_else(|| format!("line {} has no object name", line_index + 1))?;
                current = Some(name.to_owned());
                mesh = MeshBuilder::default();
            }
            Some("v") => {
                let values: Result<Vec<f32>, _> = fields.map(str::parse).collect();
                let values = values.map_err(|_| format!("line {} has an invalid vertex", line_index + 1))?;
                if values.len() != 3 || values.iter().any(|value| !value.is_finite()) {
                    return Err(format!("line {} must have three finite vertex coordinates", line_index + 1));
                }
                positions.push(Vec3::new(values[0], values[1], values[2]));
            }
            Some("usemtl") => {
                let name = fields.next().ok_or_else(|| format!("line {} has no material name", line_index + 1))?;
                let (surface, tint) = world_material(name).ok_or_else(|| format!("line {} uses unknown material {name}", line_index + 1))?;
                mesh.surface = surface;
                color = tint;
            }
            Some("f") => {
                if current.is_none() {
                    return Err(format!("line {} has a face outside a model", line_index + 1));
                }
                let face: Result<Vec<usize>, ()> = fields
                    .map(|field| {
                        field
                            .split('/')
                            .next()
                            .unwrap_or_default()
                            .parse::<usize>()
                            .map_err(|_| ())?
                            .checked_sub(1)
                            .ok_or(())
                    })
                    .collect();
                let face = face.map_err(|_| format!("line {} has an invalid face index", line_index + 1))?;
                if face.len() < 3 || face.iter().any(|index| *index >= positions.len()) {
                    return Err(format!("line {} references an invalid face", line_index + 1));
                }
                for index in 1..face.len() - 1 {
                    mesh.tri(positions[face[0]], positions[face[index]], positions[face[index + 1]], color);
                }
            }
            Some("vt" | "vn" | "s" | "g" | "mtllib") | None => {}
            Some(_) => {}
        }
    }
    finish_world_model(&mut models, current, mesh, source.lines().count())?;
    if models.is_empty() {
        return Err("the file contains no natural-object models".into());
    }
    Ok(models)
}

fn finish_world_model(
    models: &mut HashMap<String, MeshBuilder>,
    name: Option<String>,
    mut mesh: MeshBuilder,
    line_index: usize,
) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    if mesh.indices.is_empty() {
        return Err(format!("world model {name} has no triangles near line {}", line_index + 1));
    }
    let Some((kind_name, variant)) = name.strip_prefix("world_").and_then(|tail| tail.rsplit_once('_')) else {
        return Err(format!("unexpected world model name {name}"));
    };
    let kind = ObjectKind::ALL
        .into_iter()
        .find(|kind| object_kind_key(*kind) == kind_name)
        .ok_or_else(|| format!("unknown object kind in model name {name}"))?;
    if variant.parse::<u8>().is_err() {
        return Err(format!("invalid variant in model name {name}"));
    }
    if kind.class() != corrosion_world::objects::ObjectClass::Rock {
        for (surface, position) in mesh.surfaces.iter_mut().zip(&mesh.positions) {
            surface[1] = sway_weight(position[1]);
        }
    }
    if models.insert(name.clone(), mesh).is_some() {
        return Err(format!("duplicate world model {name}"));
    }
    Ok(())
}

fn world_material(name: &str) -> Option<(Surface, [f32; 3])> {
    let tags = [
        ("foliage", Surface::Foliage),
        ("bark", Surface::Bark),
        ("stone", Surface::Stone),
        ("metal", Surface::Metal),
        ("plain", Surface::Plain),
        ("wood", Surface::Wood),
        ("hide", Surface::Hide),
    ];
    for (tag, surface) in tags {
        let Some(hex) = name.strip_prefix(tag).and_then(|tail| tail.strip_prefix('_')) else { continue };
        if hex.len() != 6 {
            return None;
        }
        let mut color = [0.0; 3];
        for (index, channel) in color.iter_mut().enumerate() {
            *channel = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()? as f32 / 255.0;
        }
        return Some((surface, color));
    }
    None
}

/// Wind sway weight for a vertex `height` metres above the model's base.
pub fn sway_weight(height: f32) -> f32 {
    height.max(0.0).powf(1.5) * 0.05
}

/// Per-instance colour variation so neighbouring objects of one kind differ.
fn instance_tint(o: &WorldObject) -> [f32; 3] {
    let h = corrosion_shared::rng::splitmix64(o.id.0);
    let r = |shift: u32| ((h >> shift) & 0xFF) as f32 / 255.0;
    let bright = 0.82 + 0.3 * r(0);
    match o.kind.class() {
        corrosion_world::objects::ObjectClass::Rock => [bright, bright, bright * (0.96 + 0.08 * r(8))],
        // Vegetation drifts between yellowish and bluish greens.
        _ => {
            let hue = r(16) - 0.5;
            [bright * (1.0 + hue * 0.25), bright * (1.0 + hue * 0.08), bright * (1.0 - hue * 0.3)]
        }
    }
}

/// All object models, indexed by kind, variant and LOD.
pub struct ModelLibrary {
    models: HashMap<(ObjectKind, u8, u8), MeshBuilder>,
}

impl ModelLibrary {
    pub fn build() -> Self {
        let mut models = HashMap::new();
        for kind in ObjectKind::ALL {
            for v in 0..VARIANTS {
                for lod in 0..OBJECT_LODS {
                    models.insert((kind, v, lod), build_model(kind, v, lod));
                }
            }
        }
        Self { models }
    }

    pub fn get(&self, kind: ObjectKind, variant: u8, lod: u8) -> &MeshBuilder {
        &self.models[&(kind, variant % VARIANTS, lod.min(OBJECT_LODS - 1))]
    }

    /// Merges a chunk's objects into one mesh (positions relative to `origin`).
    pub fn merge_chunk<'a>(&self, objects: impl Iterator<Item = &'a WorldObject>, origin: Vec3, lod: u8) -> MeshBuilder {
        let mut out = MeshBuilder::default();
        for o in objects {
            // Small plants vanish at distance; they would be sub-pixel anyway.
            if lod >= 2 && matches!(o.kind.class(), corrosion_world::objects::ObjectClass::Plant) {
                continue;
            }
            let model = self.get(o.kind, o.variant, lod);
            out.append_tinted(model, o.position - origin, o.yaw, o.scale, instance_tint(o));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blender_lod0_catalog_covers_all_variants_within_mesh_budget() {
        let models = parse_world_catalog(WORLD_MODELS).expect("Blender world-object catalog parses");
        assert_eq!(models.len(), ObjectKind::ALL.len() * VARIANTS as usize);
        for kind in ObjectKind::ALL {
            for variant in 0..VARIANTS {
                let key = format!("world_{}_{}", object_kind_key(kind), variant);
                let mesh = models.get(&key).unwrap_or_else(|| panic!("missing Blender model {key}"));
                assert!(mesh.vertex_count() > 0, "{key} has no geometry");
                assert!(mesh.vertex_count() < 3_000, "{key} exceeds the 3,000-vertex budget: {}", mesh.vertex_count());
                assert_eq!(mesh.positions.len(), mesh.normals.len(), "{key} normals");
                assert_eq!(mesh.positions.len(), mesh.colors.len(), "{key} colors");
                assert_eq!(mesh.positions.len(), mesh.uvs.len(), "{key} UVs");
                assert_eq!(mesh.positions.len(), mesh.surfaces.len(), "{key} surfaces");
                assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()), "{key} has a non-finite vertex");
                assert!(mesh.indices.iter().all(|&index| (index as usize) < mesh.vertex_count()), "{key} has an invalid index");
                if kind.class() == corrosion_world::objects::ObjectClass::Rock {
                    assert!(mesh.surfaces.iter().all(|surface| surface[1] == 0.0), "{key} should not sway");
                } else {
                    assert!(mesh.surfaces.iter().any(|surface| surface[1] > 0.0), "{key} should sway");
                }
            }
        }
    }

    #[test]
    fn every_model_builds_and_lods_get_cheaper() {
        let lib = ModelLibrary::build();
        for kind in ObjectKind::ALL {
            let v0 = lib.get(kind, 0, 0).vertex_count();
            let v2 = lib.get(kind, 0, 2).vertex_count();
            assert!(v0 > 0, "{kind:?} has no geometry");
            assert!(v2 <= v0, "{kind:?}: lod2 {v2} > lod0 {v0}");
            assert!(v0 < 3000, "{kind:?} too heavy: {v0}");
            let m = lib.get(kind, 1, 0);
            assert_eq!(m.positions.len(), m.normals.len());
            assert_eq!(m.positions.len(), m.colors.len());
            assert_eq!(m.positions.len(), m.uvs.len());
            assert_eq!(m.positions.len(), m.surfaces.len());
            assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
        }
    }

    #[test]
    fn trees_use_bark_and_foliage_textures() {
        let m = build_model(ObjectKind::OakTree, 0, 0);
        let has = |s: Surface| m.surfaces.iter().any(|v| v[0] == s as u8 as f32);
        assert!(has(Surface::Bark) && has(Surface::Foliage));
        let rock = build_model(ObjectKind::Boulder, 0, 0);
        assert!(rock.surfaces.iter().all(|v| v[0] == Surface::Stone as u8 as f32));
    }

    #[test]
    fn vegetation_sways_and_rocks_do_not() {
        let tree = build_model(ObjectKind::PineTree, 0, 0);
        let base = tree.surfaces.iter().zip(&tree.positions).filter(|(_, p)| p[1] < 0.1).map(|(s, _)| s[1]).fold(0.0f32, f32::max);
        let top = tree.surfaces.iter().map(|s| s[1]).fold(0.0f32, f32::max);
        assert!(base < 0.01 && top > 1.0, "base {base} top {top}");
        let rock = build_model(ObjectKind::Boulder, 0, 0);
        assert!(rock.surfaces.iter().all(|s| s[1] == 0.0));
    }

    #[test]
    fn grain_steers_the_u_axis() {
        let mut m = MeshBuilder { grain: Some(1), ..Default::default() };
        // A face whose normal is +Z: by default U follows X; with vertical grain U follows Y.
        m.tri(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0), [1.0; 3]);
        assert_eq!(m.uvs[2], [2.0, 0.0]);
        m.grain = None;
        m.tri(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0), [1.0; 3]);
        assert_eq!(m.uvs[4], [1.0, -0.0]);
    }

    #[test]
    fn icosphere_has_expected_faces() {
        assert_eq!(icosphere(false).1.len(), 20);
        let (v, f) = icosphere(true);
        assert_eq!(f.len(), 80);
        assert_eq!(v.len(), 42);
    }
}
