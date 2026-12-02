//! Procedural meshes for building pieces (per kind and tier) and deployables.
//!
//! Pieces are modelled in their slot-local frame: the origin is the slot base
//! (`Slot::local_base`), walls span local X (they are rotated 90° for X edges),
//! and stairs rise along local +Z before their quarter-turn rotation.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::math::Vec3;
use corrosion_gameplay::building::{PieceKind, STOREY, Tier};
use corrosion_gameplay::deployables::{CropKind, DeployableKind};
use corrosion_shared::rng::Pcg32;

use crate::models::{MeshBuilder, Surface};

fn shade(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

/// Axis-aligned box. Wood grain runs along the box's longest side.
pub fn cuboid(m: &mut MeshBuilder, a: Vec3, b: Vec3, color: [f32; 3]) {
    let size = (b - a).abs();
    let prev_grain = m.grain;
    if m.surface == Surface::Wood {
        m.grain = Some(if size.x >= size.y && size.x >= size.z {
            0
        } else if size.y >= size.z {
            1
        } else {
            2
        });
    }
    let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    m.quad(p(a.x, b.y, a.z), p(a.x, b.y, b.z), p(b.x, b.y, b.z), p(b.x, b.y, a.z), shade(color, 1.0));
    m.quad(p(a.x, a.y, a.z), p(b.x, a.y, a.z), p(b.x, a.y, b.z), p(a.x, a.y, b.z), shade(color, 0.6));
    m.quad(p(b.x, a.y, a.z), p(b.x, b.y, a.z), p(b.x, b.y, b.z), p(b.x, a.y, b.z), shade(color, 0.85));
    m.quad(p(a.x, a.y, a.z), p(a.x, a.y, b.z), p(a.x, b.y, b.z), p(a.x, b.y, a.z), shade(color, 0.85));
    m.quad(p(a.x, a.y, b.z), p(b.x, a.y, b.z), p(b.x, b.y, b.z), p(a.x, b.y, b.z), shade(color, 0.92));
    m.quad(p(a.x, a.y, a.z), p(a.x, b.y, a.z), p(b.x, b.y, a.z), p(b.x, a.y, a.z), shade(color, 0.92));
    m.grain = prev_grain;
}

/// Texture surface of a building tier.
pub fn tier_surface(tier: Tier) -> Surface {
    match tier {
        Tier::Twig => Surface::Bark,
        Tier::Wood => Surface::Wood,
        Tier::Stone => Surface::Stone,
        Tier::Metal => Surface::Metal,
    }
}

const TWIG: [f32; 3] = [0.62, 0.52, 0.34];
const WOOD: [f32; 3] = [0.47, 0.38, 0.29];
const STONE: [f32; 3] = [0.56, 0.55, 0.52];
const METAL: [f32; 3] = [0.42, 0.41, 0.4];
const RUST: [f32; 3] = [0.5, 0.27, 0.13];

/// Fills a box with tier-specific detail (sticks, planks, bricks, sheets).
/// `vertical_planks` stacks planks vertically.
pub fn panel(m: &mut MeshBuilder, a: Vec3, b: Vec3, tier: Tier, rng: &mut Pcg32, vertical_planks: bool) {
    m.with_surface(tier_surface(tier), |m| panel_detail(m, a, b, tier, rng, vertical_planks));
}

fn panel_detail(m: &mut MeshBuilder, a: Vec3, b: Vec3, tier: Tier, rng: &mut Pcg32, vertical_planks: bool) {
    let size = b - a;
    match tier {
        Tier::Twig => {
            // Sparse sticks with gaps plus two cross ties.
            let along = if size.x >= size.z { 0 } else { 2 };
            let len = size[along];
            let n = (len / 0.4).ceil().max(2.0) as i32;
            for k in 0..n {
                let t0 = a[along] + len * (k as f32 + 0.2) / n as f32;
                let t1 = t0 + len * 0.45 / n as f32;
                let (mut lo, mut hi) = (a, b);
                lo[along] = t0;
                hi[along] = t1;
                // Thin in depth too.
                let depth_axis = if along == 0 { 2 } else { 0 };
                let mid = (a[depth_axis] + b[depth_axis]) * 0.5;
                if size.y > size[depth_axis] {
                    lo[depth_axis] = mid - 0.04;
                    hi[depth_axis] = mid + 0.04;
                }
                cuboid(m, lo, hi, shade(TWIG, rng.range(0.85, 1.1)));
            }
            if size.y > 0.5 {
                for y in [0.3, 0.75] {
                    let yy = a.y + size.y * y;
                    cuboid(m, Vec3::new(a.x, yy - 0.04, a.z), Vec3::new(b.x, yy + 0.04, b.z), shade(TWIG, 0.8));
                }
            }
        }
        Tier::Wood => {
            // Planks with small gaps.
            let axis = if vertical_planks || size.y > size.x.min(size.z) {
                1
            } else if size.x >= size.z {
                2
            } else {
                0
            };
            let len = size[axis];
            let n = (len / 0.3).round().max(1.0) as i32;
            for k in 0..n {
                let (mut lo, mut hi) = (a, b);
                lo[axis] = a[axis] + len * k as f32 / n as f32 + 0.01;
                hi[axis] = a[axis] + len * (k + 1) as f32 / n as f32 - 0.01;
                cuboid(m, lo, hi, shade(WOOD, rng.range(0.82, 1.12)));
            }
        }
        Tier::Stone => {
            // Staggered bricks.
            let rows = (size.y / 0.5).round().max(1.0) as i32;
            let along = if size.x >= size.z { 0 } else { 2 };
            let len = size[along];
            for r in 0..rows {
                let y0 = a.y + size.y * r as f32 / rows as f32;
                let y1 = a.y + size.y * (r + 1) as f32 / rows as f32;
                let per = (len / 0.75).round().max(1.0) as i32;
                let offset = if r % 2 == 0 { 0.0 } else { 0.5 };
                let mut k = -offset;
                while k < per as f32 {
                    let s0 = (k / per as f32).max(0.0);
                    let s1 = ((k + 1.0) / per as f32).min(1.0);
                    let (mut lo, mut hi) = (a, b);
                    lo[along] = a[along] + len * s0 + 0.015;
                    hi[along] = a[along] + len * s1 - 0.015;
                    lo.y = y0 + 0.015;
                    hi.y = y1 - 0.015;
                    cuboid(m, lo, hi, shade(STONE, rng.range(0.8, 1.1)));
                    k += 1.0;
                }
            }
            // Mortar core behind the bricks.
            let inset = Vec3::new(if along == 0 { 0.02 } else { 0.03 }, 0.02, if along == 2 { 0.02 } else { 0.03 });
            cuboid(m, a + inset, b - inset, [0.35, 0.34, 0.32]);
        }
        Tier::Metal => {
            let along = if size.x >= size.z { 0 } else { 2 };
            let len = size[along];
            let n = (len / 1.0).round().max(1.0) as i32;
            for k in 0..n {
                let (mut lo, mut hi) = (a, b);
                lo[along] = a[along] + len * k as f32 / n as f32 + 0.02;
                hi[along] = a[along] + len * (k + 1) as f32 / n as f32 - 0.02;
                let rusty = rng.chance(0.4);
                let c = if rusty { RUST } else { METAL };
                cuboid(m, lo, hi, shade(c, rng.range(0.85, 1.1)));
            }
            // Seams / rivet strips.
            if size.y > 0.5 {
                for y in [0.1, 0.9] {
                    let yy = a.y + size.y * y;
                    let grow = Vec3::new(if along == 2 { 0.02 } else { 0.0 }, 0.0, if along == 0 { 0.02 } else { 0.0 });
                    cuboid(m, Vec3::new(a.x, yy - 0.05, a.z) - grow, Vec3::new(b.x, yy + 0.05, b.z) + grow, [0.3, 0.3, 0.31]);
                }
            }
        }
    }
}

/// Mesh of a building piece in its slot frame.
pub fn piece_mesh(kind: PieceKind, tier: Tier) -> MeshBuilder {
    let key = format!("piece_{}_{}", piece_key(kind), tier_key(tier));
    blender_model(&key).cloned().unwrap_or_else(|| procedural_piece_mesh(kind, tier))
}

fn procedural_piece_mesh(kind: PieceKind, tier: Tier) -> MeshBuilder {
    let mut m = MeshBuilder { surface: tier_surface(tier), ..Default::default() };
    let mut rng = Pcg32::new(0xB111D ^ ((kind as u64) << 8) ^ tier as u64);
    let h = 1.5;
    let t = 0.1;
    match kind {
        PieceKind::Foundation => {
            // Top slab with tier detail and a solid plinth reaching into the ground.
            panel(&mut m, Vec3::new(-h, -0.3, -h), Vec3::new(h, 0.0, h), tier, &mut rng, false);
            let plinth = match tier {
                Tier::Twig => shade(TWIG, 0.7),
                Tier::Wood => shade(WOOD, 0.7),
                Tier::Stone => shade(STONE, 0.8),
                Tier::Metal => shade(METAL, 0.8),
            };
            cuboid(&mut m, Vec3::new(-h + 0.05, -4.0, -h + 0.05), Vec3::new(h - 0.05, -0.29, h - 0.05), plinth);
        }
        PieceKind::Floor => panel(&mut m, Vec3::new(-h, -0.2, -h), Vec3::new(h, 0.0, h), tier, &mut rng, false),
        PieceKind::Wall => panel(&mut m, Vec3::new(-h, 0.0, -t), Vec3::new(h, STOREY, t), tier, &mut rng, false),
        PieceKind::Doorway => {
            panel(&mut m, Vec3::new(-h, 0.0, -t), Vec3::new(-0.6, STOREY, t), tier, &mut rng, false);
            panel(&mut m, Vec3::new(0.6, 0.0, -t), Vec3::new(h, STOREY, t), tier, &mut rng, false);
            panel(&mut m, Vec3::new(-0.6, 2.2, -t), Vec3::new(0.6, STOREY, t), tier, &mut rng, false);
        }
        PieceKind::Window => {
            panel(&mut m, Vec3::new(-h, 0.0, -t), Vec3::new(h, 1.0, t), tier, &mut rng, false);
            panel(&mut m, Vec3::new(-h, 2.2, -t), Vec3::new(h, STOREY, t), tier, &mut rng, false);
            panel(&mut m, Vec3::new(-h, 1.0, -t), Vec3::new(-0.6, 2.2, t), tier, &mut rng, false);
            panel(&mut m, Vec3::new(0.6, 1.0, -t), Vec3::new(h, 2.2, t), tier, &mut rng, false);
            // Bars across the opening.
            m.surface = Surface::Metal;
            for x in [-0.3, 0.0, 0.3] {
                cuboid(&mut m, Vec3::new(x - 0.025, 1.0, -0.025), Vec3::new(x + 0.025, 2.2, 0.025), [0.3, 0.3, 0.32]);
            }
        }
        PieceKind::Roof => {
            // Gable roof: two sloped panels and two triangular ends.
            let c = match tier {
                Tier::Twig => TWIG,
                Tier::Wood => WOOD,
                Tier::Stone => STONE,
                Tier::Metal => RUST,
            };
            let ridge = 1.5;
            let (l, r) = (-h - 0.15, h + 0.15);
            let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
            for (sgn, k) in [(-1.0f32, 0.95), (1.0, 0.8)] {
                let e = sgn * (h + 0.15);
                // Outer and inner faces.
                m.quad(p(l, 0.0, e), p(r, 0.0, e), p(r, ridge, 0.0), p(l, ridge, 0.0), shade(c, k));
                m.quad(p(l, 0.0, e), p(l, ridge, 0.0), p(r, ridge, 0.0), p(r, 0.0, e), shade(c, k * 0.6));
            }
            for x in [-h, h] {
                m.tri(p(x, 0.0, -h), p(x, 0.0, h), p(x, ridge, 0.0), shade(c, 0.75));
                m.tri(p(x, 0.0, h), p(x, 0.0, -h), p(x, ridge, 0.0), shade(c, 0.75));
            }
            // Ribs for texture.
            for k in 0..5 {
                let x = -h + 0.3 + k as f32 * 0.6;
                cuboid(&mut m, Vec3::new(x - 0.04, ridge - 0.05, -0.05), Vec3::new(x + 0.04, ridge + 0.02, 0.05), shade(c, 0.6));
            }
        }
        PieceKind::Stairs => {
            let steps = 10;
            for s in 0..steps {
                let z0 = -h + 3.0 * s as f32 / steps as f32;
                let y1 = STOREY * (s + 1) as f32 / steps as f32;
                panel(&mut m, Vec3::new(-0.9, y1 - 0.3, z0), Vec3::new(0.9, y1, z0 + 0.3), tier, &mut rng, false);
            }
            // Stringers.
            m.surface = Surface::Wood;
            for x in [-0.95, 0.95] {
                cuboid(&mut m, Vec3::new(x - 0.05, 0.0, -h), Vec3::new(x + 0.05, 0.4, h), shade(WOOD, 0.7));
                cuboid(&mut m, Vec3::new(x - 0.05, 0.0, h - 0.3), Vec3::new(x + 0.05, STOREY, h), shade(WOOD, 0.7));
            }
        }
        PieceKind::Pillar => panel(&mut m, Vec3::new(-0.2, 0.0, -0.2), Vec3::new(0.2, STOREY, 0.2), tier, &mut rng, true),
        PieceKind::HalfWall => {
            panel(&mut m, Vec3::new(-h, 0.0, -t), Vec3::new(h, corrosion_gameplay::building::HALF_WALL_HEIGHT - 0.1, t), tier, &mut rng, false);
            // A cap rail along the top.
            m.with_surface(tier_surface(tier), |m| {
                let c = match tier {
                    Tier::Twig => TWIG,
                    Tier::Wood => WOOD,
                    Tier::Stone => STONE,
                    Tier::Metal => METAL,
                };
                cuboid(m, Vec3::new(-h, corrosion_gameplay::building::HALF_WALL_HEIGHT - 0.1, -t - 0.03), Vec3::new(h, corrosion_gameplay::building::HALF_WALL_HEIGHT, t + 0.03), shade(c, 0.85));
            });
        }
    }
    m
}

/// Mesh of a deployable (base at the origin, facing -Z). `lit` adds glowing parts.
pub fn deployable_mesh(kind: DeployableKind) -> MeshBuilder {
    if kind != DeployableKind::ToolCupboard {
        let key = format!("deployable_{}", kind.item_id());
        if let Some(model) = blender_model(&key) {
            return model.clone();
        }
    }
    procedural_deployable_mesh(kind)
}

fn procedural_deployable_mesh(kind: DeployableKind) -> MeshBuilder {
    let mut m = MeshBuilder { surface: Surface::Wood, ..Default::default() };
    let mut rng = Pcg32::new(0xDE910 ^ kind as u64);
    match kind {
        DeployableKind::StorageBox => {
            panel(&mut m, Vec3::new(-0.5, 0.0, -0.35), Vec3::new(0.5, 0.62, 0.35), Tier::Wood, &mut rng, false);
            cuboid(&mut m, Vec3::new(-0.52, 0.6, -0.37), Vec3::new(0.52, 0.7, 0.37), shade(WOOD, 0.75));
            m.surface = Surface::Metal;
            for x in [-0.45, 0.45] {
                cuboid(&mut m, Vec3::new(x - 0.04, 0.0, -0.37), Vec3::new(x + 0.04, 0.7, 0.37), [0.3, 0.3, 0.31]);
            }
        }
        DeployableKind::Workbench => {
            cuboid(&mut m, Vec3::new(-0.9, 0.78, -0.45), Vec3::new(0.9, 0.9, 0.45), shade(WOOD, 1.05));
            for (x, z) in [(-0.8, -0.35), (0.8, -0.35), (-0.8, 0.35), (0.8, 0.35)] {
                cuboid(&mut m, Vec3::new(x - 0.06, 0.0, z - 0.06), Vec3::new(x + 0.06, 0.78, z + 0.06), shade(WOOD, 0.8));
            }
            cuboid(&mut m, Vec3::new(-0.8, 0.25, -0.38), Vec3::new(0.8, 0.3, 0.38), shade(WOOD, 0.7));
            // A vice and a saw blade.
            m.surface = Surface::Metal;
            cuboid(&mut m, Vec3::new(0.5, 0.9, -0.2), Vec3::new(0.7, 1.05, 0.0), [0.32, 0.32, 0.34]);
            cuboid(&mut m, Vec3::new(-0.6, 0.9, 0.05), Vec3::new(-0.1, 0.91, 0.25), [0.6, 0.6, 0.62]);
        }
        DeployableKind::Campfire => {
            m.surface = Surface::Stone;
            for k in 0..8 {
                let a = k as f32 / 8.0 * std::f32::consts::TAU;
                m.blob(Vec3::new(a.cos() * 0.42, 0.06, a.sin() * 0.42), Vec3::splat(0.12), false, 0.25, [0.45, 0.44, 0.42], &mut rng, |_, _| None);
            }
            m.surface = Surface::Bark;
            for k in 0..4 {
                let a = k as f32 / 4.0 * std::f32::consts::TAU + 0.4;
                let dir = Vec3::new(a.cos(), 0.0, a.sin());
                m.cylinder(dir * 0.3, Vec3::Y * 0.35 - dir * 0.05, 0.05, 0.04, 5, shade(WOOD, 0.6), &mut rng, true);
            }
        }
        DeployableKind::Furnace => {
            m.surface = Surface::Stone;
            m.blob(Vec3::new(0.0, 0.7, 0.0), Vec3::new(0.6, 0.85, 0.6), true, 0.08, [0.48, 0.46, 0.43], &mut rng, |_, _| None);
            cuboid(&mut m, Vec3::new(-0.65, 0.0, -0.65), Vec3::new(0.65, 0.2, 0.65), [0.4, 0.39, 0.37]);
            m.cylinder(Vec3::Y * 1.4, Vec3::Y * 1.8, 0.14, 0.12, 6, [0.36, 0.35, 0.34], &mut rng, false);
            // Firebox opening (dark).
            m.surface = Surface::Plain;
            cuboid(&mut m, Vec3::new(-0.22, 0.25, -0.62), Vec3::new(0.22, 0.6, -0.5), [0.08, 0.05, 0.04]);
        }
        DeployableKind::SleepingBag => {
            m.surface = Surface::Cloth;
            cuboid(&mut m, Vec3::new(-0.38, 0.0, -0.95), Vec3::new(0.38, 0.12, 0.95), [0.3, 0.4, 0.27]);
            cuboid(&mut m, Vec3::new(-0.38, 0.0, 0.62), Vec3::new(0.38, 0.2, 0.95), [0.35, 0.46, 0.31]);
        }
        DeployableKind::LootBag => {
            m.surface = Surface::Cloth;
            m.blob(Vec3::new(0.0, 0.2, 0.0), Vec3::new(0.35, 0.22, 0.3), true, 0.15, [0.38, 0.3, 0.22], &mut rng, |_, _| None);
            m.cylinder(Vec3::Y * 0.38, Vec3::Y * 0.5, 0.08, 0.04, 5, [0.3, 0.24, 0.18], &mut rng, true);
        }
        DeployableKind::RainBarrel => {
            // Staved wooden barrel with two iron hoops and a dark open top.
            m.surface = Surface::Wood;
            m.grain = Some(1);
            m.cylinder(Vec3::ZERO, Vec3::Y * 1.0, 0.36, 0.4, 12, shade(WOOD, 0.9), &mut rng, false);
            m.grain = None;
            m.surface = Surface::Metal;
            for y in [0.2, 0.8] {
                m.cylinder(Vec3::Y * y, Vec3::Y * (y + 0.06), 0.385, 0.39, 12, [0.3, 0.3, 0.31], &mut rng, false);
            }
            m.surface = Surface::Plain;
            m.cylinder(Vec3::Y * 0.92, Vec3::Y * 0.93, 0.37, 0.37, 12, [0.05, 0.09, 0.11], &mut rng, true);
        }
        DeployableKind::LargeBox => {
            panel(&mut m, Vec3::new(-0.8, 0.0, -0.45), Vec3::new(0.8, 0.82, 0.45), Tier::Wood, &mut rng, false);
            cuboid(&mut m, Vec3::new(-0.82, 0.8, -0.47), Vec3::new(0.82, 0.92, 0.47), shade(WOOD, 0.75));
            m.surface = Surface::Metal;
            for x in [-0.72, 0.0, 0.72] {
                cuboid(&mut m, Vec3::new(x - 0.05, 0.0, -0.47), Vec3::new(x + 0.05, 0.92, 0.47), [0.3, 0.3, 0.31]);
            }
        }
        DeployableKind::PlanterBox => {
            m.surface = Surface::Wood;
            for x in [-0.78, 0.78] {
                for z in [-0.46, 0.46] {
                    cuboid(&mut m, Vec3::new(x - 0.06, 0.0, z - 0.06), Vec3::new(x + 0.06, 0.34, z + 0.06), shade(WOOD, 0.72));
                }
            }
            cuboid(&mut m, Vec3::new(-0.9, 0.08, -0.6), Vec3::new(0.9, 0.4, 0.6), shade(WOOD, 0.8));
            m.surface = Surface::Plain;
            cuboid(&mut m, Vec3::new(-0.76, 0.36, -0.46), Vec3::new(0.76, 0.405, 0.46), [0.19, 0.13, 0.075]);
        }
        DeployableKind::ToolCupboard => {
            return tool_cupboard_mesh();
        }
        DeployableKind::ResearchTable => {
            // A metal-topped desk with a lamp and scattered parts.
            m.surface = Surface::Metal;
            cuboid(&mut m, Vec3::new(-0.8, 0.8, -0.45), Vec3::new(0.8, 0.9, 0.45), [0.4, 0.41, 0.43]);
            m.surface = Surface::Wood;
            for (x, z) in [(-0.72, -0.37), (0.72, -0.37), (-0.72, 0.37), (0.72, 0.37)] {
                cuboid(&mut m, Vec3::new(x - 0.05, 0.0, z - 0.05), Vec3::new(x + 0.05, 0.8, z + 0.05), shade(WOOD, 0.75));
            }
            cuboid(&mut m, Vec3::new(-0.75, 0.3, -0.4), Vec3::new(0.75, 0.34, 0.4), shade(WOOD, 0.7));
            m.surface = Surface::Metal;
            m.cylinder(Vec3::new(0.55, 0.9, 0.25), Vec3::new(0.45, 1.35, 0.15), 0.02, 0.02, 5, [0.3, 0.3, 0.32], &mut rng, false);
            m.cylinder(Vec3::new(0.45, 1.35, 0.15), Vec3::new(0.3, 1.28, 0.0), 0.06, 0.1, 6, [0.55, 0.45, 0.2], &mut rng, true);
            cuboid(&mut m, Vec3::new(-0.5, 0.9, -0.2), Vec3::new(-0.1, 0.95, 0.15), [0.5, 0.36, 0.24]);
            cuboid(&mut m, Vec3::new(0.0, 0.9, -0.3), Vec3::new(0.2, 1.0, -0.15), [0.32, 0.33, 0.34]);
        }
        DeployableKind::LootCrate => {
            // A battered military crate: olive-painted planks, metal corners and bands.
            let olive = [0.33, 0.36, 0.24];
            panel(&mut m, Vec3::new(-0.55, 0.0, -0.4), Vec3::new(0.55, 0.72, 0.4), Tier::Wood, &mut rng, false);
            m.surface = Surface::Wood;
            cuboid(&mut m, Vec3::new(-0.57, 0.7, -0.42), Vec3::new(0.57, 0.8, 0.42), olive);
            m.surface = Surface::Metal;
            for x in [-0.52, 0.52] {
                cuboid(&mut m, Vec3::new(x - 0.05, 0.0, -0.43), Vec3::new(x + 0.05, 0.82, 0.43), [0.34, 0.33, 0.32]);
            }
            cuboid(&mut m, Vec3::new(-0.12, 0.35, -0.44), Vec3::new(0.12, 0.5, -0.4), [0.55, 0.5, 0.4]);
        }
        DeployableKind::WoodenDoor | DeployableKind::MetalDoor => {
            let tier = if kind == DeployableKind::WoodenDoor { Tier::Wood } else { Tier::Metal };
            // Hinged at local x = -0.6.
            panel(&mut m, Vec3::new(-0.6, 0.0, -0.05), Vec3::new(0.6, 2.2, 0.05), tier, &mut rng, true);
            m.surface = Surface::Metal;
            cuboid(&mut m, Vec3::new(0.38, 1.0, -0.1), Vec3::new(0.46, 1.1, 0.1), [0.2, 0.2, 0.22]);
        }
    }
    m
}

const TOOL_CUPBOARD_OBJ: &str = include_str!("../../../assets/models/tool_cupboard.obj");

fn tool_cupboard_mesh() -> MeshBuilder {
    parse_tool_cupboard_obj(TOOL_CUPBOARD_OBJ).unwrap_or_else(|err| panic!("invalid Blender tool cupboard OBJ: {err}"))
}

fn parse_tool_cupboard_obj(source: &str) -> Result<MeshBuilder, String> {
    let mut positions = Vec::new();
    let mut mesh = MeshBuilder::default();
    let mut color = [0.38, 0.25, 0.15];

    for (line_index, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("o ") {
            continue;
        }
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => {
                let values: Result<Vec<f32>, _> = fields.map(str::parse).collect();
                let values = values.map_err(|_| format!("line {} has an invalid vertex", line_index + 1))?;
                if values.len() != 3 || values.iter().any(|v| !v.is_finite()) {
                    return Err(format!("line {} must have three finite vertex coordinates", line_index + 1));
                }
                positions.push(Vec3::new(values[0], values[1], values[2]));
            }
            Some("usemtl") => {
                let name = fields.next().ok_or_else(|| format!("line {} has no material name", line_index + 1))?;
                let (surface, material_color) = cupboard_material(name).ok_or_else(|| format!("line {} uses unknown material {name}", line_index + 1))?;
                mesh.surface = surface;
                color = material_color;
            }
            Some("f") => {
                let face: Result<Vec<usize>, ()> = fields
                    .map(|field| {
                        let index = field.split('/').next().unwrap_or_default().parse::<usize>().map_err(|_| ())?;
                        index.checked_sub(1).ok_or(())
                    })
                    .collect();
                let face = face.map_err(|_| format!("line {} has an invalid face index", line_index + 1))?;
                if face.len() < 3 || face.iter().any(|index| *index >= positions.len()) {
                    return Err(format!("line {} references an invalid face", line_index + 1));
                }
                for i in 1..face.len() - 1 {
                    mesh.tri(positions[face[0]], positions[face[i]], positions[face[i + 1]], color);
                }
            }
            Some("mtllib" | "vt" | "vn" | "s" | "g") | None => {}
            Some(_) => {}
        }
    }

    if mesh.indices.is_empty() {
        return Err("the file contains no triangles".into());
    }
    Ok(mesh)
}

