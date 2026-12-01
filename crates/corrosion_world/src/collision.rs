//! Lightweight collision primitives shared by the client and server.
//!
//! CORROSION does not need a general rigid-body engine for its core loop:
//! terrain is an analytic heightfield, vegetation and rocks are cylinders and
//! spheres, and building pieces are boxes and ramps. Characters are vertical
//! cylinders resolved against these shapes. This keeps the server cheap and
//! deterministic, and the exact same code runs for client prediction.

use corrosion_shared::Vec3;
use serde::{Deserialize, Serialize};

/// A static collision shape in world space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// Vertical cylinder; `base` is the centre of its bottom face.
    Cylinder { base: Vec3, radius: f32, height: f32 },
    Sphere { center: Vec3, radius: f32 },
    /// Box rotated about the Y axis by `yaw` radians.
    Box { center: Vec3, half: Vec3, yaw: f32 },
    /// Box-shaped wedge whose top surface rises from local -Z to local +Z
    /// (used for stairs and ramps).
    Ramp { center: Vec3, half: Vec3, yaw: f32 },
}

impl Shape {
    /// The point of the shape closest to `p` (`p` itself when inside).
    /// Ramps are treated as their bounding box.
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        match *self {
            Shape::Sphere { center, radius } => {
                let d = p - center;
                if d.length() <= radius { p } else { center + d.normalize() * radius }
            }
            Shape::Cylinder { base, radius, height } => {
                let flat = Vec3::new(p.x - base.x, 0.0, p.z - base.z);
                let flat = if flat.length() > radius { flat.normalize() * radius } else { flat };
                Vec3::new(base.x + flat.x, p.y.clamp(base.y, base.y + height), base.z + flat.z)
            }
            Shape::Box { center, half, yaw } | Shape::Ramp { center, half, yaw } => {
                let l = rotate_y(p - center, -yaw).clamp(-half, half);
                center + rotate_y(l, yaw)
            }
        }
    }

    /// Distance from `p` to the closest point of the shape (0 inside it).
    pub fn distance_to(&self, p: Vec3) -> f32 {
        p.distance(self.closest_point(p))
    }

    /// Conservative world-space bounding box.
    pub fn aabb(&self) -> (Vec3, Vec3) {
        match *self {
            Shape::Cylinder { base, radius, height } => (
                base - Vec3::new(radius, 0.0, radius),
                base + Vec3::new(radius, height, radius),
            ),
            Shape::Sphere { center, radius } => (center - Vec3::splat(radius), center + Vec3::splat(radius)),
            Shape::Box { center, half, .. } | Shape::Ramp { center, half, .. } => {
                let r = (half.x * half.x + half.z * half.z).sqrt();
                (center - Vec3::new(r, half.y, r), center + Vec3::new(r, half.y, r))
            }
        }
    }
}

/// Anything the character controller and ray casts can collide with.
pub trait CollisionWorld {
    /// Height of the walkable terrain surface.
    fn ground_height(&self, x: f32, z: f32) -> f32;

    /// Appends every shape whose bounds may overlap `[min, max]`.
    fn collect_shapes(&self, min: Vec3, max: Vec3, out: &mut Vec<Shape>);

    fn ground_normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        let hl = self.ground_height(x - e, z);
        let hr = self.ground_height(x + e, z);
        let hd = self.ground_height(x, z - e);
        let hu = self.ground_height(x, z + e);
        Vec3::new(hl - hr, 2.0 * e, hd - hu).normalize()
    }
}

/// How a vertical cylinder must move to stop overlapping a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub push: Vec3,
    /// Unit surface normal at the contact.
    pub normal: Vec3,
}

#[inline]
fn rotate_y(v: Vec3, yaw: f32) -> Vec3 {
    let (s, c) = (yaw.sin(), yaw.cos());
    Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c)
}

