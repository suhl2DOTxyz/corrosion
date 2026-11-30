//! Procedurally drawn item icons.
//!
//! Each item's `icon.shape` names a pictogram made of a few primitives
//! (circles, rotated rectangles, polygons) in a 0..1 coordinate space. They
//! are rasterised once at startup with 4x supersampling and a soft drop
//! shadow, giving every item an original, consistent icon without image files.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use corrosion_items::ItemId;

use crate::net::Data;

pub const ICON_SIZE: u32 = 64;
const SS: u32 = 4;

pub struct IconPlugin;

impl Plugin for IconPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, build_icons);
    }
}

/// Icon image per item.
#[derive(Resource, Default)]
pub struct ItemIcons(pub HashMap<ItemId, Handle<Image>>);

impl ItemIcons {
    pub fn get(&self, id: ItemId) -> Handle<Image> {
        self.0.get(&id).cloned().unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
enum Prim {
    Circle { c: (f32, f32), r: f32 },
    Rect { c: (f32, f32), w: f32, h: f32, angle: f32 },
    Poly(&'static [(f32, f32)]),
    /// Thick line segment.
    Line { a: (f32, f32), b: (f32, f32), w: f32 },
    Ring { c: (f32, f32), r: f32, w: f32 },
}

type Col = [f32; 3];

fn contains(p: Prim, x: f32, y: f32) -> bool {
    match p {
        Prim::Circle { c, r } => (x - c.0).powi(2) + (y - c.1).powi(2) <= r * r,
        Prim::Ring { c, r, w } => {
            let d = ((x - c.0).powi(2) + (y - c.1).powi(2)).sqrt();
            (d - r).abs() <= w * 0.5
        }
        Prim::Rect { c, w, h, angle } => {
            let (s, co) = angle.sin_cos();
            let dx = x - c.0;
            let dy = y - c.1;
            let lx = dx * co + dy * s;
            let ly = -dx * s + dy * co;
            lx.abs() <= w * 0.5 && ly.abs() <= h * 0.5
        }
        Prim::Line { a, b, w } => {
            let (vx, vy) = (b.0 - a.0, b.1 - a.1);
            let len2 = vx * vx + vy * vy;
            let t = (((x - a.0) * vx + (y - a.1) * vy) / len2).clamp(0.0, 1.0);
            let (px, py) = (a.0 + vx * t, a.1 + vy * t);
            (x - px).powi(2) + (y - py).powi(2) <= (w * 0.5).powi(2)
        }
        Prim::Poly(pts) => {
            let mut inside = false;
            let n = pts.len();
            let mut j = n - 1;
            for i in 0..n {
                let (xi, yi) = pts[i];
                let (xj, yj) = pts[j];
                if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                    inside = !inside;
                }
                j = i;
            }
            inside
        }
    }
}

/// The pictogram for a shape name as (primitive, colour) layers.
fn pictogram(shape: &str, p: Col, s: Col) -> Vec<(Prim, Col)> {
    let dark = [p[0] * 0.6, p[1] * 0.6, p[2] * 0.6];
    let light = [(p[0] * 1.3).min(1.0), (p[1] * 1.3).min(1.0), (p[2] * 1.3).min(1.0)];
    use Prim::*;
    match shape {
        "log" => vec![
            (Rect { c: (0.48, 0.55), w: 0.72, h: 0.28, angle: -0.35 }, p),
            (Circle { c: (0.8, 0.43), r: 0.15 }, s),
            (Ring { c: (0.8, 0.43), r: 0.08, w: 0.025 }, dark),
            (Line { a: (0.2, 0.62), b: (0.6, 0.48), w: 0.02 }, dark),
        ],
        "rock" => vec![(Poly(&[(0.18, 0.7), (0.25, 0.4), (0.48, 0.25), (0.75, 0.33), (0.85, 0.62), (0.65, 0.8), (0.3, 0.82)]), p), (Poly(&[(0.3, 0.42), (0.48, 0.3), (0.6, 0.35), (0.42, 0.48)]), light)],
        "ore" => vec![
            (Poly(&[(0.15, 0.72), (0.22, 0.38), (0.5, 0.22), (0.8, 0.32), (0.88, 0.65), (0.62, 0.84), (0.28, 0.84)]), p),
            (Circle { c: (0.4, 0.45), r: 0.08 }, s),
            (Circle { c: (0.62, 0.58), r: 0.1 }, s),
            (Circle { c: (0.35, 0.7), r: 0.06 }, s),
            (Circle { c: (0.68, 0.36), r: 0.05 }, s),
        ],
        "nugget" => vec![
            (Poly(&[(0.2, 0.7), (0.3, 0.5), (0.45, 0.55), (0.42, 0.75)]), p),
            (Poly(&[(0.45, 0.45), (0.6, 0.3), (0.78, 0.42), (0.7, 0.6), (0.52, 0.6)]), p),
            (Poly(&[(0.5, 0.75), (0.6, 0.62), (0.78, 0.68), (0.72, 0.82)]), s),
        ],
        "powder" => vec![(Poly(&[(0.12, 0.8), (0.3, 0.55), (0.5, 0.35), (0.7, 0.55), (0.88, 0.8)]), p), (Poly(&[(0.38, 0.5), (0.5, 0.38), (0.6, 0.5)]), light)],
        "cloth" => vec![(Poly(&[(0.2, 0.3), (0.8, 0.25), (0.75, 0.78), (0.25, 0.8)]), p), (Line { a: (0.22, 0.32), b: (0.74, 0.76), w: 0.03 }, dark), (Line { a: (0.3, 0.5), b: (0.6, 0.48), w: 0.02 }, dark)],
        "fat" => vec![(Circle { c: (0.5, 0.56), r: 0.28 }, p), (Circle { c: (0.42, 0.48), r: 0.09 }, light)],
        "bone" => vec![
            (Rect { c: (0.5, 0.5), w: 0.55, h: 0.12, angle: -0.6 }, p),
            (Circle { c: (0.24, 0.66), r: 0.08 }, p),
            (Circle { c: (0.32, 0.74), r: 0.08 }, p),
            (Circle { c: (0.68, 0.26), r: 0.08 }, p),
            (Circle { c: (0.76, 0.34), r: 0.08 }, p),
        ],
        "hide" => vec![(Poly(&[(0.2, 0.25), (0.4, 0.3), (0.6, 0.22), (0.8, 0.3), (0.72, 0.55), (0.82, 0.78), (0.55, 0.72), (0.4, 0.82), (0.2, 0.72), (0.28, 0.5)]), p)],
        "bottle" => vec![(Rect { c: (0.5, 0.6), w: 0.36, h: 0.46, angle: 0.0 }, p), (Rect { c: (0.5, 0.3), w: 0.14, h: 0.2, angle: 0.0 }, p), (Rect { c: (0.5, 0.62), w: 0.36, h: 0.14, angle: 0.0 }, s)],
        "berry" => vec![
            (Circle { c: (0.38, 0.6), r: 0.14 }, p),
            (Circle { c: (0.62, 0.62), r: 0.14 }, p),
            (Circle { c: (0.5, 0.42), r: 0.14 }, p),
            (Poly(&[(0.5, 0.28), (0.72, 0.15), (0.65, 0.32)]), s),
            (Circle { c: (0.45, 0.38), r: 0.04 }, light),
        ],
        "meat" => vec![(Circle { c: (0.42, 0.58), r: 0.24 }, p), (Line { a: (0.55, 0.45), b: (0.8, 0.22), w: 0.08 }, s), (Circle { c: (0.82, 0.2), r: 0.06 }, s)],
        "bandage" => vec![(Rect { c: (0.5, 0.5), w: 0.6, h: 0.42, angle: -0.2 }, p), (Rect { c: (0.5, 0.5), w: 0.22, h: 0.07, angle: -0.2 }, s), (Rect { c: (0.5, 0.5), w: 0.07, h: 0.22, angle: -0.2 }, s)],
        "jar" => vec![(Rect { c: (0.5, 0.58), w: 0.44, h: 0.48, angle: 0.0 }, s), (Rect { c: (0.5, 0.64), w: 0.36, h: 0.3, angle: 0.0 }, p), (Rect { c: (0.5, 0.3), w: 0.5, h: 0.1, angle: 0.0 }, dark)],
        "axe" => vec![(Line { a: (0.25, 0.85), b: (0.62, 0.2), w: 0.07 }, p), (Poly(&[(0.5, 0.18), (0.82, 0.18), (0.9, 0.42), (0.6, 0.4)]), s)],
        "pickaxe" => vec![(Line { a: (0.3, 0.88), b: (0.55, 0.25), w: 0.07 }, p), (Poly(&[(0.12, 0.35), (0.5, 0.18), (0.9, 0.28), (0.88, 0.34), (0.52, 0.28), (0.15, 0.42)]), s)],
        "torch" => vec![(Line { a: (0.4, 0.88), b: (0.55, 0.4), w: 0.08 }, p), (Circle { c: (0.57, 0.3), r: 0.12 }, s), (Poly(&[(0.48, 0.28), (0.6, 0.06), (0.68, 0.3)]), s)],
        "knife" => vec![(Poly(&[(0.3, 0.6), (0.75, 0.15), (0.82, 0.2), (0.4, 0.68)]), p), (Line { a: (0.18, 0.84), b: (0.36, 0.64), w: 0.09 }, s)],
        "spear" => vec![(Line { a: (0.12, 0.9), b: (0.72, 0.3), w: 0.05 }, p), (Poly(&[(0.65, 0.3), (0.88, 0.12), (0.72, 0.37)]), s)],
        "bow" => vec![(Ring { c: (0.25, 0.5), r: 0.42, w: 0.06 }, p), (Rect { c: (0.12, 0.5), w: 0.6, h: 0.9, angle: 0.0 }, [0.0, 0.0, 0.0]), (Line { a: (0.42, 0.12), b: (0.42, 0.88), w: 0.015 }, s)],
        "arrow" => vec![(Line { a: (0.15, 0.85), b: (0.78, 0.22), w: 0.035 }, p), (Poly(&[(0.72, 0.2), (0.88, 0.12), (0.8, 0.28)]), [0.6, 0.6, 0.62]), (Poly(&[(0.12, 0.8), (0.18, 0.92), (0.24, 0.86), (0.2, 0.78)]), s)],
        "pistol" => vec![(Rect { c: (0.55, 0.38), w: 0.6, h: 0.14, angle: 0.0 }, p), (Poly(&[(0.3, 0.42), (0.45, 0.42), (0.4, 0.78), (0.24, 0.78)]), s), (Rect { c: (0.45, 0.5), w: 0.1, h: 0.08, angle: 0.0 }, p)],
        "bullet" => vec![(Rect { c: (0.5, 0.58), w: 0.2, h: 0.4, angle: 0.0 }, p), (Poly(&[(0.4, 0.38), (0.5, 0.18), (0.6, 0.38)]), s)],
        "hood" => vec![(Circle { c: (0.5, 0.45), r: 0.3 }, p), (Rect { c: (0.5, 0.72), w: 0.6, h: 0.2, angle: 0.0 }, p), (Circle { c: (0.5, 0.5), r: 0.16 }, dark)],
        "shirt" => vec![(Poly(&[(0.3, 0.2), (0.42, 0.24), (0.58, 0.24), (0.7, 0.2), (0.9, 0.38), (0.78, 0.48), (0.72, 0.42), (0.72, 0.85), (0.28, 0.85), (0.28, 0.42), (0.22, 0.48), (0.1, 0.38)]), p), (Poly(&[(0.42, 0.24), (0.5, 0.34), (0.58, 0.24)]), dark)],
        "vest" => vec![(Poly(&[(0.3, 0.18), (0.42, 0.22), (0.5, 0.4), (0.58, 0.22), (0.7, 0.18), (0.78, 0.4), (0.74, 0.85), (0.26, 0.85), (0.22, 0.4)]), p), (Line { a: (0.5, 0.42), b: (0.5, 0.84), w: 0.02 }, dark)],
        "pants" => vec![(Poly(&[(0.28, 0.15), (0.72, 0.15), (0.78, 0.88), (0.58, 0.88), (0.5, 0.4), (0.42, 0.88), (0.22, 0.88)]), p), (Rect { c: (0.5, 0.18), w: 0.44, h: 0.06, angle: 0.0 }, dark)],
        "boots" => vec![(Poly(&[(0.3, 0.15), (0.55, 0.15), (0.55, 0.6), (0.85, 0.66), (0.85, 0.85), (0.3, 0.85)]), p), (Rect { c: (0.57, 0.82), w: 0.56, h: 0.06, angle: 0.0 }, dark)],
        "gloves" => vec![(Poly(&[(0.3, 0.85), (0.3, 0.4), (0.36, 0.2), (0.44, 0.38), (0.48, 0.15), (0.56, 0.36), (0.62, 0.18), (0.68, 0.4), (0.82, 0.38), (0.72, 0.6), (0.7, 0.85)]), p)],
        "helmet" => vec![(Circle { c: (0.5, 0.58), r: 0.32 }, p), (Rect { c: (0.5, 0.86), w: 0.8, h: 0.24, angle: 0.0 }, [0.0, 0.0, 0.0]), (Rect { c: (0.5, 0.62), w: 0.72, h: 0.07, angle: 0.0 }, dark)],
        "rope" => vec![(Ring { c: (0.5, 0.5), r: 0.3, w: 0.07 }, p), (Ring { c: (0.5, 0.5), r: 0.18, w: 0.07 }, p), (Line { a: (0.78, 0.55), b: (0.9, 0.85), w: 0.06 }, p)],
        "blade" => vec![(Poly(&[(0.15, 0.7), (0.75, 0.2), (0.88, 0.25), (0.3, 0.8)]), p), (Line { a: (0.2, 0.72), b: (0.78, 0.23), w: 0.02 }, light)],
        "plan" => vec![
            (Rect { c: (0.5, 0.5), w: 0.7, h: 0.6, angle: 0.0 }, p),
            (Line { a: (0.25, 0.4), b: (0.75, 0.4), w: 0.02 }, s),
            (Line { a: (0.25, 0.55), b: (0.75, 0.55), w: 0.02 }, s),
            (Line { a: (0.4, 0.25), b: (0.4, 0.75), w: 0.02 }, s),
            (Rect { c: (0.62, 0.62), w: 0.18, h: 0.14, angle: 0.0 }, s),
        ],
        "hammer" => vec![(Line { a: (0.3, 0.88), b: (0.52, 0.3), w: 0.07 }, p), (Rect { c: (0.55, 0.25), w: 0.44, h: 0.16, angle: 0.36 }, s)],
        "door" => vec![(Rect { c: (0.5, 0.52), w: 0.46, h: 0.74, angle: 0.0 }, p), (Rect { c: (0.5, 0.35), w: 0.32, h: 0.22, angle: 0.0 }, dark), (Rect { c: (0.5, 0.68), w: 0.32, h: 0.24, angle: 0.0 }, dark), (Circle { c: (0.66, 0.54), r: 0.035 }, light)],
        "box" => vec![
            (Rect { c: (0.5, 0.58), w: 0.7, h: 0.5, angle: 0.0 }, p),
            (Line { a: (0.15, 0.45), b: (0.85, 0.45), w: 0.03 }, dark),
            (Line { a: (0.15, 0.7), b: (0.85, 0.7), w: 0.03 }, dark),
            (Rect { c: (0.5, 0.33), w: 0.74, h: 0.08, angle: 0.0 }, s),
        ],
        "bench" => vec![(Rect { c: (0.5, 0.38), w: 0.8, h: 0.12, angle: 0.0 }, p), (Rect { c: (0.2, 0.65), w: 0.08, h: 0.45, angle: 0.0 }, p), (Rect { c: (0.8, 0.65), w: 0.08, h: 0.45, angle: 0.0 }, p), (Rect { c: (0.62, 0.27), w: 0.22, h: 0.1, angle: 0.0 }, s)],
        "fire" => vec![(Line { a: (0.18, 0.85), b: (0.82, 0.68), w: 0.09 }, s), (Line { a: (0.18, 0.68), b: (0.82, 0.85), w: 0.09 }, s), (Poly(&[(0.3, 0.7), (0.38, 0.4), (0.5, 0.15), (0.62, 0.4), (0.7, 0.7)]), p), (Poly(&[(0.42, 0.68), (0.5, 0.42), (0.58, 0.68)]), [1.0, 0.9, 0.4])],
        "furnace" => vec![(Poly(&[(0.2, 0.85), (0.22, 0.45), (0.5, 0.18), (0.78, 0.45), (0.8, 0.85)]), p), (Rect { c: (0.5, 0.68), w: 0.26, h: 0.2, angle: 0.0 }, s)],
        "bag" => vec![(Rect { c: (0.5, 0.58), w: 0.74, h: 0.36, angle: 0.0 }, p), (Circle { c: (0.2, 0.58), r: 0.18 }, p), (Line { a: (0.4, 0.4), b: (0.4, 0.76), w: 0.03 }, dark), (Line { a: (0.62, 0.4), b: (0.62, 0.76), w: 0.03 }, dark)],
        _ => vec![(Rect { c: (0.5, 0.5), w: 0.6, h: 0.6, angle: 0.0 }, p)],
    }
}

/// Square dilation of a coverage mask by `r` pixels (separable max filter).
fn dilate(mask: &[bool], n: usize, r: usize) -> Vec<bool> {
    let mut tmp = vec![false; n * n];
    for y in 0..n {
        for x in 0..n {
            let lo = x.saturating_sub(r);
            let hi = (x + r).min(n - 1);
            tmp[y * n + x] = (lo..=hi).any(|xx| mask[y * n + xx]);
        }
    }
    let mut out = vec![false; n * n];
    for y in 0..n {
        let lo = y.saturating_sub(r);
        let hi = (y + r).min(n - 1);
        for x in 0..n {
            out[y * n + x] = (lo..=hi).any(|yy| tmp[yy * n + x]);
        }
    }
    out
}

/// Rasterises a pictogram to RGBA8 (sRGB) pixels: flat layers, then diagonal
/// light shading, dark seams between parts, a dark outline and a soft shadow.
pub fn rasterize(shape: &str, primary: Col, secondary: Col) -> Vec<u8> {
    let layers = pictogram(shape, primary, secondary);
    let n = (ICON_SIZE * SS) as usize;
    // Fit the artwork inside a margin so the outline and shadow are not clipped.
    let margin = 0.06;
    let to_unit = |v: usize| -margin + (v as f32 + 0.5) / n as f32 * (1.0 + 2.0 * margin);
    let mut color = vec![[0.0f32; 3]; n * n];
    let mut layer = vec![u8::MAX; n * n];
    for (li, (prim, col)) in layers.iter().enumerate() {
        let eraser = *col == [0.0, 0.0, 0.0];
        for y in 0..n {
            let fy = to_unit(y);
            for x in 0..n {
                if contains(*prim, to_unit(x), fy) {
                    let i = y * n + x;
                    if eraser {
                        layer[i] = u8::MAX;
                    } else {
                        layer[i] = li as u8;
                        color[i] = *col;
                    }
                }
            }
        }
    }
    let mask: Vec<bool> = layer.iter().map(|l| *l != u8::MAX).collect();
    let outline = dilate(&mask, n, (SS as usize * 3) / 2);
    let shadow_off = SS as usize * 2;
    let mut buf = vec![[0.0f32; 4]; n * n];
    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            if mask[i] {
                // Light from the top-left.
                let k = 1.2 - 0.42 * ((x + y) as f32 / (2 * n) as f32);
                // Seams where two different parts meet.
                let seam = [(1i32, 0i32), (0, 1), (-1, 0), (0, -1)].iter().any(|(dx, dy)| {
                    let (xx, yy) = (x as i32 + dx * 3, y as i32 + dy * 3);
                    xx >= 0 && yy >= 0 && (xx as usize) < n && (yy as usize) < n && {
                        let j = yy as usize * n + xx as usize;
                        mask[j] && layer[j] != layer[i]
                    }
                });
                let k = if seam { k * 0.72 } else { k };
                let c = color[i];
                buf[i] = [(c[0] * k).min(1.0), (c[1] * k).min(1.0), (c[2] * k).min(1.0), 1.0];
            } else if outline[i] {
                buf[i] = [0.07, 0.06, 0.05, 0.95];
            } else if x >= shadow_off && y >= shadow_off && outline[(y - shadow_off) * n + (x - shadow_off)] {
                buf[i] = [0.0, 0.0, 0.0, 0.35];
            }
        }
    }
    // Downsample with a box filter (premultiplied alpha).
    let ss = SS as usize;
    let mut out = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    for y in 0..ICON_SIZE as usize {
        for x in 0..ICON_SIZE as usize {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let p = buf[(y * ss + sy) * n + x * ss + sx];
                    acc[0] += p[0] * p[3];
                    acc[1] += p[1] * p[3];
                    acc[2] += p[2] * p[3];
                    acc[3] += p[3];
                }
            }
            let a = acc[3] / (ss * ss) as f32;
            let inv = if acc[3] > 0.0 { 1.0 / acc[3] } else { 0.0 };
            for channel in &acc[..3] {
                out.push(((channel * inv).clamp(0.0, 1.0) * 255.0) as u8);
            }
            out.push((a * 255.0) as u8);
        }
    }
    out
}