fn cupboard_material(name: &str) -> Option<(Surface, [f32; 3])> {
    Some(match name {
        "wood" => (Surface::Wood, [0.38, 0.25, 0.15]),
        "wood_light" => (Surface::Wood, [0.57, 0.38, 0.22]),
        "wood_dark" => (Surface::Wood, [0.20, 0.12, 0.07]),
        "iron" => (Surface::Metal, [0.25, 0.27, 0.28]),
        "rust" => (Surface::Metal, [0.45, 0.18, 0.08]),
        "brass" => (Surface::Metal, [0.58, 0.39, 0.13]),
        "leather" => (Surface::Hide, [0.27, 0.16, 0.09]),
        "plain" => (Surface::Plain, [0.045, 0.035, 0.028]),
        _ => return None,
    })
}

/// Low-poly crop meshes for each replicated species and growth stage.
pub fn crop_mesh(kind: CropKind, stage: u8) -> MeshBuilder {
    let kind_seed = match kind {
        CropKind::RedBerry => 0,
        CropKind::Mushroom => 1,
        CropKind::Hemp => 2,
    };
    let mut m = MeshBuilder { surface: Surface::Foliage, ..Default::default() };
    let mut rng = Pcg32::new(0x0BE2_21E5 ^ kind_seed ^ stage as u64);
    let stage = stage.min(3);
    for (x, z) in [(-0.48, -0.22), (-0.08, 0.18), (0.38, -0.12)] {
        let base = Vec3::new(x, 0.0, z);
        match kind {
            CropKind::RedBerry => {
                let top = base + Vec3::Y * (0.16 + stage as f32 * 0.14);
                m.surface = Surface::Plain;
                m.cylinder(base, top, 0.025, 0.018, 5, [0.25, 0.4, 0.12], &mut rng, false);
                m.surface = Surface::Foliage;
                let leaf_size = 0.1 + stage as f32 * 0.025;
                m.blob(top, Vec3::new(leaf_size * 1.4, leaf_size, leaf_size * 1.2), false, 0.12, [0.22, 0.43, 0.12], &mut rng, |_, _| None);
                if stage >= 3 {
                    m.surface = Surface::Plain;
                    for fruit in 0..4 {
                        let angle = fruit as f32 * std::f32::consts::FRAC_PI_2;
                        let radial = Vec3::new(angle.cos(), -0.12, angle.sin()).normalize();
                        let position = top + radial * (leaf_size * 1.35);
                        m.blob(position, Vec3::splat(0.065), false, 0.08, [0.85, 0.035, 0.075], &mut rng, |_, _| None);
                    }
                }
            }
            CropKind::Mushroom => {
                let stem_height = 0.07 + stage as f32 * 0.09;
                let top = base + Vec3::Y * stem_height;
                m.surface = Surface::Plain;
                m.cylinder(base, top, 0.025, 0.03, 5, [0.78, 0.73, 0.61], &mut rng, false);
                let cap_radius = 0.055 + stage as f32 * 0.03;
                m.blob(
                    top + Vec3::Y * (cap_radius * 0.35),
                    Vec3::new(cap_radius, cap_radius * 0.5, cap_radius),
                    false,
                    0.1,
                    [0.55, 0.32, 0.16],
                    &mut rng,
                    |_, _| None,
                );
            }
            CropKind::Hemp => {
                let stem_height = 0.18 + stage as f32 * 0.16;
                let top = base + Vec3::Y * stem_height;
                m.surface = Surface::Plain;
                m.cylinder(base, top, 0.025, 0.02, 5, [0.26, 0.38, 0.13], &mut rng, false);
                m.surface = Surface::Foliage;
                let leaf_length = 0.09 + stage as f32 * 0.025;
                for leaf in 0..5 {
                    let angle = leaf as f32 * std::f32::consts::TAU / 5.0;
                    let direction = Vec3::new(angle.cos(), 0.15, angle.sin()).normalize();
                    let anchor = base + Vec3::Y * (stem_height * (0.25 + leaf as f32 * 0.13));
                    m.blob(
                        anchor + direction * leaf_length * 0.55,
                        Vec3::new(leaf_length, 0.035, leaf_length * 0.24),
                        false,
                        0.08,
                        [0.28, 0.48, 0.16],
                        &mut rng,
                        |_, _| None,
                    );
                }
            }
        }
    }
    m
}