/// Resolves a character cylinder (`feet` = bottom centre) against a shape.
///
/// `step` is the maximum height the character may be lifted onto a shape;
/// `falling` biases resolution towards landing on top of things.
pub fn cylinder_vs_shape(feet: Vec3, r: f32, h: f32, step: f32, falling: bool, shape: &Shape) -> Option<Contact> {
    match *shape {
        Shape::Cylinder { base, radius, height } => {
            let top = base.y + height;
            if feet.y >= top || feet.y + h <= base.y {
                return None;
            }
            let d = Vec3::new(feet.x - base.x, 0.0, feet.z - base.z);
            let dist = d.length();
            if dist >= r + radius {
                return None;
            }
            let up = top - feet.y;
            if up <= step || (falling && up < h * 0.35) {
                return Some(Contact { push: Vec3::Y * up, normal: Vec3::Y });
            }
            let dir = if dist > 1e-5 { d / dist } else { Vec3::X };
            Some(Contact { push: dir * (r + radius - dist), normal: dir })
        }
        Shape::Sphere { center, radius } => {
            let d = Vec3::new(feet.x - center.x, 0.0, feet.z - center.z);
            let dist = d.length();
            if dist >= r + radius || feet.y >= center.y + radius || feet.y + h <= center.y - radius {
                return None;
            }
            // Highest point of the sphere under the character's footprint.
            let near = (dist - r).max(0.0);
            let top = center.y + (radius * radius - near * near).max(0.0).sqrt();
            let up = top - feet.y;
            if up > 0.0 && (up <= step || (falling && up < h * 0.35)) {
                let n = Vec3::new(feet.x - center.x, top - center.y, feet.z - center.z).normalize_or(Vec3::Y);
                return Some(Contact { push: Vec3::Y * up, normal: n });
            }
            // Horizontal radius of the sphere at the closest height in the character's span.
            let yc = center.y.clamp(feet.y, feet.y + h);
            let dy = yc - center.y;
            let r_eff = (radius * radius - dy * dy).max(0.0).sqrt();
            if dist >= r + r_eff {
                return None;
            }
            let dir = if dist > 1e-5 { d / dist } else { Vec3::X };
            Some(Contact { push: dir * (r + r_eff - dist), normal: dir })
        }
        Shape::Box { center, half, yaw } => {
            let l = rotate_y(feet - center, -yaw);
            box_local_contact(l, r, h, step, falling, half, half.y).map(|c| Contact {
                push: rotate_y(c.push, yaw),
                normal: rotate_y(c.normal, yaw),
            })
        }
        Shape::Ramp { center, half, yaw } => {
            let l = rotate_y(feet - center, -yaw);
            // Surface height (local) under the footprint's highest point.
            let t = ((l.z + r * 0.5 + half.z) / (2.0 * half.z)).clamp(0.0, 1.0);
            let top = -half.y + t * 2.0 * half.y;
            let slope_n = Vec3::new(0.0, 2.0 * half.z, -2.0 * half.y).normalize();
            box_local_contact(l, r, h, step.max(0.6), falling, half, top).map(|mut c| {
                if c.normal == Vec3::Y {
                    c.normal = slope_n;
                }
                Contact {
                    push: rotate_y(c.push, yaw),
                    normal: rotate_y(c.normal, yaw),
                }
            })
        }
    }
}

/// Character vs axis-aligned box in the box's local frame. `top` is the local
/// height of the walkable surface at the character's position.
fn box_local_contact(l: Vec3, r: f32, h: f32, step: f32, falling: bool, half: Vec3, top: f32) -> Option<Contact> {
    if l.y >= top || l.y + h <= -half.y {
        return None;
    }
    let cx = l.x.clamp(-half.x, half.x);
    let cz = l.z.clamp(-half.z, half.z);
    let dx = l.x - cx;
    let dz = l.z - cz;
    let dist2 = dx * dx + dz * dz;
    if dist2 >= r * r {
        return None;
    }
    let up = top - l.y;
    if up <= step || (falling && up < h * 0.35) {
        return Some(Contact { push: Vec3::Y * up, normal: Vec3::Y });
    }
    // Ceiling: the head poked into the bottom of the box.
    let down = l.y + h + half.y;
    let (horiz_push, horiz_n) = if dist2 > 1e-10 {
        let dist = dist2.sqrt();
        let n = Vec3::new(dx / dist, 0.0, dz / dist);
        (n * (r - dist), n)
    } else {
        // Centre is inside the footprint: leave through the nearest side.
        let cands = [
            (half.x - l.x + r, Vec3::X),
            (l.x + half.x + r, -Vec3::X),
            (half.z - l.z + r, Vec3::Z),
            (l.z + half.z + r, -Vec3::Z),
        ];
        let (amount, n) = cands
            .into_iter()
            .fold((f32::MAX, Vec3::X), |best, c| if c.0 < best.0 { c } else { best });
        (n * amount, n)
    };
    if !falling && down < 0.4 && down < horiz_push.length() {
        return Some(Contact { push: -Vec3::Y * down, normal: -Vec3::Y });
    }
    Some(Contact { push: horiz_push, normal: horiz_n })
}