fn build_icons(mut commands: Commands, data: Res<Data>, mut images: ResMut<Assets<Image>>) {
    let started = std::time::Instant::now();
    let mut icons = ItemIcons::default();
    for (id, def) in data.0.items.iter() {
        let p = def.icon.primary;
        let s = def.icon.secondary;
        let pixels = rasterize(&def.icon.shape, [p.0, p.1, p.2], [s.0, s.1, s.2]);
        let image = Image::new(
            Extent3d { width: ICON_SIZE, height: ICON_SIZE, depth_or_array_layers: 1 },
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        icons.0.insert(id, images.add(image));
    }
    info!("Generated {} item icons in {:?}", icons.0.len(), started.elapsed());
    commands.insert_resource(icons);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_icon_shape_is_known_and_draws_pixels() {
        let data = corrosion_items::GameData::builtin();
        for (_, def) in data.items.iter() {
            let known = !matches!(pictogram(&def.icon.shape, [1.0; 3], [1.0; 3]).as_slice(), [(Prim::Rect { w, .. }, _)] if *w == 0.6);
            assert!(known, "item '{}' uses unknown icon shape '{}'", def.id, def.icon.shape);
        }
        let px = rasterize("axe", [0.5, 0.4, 0.3], [0.7, 0.7, 0.7]);
        assert_eq!(px.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        let opaque = px.chunks(4).filter(|p| p[3] > 200).count();
        assert!(opaque > 200, "axe icon is nearly empty ({opaque} px)");
    }
}