const STRUCTURE_MODELS: &str = include_str!("../../../assets/models/structures.obj");
static STRUCTURE_CATALOG: OnceLock<HashMap<String, MeshBuilder>> = OnceLock::new();

fn blender_model(name: &str) -> Option<&'static MeshBuilder> {
    STRUCTURE_CATALOG
        .get_or_init(|| parse_structure_catalog(STRUCTURE_MODELS).unwrap_or_else(|error| panic!("invalid Blender structure catalog: {error}")))
        .get(name)
}

fn piece_key(kind: PieceKind) -> &'static str {
    match kind {
        PieceKind::Foundation => "foundation",
        PieceKind::Floor => "floor",
        PieceKind::Wall => "wall",
        PieceKind::Doorway => "doorway",
        PieceKind::Window => "window",
        PieceKind::Roof => "roof",
        PieceKind::Stairs => "stairs",
        PieceKind::Pillar => "pillar",
        PieceKind::HalfWall => "half_wall",
    }
}

fn tier_key(tier: Tier) -> &'static str {
    match tier {
        Tier::Twig => "twig",
        Tier::Wood => "wood",
        Tier::Stone => "stone",
        Tier::Metal => "metal",
    }
}

fn parse_structure_catalog(source: &str) -> Result<HashMap<String, MeshBuilder>, String> {
    let mut positions = Vec::new();
    let mut models = HashMap::new();
    let mut current: Option<String> = None;
    let mut mesh = MeshBuilder::default();
    let mut color = [0.5, 0.4, 0.3];

    for (line_index, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("o") => {
                finish_structure_model(&mut models, current.take(), std::mem::take(&mut mesh), line_index)?;
                current = Some(fields.next().ok_or_else(|| format!("line {} has no object name", line_index + 1))?.to_owned());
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
                let (surface, tint) = blender_material(name).ok_or_else(|| format!("line {} uses unknown material {name}", line_index + 1))?;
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
    finish_structure_model(&mut models, current, mesh, source.lines().count())?;
    if models.is_empty() {
        return Err("the file contains no structure models".into());
    }
    Ok(models)
}

fn finish_structure_model(
    models: &mut HashMap<String, MeshBuilder>,
    name: Option<String>,
    mesh: MeshBuilder,
    line_index: usize,
) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    if mesh.indices.is_empty() {
        return Err(format!("model {name} has no triangles near line {}", line_index + 1));
    }
    if models.insert(name.clone(), mesh).is_some() {
        return Err(format!("duplicate model {name}"));
    }
    Ok(())
}

fn blender_material(name: &str) -> Option<(Surface, [f32; 3])> {
    let tags = [
        ("wood_light", Surface::Wood),
        ("wood_dark", Surface::Wood),
        ("foliage", Surface::Foliage),
        ("metal", Surface::Metal),
        ("brass", Surface::Metal),
        ("rust", Surface::Metal),
        ("stone", Surface::Stone),
        ("cloth", Surface::Cloth),
        ("leather", Surface::Hide),
        ("hide", Surface::Hide),
        ("bone", Surface::Hide),
        ("paper", Surface::Plain),
        ("plain", Surface::Plain),
        ("wood", Surface::Wood),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blender_structure_catalog_covers_every_building_tier_and_deployable() {
        let models = parse_structure_catalog(STRUCTURE_MODELS).expect("Blender structure OBJ parses");
        assert_eq!(models.len(), 49);
        for kind in PieceKind::ALL {
            for tier in Tier::ALL {
                let key = format!("piece_{}_{}", piece_key(kind), tier_key(tier));
                let mesh = models.get(&key).unwrap_or_else(|| panic!("missing Blender model {key}"));
                assert!(mesh.vertex_count() >= 3, "{key} is empty");
                assert_eq!(mesh.positions.len(), mesh.normals.len(), "{key} normals");
                assert_eq!(mesh.positions.len(), mesh.colors.len(), "{key} colors");
                assert_eq!(mesh.positions.len(), mesh.uvs.len(), "{key} UVs");
                assert_eq!(mesh.positions.len(), mesh.surfaces.len(), "{key} surfaces");
                assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()), "{key} has a non-finite vertex");
                assert!(mesh.indices.iter().all(|&index| (index as usize) < mesh.vertex_count()), "{key} has an invalid index");
            }
        }
        for kind in DeployableKind::ALL {
            if kind == DeployableKind::ToolCupboard {
                continue;
            }
            let key = format!("deployable_{}", kind.item_id());
            assert!(models.contains_key(&key), "missing Blender model {key}");
        }
    }

    #[test]
    fn structure_catalog_parser_rejects_bad_materials_and_indices() {
        assert!(parse_structure_catalog("o piece_wall_wood\nv 0 0 0\nusemtl mystery_123456\nf 1 1 1\n").is_err());
        assert!(parse_structure_catalog("o piece_wall_wood\nv 0 0 0\nusemtl stone_888888\nf 0 1 1\n").is_err());
    }

    #[test]
    fn every_piece_and_tier_has_geometry() {
        for kind in PieceKind::ALL {
            for tier in Tier::ALL {
                let m = piece_mesh(kind, tier);
                assert!(m.vertex_count() > 0, "{kind:?} {tier:?}");
                assert!(m.vertex_count() < 20_000, "{kind:?} {tier:?} too heavy");
            }
        }
        for kind in DeployableKind::ALL {
            assert!(deployable_mesh(kind).vertex_count() > 0, "{kind:?}");
        }
        for kind in CropKind::ALL {
            for stage in 0..=3 {
                assert!(crop_mesh(kind, stage).vertex_count() > 0, "{kind:?} crop stage {stage}");
            }
        }
        assert!(crop_mesh(CropKind::RedBerry, 3).vertex_count() > crop_mesh(CropKind::RedBerry, 2).vertex_count(), "ripe crops need visible fruit geometry");
        assert_ne!(crop_mesh(CropKind::RedBerry, 1).positions, crop_mesh(CropKind::Mushroom, 1).positions);
        assert_ne!(crop_mesh(CropKind::Hemp, 1).positions, crop_mesh(CropKind::Mushroom, 1).positions);
    }

    #[test]
    fn blender_tool_cupboard_obj_keeps_detail_and_surface_assignments() {
        let mesh = tool_cupboard_mesh();
        assert!(mesh.vertex_count() > 10_000);
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.positions.len(), mesh.colors.len());
        assert_eq!(mesh.positions.len(), mesh.uvs.len());
        assert_eq!(mesh.positions.len(), mesh.surfaces.len());
        assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()));
        assert!(mesh.indices.iter().all(|&index| (index as usize) < mesh.vertex_count()));
        for surface in [Surface::Wood, Surface::Metal, Surface::Hide, Surface::Plain] {
            assert!(mesh.surfaces.iter().any(|value| value[0] == surface as u8 as f32), "missing {surface:?} surface");
        }

        let min = mesh.positions.iter().fold(Vec3::splat(f32::INFINITY), |acc, p| acc.min(Vec3::from_array(*p)));
        let max = mesh.positions.iter().fold(Vec3::splat(f32::NEG_INFINITY), |acc, p| acc.max(Vec3::from_array(*p)));
        assert!(min.x < -0.48 && max.x > 0.48, "cupboard width: {min:?}..{max:?}");
        assert!(min.y >= 0.0 && max.y > 1.8 && max.y < 2.0, "cupboard height: {min:?}..{max:?}");
        assert!(min.z < -0.3 && max.z > 0.3, "cupboard depth: {min:?}..{max:?}");
    }

    #[test]
    fn blender_obj_parser_rejects_unknown_materials_and_zero_indices() {
        assert!(parse_tool_cupboard_obj("v 0 0 0\nusemtl mystery\nf 1 1 1\n").is_err());
        assert!(parse_tool_cupboard_obj("v 0 0 0\nusemtl wood\nf 0 1 1\n").is_err());
    }
}