/// Result of a ray cast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Ray vs shape. `dir` must be normalised.
pub fn ray_shape(origin: Vec3, dir: Vec3, max: f32, shape: &Shape) -> Option<RayHit> {
    match *shape {
        Shape::Sphere { center, radius } => {
            let oc = origin - center;
            let b = oc.dot(dir);
            let c = oc.length_squared() - radius * radius;
            let disc = b * b - c;
            if disc < 0.0 {
                return None;
            }
            let t = -b - disc.sqrt();
            let t = if t < 0.0 { -b + disc.sqrt() } else { t };
            if t < 0.0 || t > max {
                return None;
            }
            let p = origin + dir * t;
            Some(RayHit { distance: t, point: p, normal: (p - center).normalize_or(Vec3::Y) })
        }
        Shape::Cylinder { base, radius, height } => {
            // Infinite vertical cylinder in XZ, then clip to [base.y, base.y + height].
            let ox = origin.x - base.x;
            let oz = origin.z - base.z;
            let a = dir.x * dir.x + dir.z * dir.z;
            let mut best: Option<RayHit> = None;
            if a > 1e-8 {
                let b = ox * dir.x + oz * dir.z;
                let c = ox * ox + oz * oz - radius * radius;
                let disc = b * b - a * c;
                if disc >= 0.0 {
                    let t = (-b - disc.sqrt()) / a;
                    if t >= 0.0 && t <= max {
                        let p = origin + dir * t;
                        if p.y >= base.y && p.y <= base.y + height {
                            let n = Vec3::new(p.x - base.x, 0.0, p.z - base.z).normalize_or(Vec3::X);
                            best = Some(RayHit { distance: t, point: p, normal: n });
                        }
                    }
                }
            }
            // Top cap.
            if dir.y.abs() > 1e-6 {
                let t = (base.y + height - origin.y) / dir.y;
                if t >= 0.0 && t <= max && best.is_none_or(|b| t < b.distance) {
                    let p = origin + dir * t;
                    if (p.x - base.x).powi(2) + (p.z - base.z).powi(2) <= radius * radius {
                        best = Some(RayHit { distance: t, point: p, normal: Vec3::Y });
                    }
                }
            }
            best
        }
        Shape::Box { center, half, yaw } | Shape::Ramp { center, half, yaw } => {
            let o = rotate_y(origin - center, -yaw);
            let d = rotate_y(dir, -yaw);
            let mut tmin = 0.0f32;
            let mut tmax = max;
            let mut n_local = Vec3::ZERO;
            for axis in 0..3 {
                let (oa, da, ha) = (o[axis], d[axis], half[axis]);
                if da.abs() < 1e-8 {
                    if oa < -ha || oa > ha {
                        return None;
                    }
                    continue;
                }
                let inv = 1.0 / da;
                let mut t1 = (-ha - oa) * inv;
                let mut t2 = (ha - oa) * inv;
                let mut sign = -1.0;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                    sign = 1.0;
                }
                if t1 > tmin {
                    tmin = t1;
                    n_local = Vec3::ZERO;
                    n_local[axis] = sign;
                }
                tmax = tmax.min(t2);
                if tmin > tmax {
                    return None;
                }
            }
            if n_local == Vec3::ZERO {
                n_local = -d;
            }
            Some(RayHit {
                distance: tmin,
                point: origin + dir * tmin,
                normal: rotate_y(n_local, yaw),
            })
        }
    }
}

/// Marches a ray against the terrain heightfield.
pub fn ray_terrain(world: &impl CollisionWorld, origin: Vec3, dir: Vec3, max: f32) -> Option<RayHit> {
    let step = 0.25;
    let mut prev_t = 0.0;
    let mut t = 0.0;
    let above = |t: f32| {
        let p = origin + dir * t;
        p.y - world.ground_height(p.x, p.z)
    };
    if above(0.0) < 0.0 {
        return Some(RayHit { distance: 0.0, point: origin, normal: Vec3::Y });
    }
    while t < max {
        t = (t + step).min(max);
        if above(t) < 0.0 {
            // Refine by bisection.
            let (mut lo, mut hi) = (prev_t, t);
            for _ in 0..12 {
                let mid = 0.5 * (lo + hi);
                if above(mid) < 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let p = origin + dir * hi;
            return Some(RayHit { distance: hi, point: p, normal: world.ground_normal(p.x, p.z) });
        }
        prev_t = t;
        if t >= max {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_is_pushed_out_of_tree_trunk() {
        let tree = Shape::Cylinder { base: Vec3::ZERO, radius: 0.4, height: 10.0 };
        let c = cylinder_vs_shape(Vec3::new(0.5, 0.0, 0.0), 0.35, 1.8, 0.45, false, &tree).unwrap();
        assert!(c.push.x > 0.0 && c.push.y == 0.0);
        let resolved = Vec3::new(0.5, 0.0, 0.0) + c.push;
        assert!(cylinder_vs_shape(resolved, 0.35, 1.8, 0.45, false, &tree).is_none());
    }

    #[test]
    fn character_steps_onto_low_box_but_not_tall_box() {
        let low = Shape::Box { center: Vec3::new(0.0, 0.15, 0.0), half: Vec3::new(1.0, 0.15, 1.0), yaw: 0.3 };
        let c = cylinder_vs_shape(Vec3::new(0.2, 0.05, 0.1), 0.35, 1.8, 0.45, false, &low).unwrap();
        assert!((c.push.y - 0.25).abs() < 1e-5 && c.normal == Vec3::Y);

        let wall = Shape::Box { center: Vec3::new(0.0, 1.5, 0.0), half: Vec3::new(1.5, 1.5, 0.1), yaw: 0.0 };
        let c = cylinder_vs_shape(Vec3::new(0.0, 0.0, 0.3), 0.35, 1.8, 0.45, false, &wall).unwrap();
        assert!(c.push.z > 0.0 && c.push.y == 0.0, "{c:?}");
    }

    #[test]
    fn rotated_box_push_is_in_world_space() {
        let yaw = std::f32::consts::FRAC_PI_2;
        let wall = Shape::Box { center: Vec3::ZERO, half: Vec3::new(2.0, 2.0, 0.1), yaw };
        // Rotated 90 degrees, the thin side now faces +-X.
        let c = cylinder_vs_shape(Vec3::new(0.3, -1.0, 0.0), 0.35, 1.8, 0.45, false, &wall).unwrap();
        assert!(c.push.x > 0.0 && c.push.z.abs() < 1e-4, "{c:?}");
    }

    #[test]
    fn ramp_lifts_character_proportionally() {
        let ramp = Shape::Ramp { center: Vec3::new(0.0, 1.0, 0.0), half: Vec3::new(1.0, 1.0, 2.0), yaw: 0.0 };
        // Ramp surface at the centre is local y = 0 (world 1.0); the footprint's
        // leading edge (r/2 further along +Z) is slightly higher.
        let c = cylinder_vs_shape(Vec3::new(0.0, 0.9, 0.0), 0.3, 1.8, 0.45, false, &ramp).unwrap();
        assert!((c.push.y - 0.175).abs() < 1e-4, "{c:?}");
        assert!(c.normal.z < 0.0 && c.normal.y > 0.8);
        // Higher up the ramp the surface is higher.
        let c2 = cylinder_vs_shape(Vec3::new(0.0, 1.4, 1.0), 0.3, 1.8, 0.45, false, &ramp).unwrap();
        assert!(c2.push.y > 0.0 && c2.push.y < 0.45, "{c2:?}");
    }

    #[test]
    fn rays_hit_shapes_at_correct_distance() {
        let o = Vec3::new(0.0, 1.0, -5.0);
        let sphere = Shape::Sphere { center: Vec3::new(0.0, 1.0, 0.0), radius: 1.0 };
        let hit = ray_shape(o, Vec3::Z, 10.0, &sphere).unwrap();
        assert!((hit.distance - 4.0).abs() < 1e-4);

        let cyl = Shape::Cylinder { base: Vec3::ZERO, radius: 0.5, height: 3.0 };
        let hit = ray_shape(o, Vec3::Z, 10.0, &cyl).unwrap();
        assert!((hit.distance - 4.5).abs() < 1e-4);
        assert!(ray_shape(Vec3::new(0.0, 4.0, -5.0), Vec3::Z, 10.0, &cyl).is_none());

        let bx = Shape::Box { center: Vec3::ZERO, half: Vec3::splat(1.0), yaw: 0.0 };
        let hit = ray_shape(o, Vec3::Z, 10.0, &bx).unwrap();
        assert!((hit.distance - 4.0).abs() < 1e-4);
        assert!((hit.normal - -Vec3::Z).length() < 1e-4);
        assert!(ray_shape(o, Vec3::Z, 3.0, &bx).is_none());
    }

    struct Flat;
    impl CollisionWorld for Flat {
        fn ground_height(&self, x: f32, _z: f32) -> f32 {
            x * 0.5
        }
        fn collect_shapes(&self, _: Vec3, _: Vec3, _: &mut Vec<Shape>) {}
    }

    #[test]
    fn ray_hits_sloped_terrain() {
        let hit = ray_terrain(&Flat, Vec3::new(0.0, 10.0, 0.0), -Vec3::Y, 50.0).unwrap();
        assert!((hit.distance - 10.0).abs() < 0.01);
        assert!(hit.normal.x < 0.0 && hit.normal.y > 0.8);
        assert!(ray_terrain(&Flat, Vec3::new(0.0, 10.0, 0.0), Vec3::Y, 50.0).is_none());
    }

    #[test]
    fn distance_to_shapes() {
        let b = Shape::Box { center: Vec3::new(0.0, 1.0, 0.0), half: Vec3::new(1.5, 1.0, 0.1), yaw: 0.0 };
        assert!((b.distance_to(Vec3::new(0.0, 1.0, 1.1)) - 1.0).abs() < 1e-4);
        assert_eq!(b.distance_to(Vec3::new(0.5, 1.5, 0.0)), 0.0);
        // Rotated a quarter turn, the thin side faces X.
        let r = Shape::Box { center: Vec3::ZERO, half: Vec3::new(1.5, 1.0, 0.1), yaw: std::f32::consts::FRAC_PI_2 };
        assert!((r.distance_to(Vec3::new(1.1, 0.0, 0.0)) - 1.0).abs() < 1e-4);
        let c = Shape::Cylinder { base: Vec3::ZERO, radius: 0.5, height: 2.0 };
        assert!((c.distance_to(Vec3::new(0.0, 3.0, 0.0)) - 1.0).abs() < 1e-4);
        assert!((c.distance_to(Vec3::new(1.5, 1.0, 0.0)) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn closest_points_lie_on_rotated_boxes() {
        let b = Shape::Box { center: Vec3::new(5.0, 1.0, 0.0), half: Vec3::new(1.5, 1.0, 0.1), yaw: 0.7 };
        for p in [Vec3::new(0.0, 0.0, 0.0), Vec3::new(9.0, 3.0, 2.0), Vec3::new(5.0, 1.0, 3.0)] {
            let c = b.closest_point(p);
            // On the surface: no other point of the box is closer along the way.
            assert!(b.distance_to(c) < 1e-4, "{c:?} is not on the box");
            assert!((p.distance(c) - b.distance_to(p)).abs() < 1e-4);
        }
    }
}
