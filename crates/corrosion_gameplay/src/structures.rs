//! Cached collision shapes of buildings and deployables, shared by client and
//! server, plus ray casts that report *which* piece or deployable was hit.

use std::collections::HashMap;

use corrosion_shared::Vec3;
use corrosion_world::collision::{RayHit, Shape, ray_shape};
use corrosion_world::store::ShapeSource;

use crate::building::{Building, BuildingId, PieceId};
use crate::deployables::{Deployable, DeployableId};

/// What a structure ray cast hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureHit {
    Piece(BuildingId, PieceId),
    Deployable(DeployableId),
}

struct BuildingShapes {
    center: Vec3,
    radius: f32,
    shapes: Vec<(PieceId, Shape)>,
}

/// Collision index over all player-made structures.
#[derive(Default)]
pub struct StructureIndex {
    buildings: HashMap<BuildingId, BuildingShapes>,
    deployables: HashMap<DeployableId, (Vec3, Option<Shape>)>,
}

fn shape_aabb_overlaps(s: &Shape, min: Vec3, max: Vec3) -> bool {
    let (a, b) = s.aabb();
    a.x <= max.x && b.x >= min.x && a.y <= max.y && b.y >= min.y && a.z <= max.z && b.z >= min.z
}

impl StructureIndex {
    pub fn set_building(&mut self, b: &Building) {
        let mut shapes = Vec::new();
        b.shapes(&mut shapes);
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for (_, s) in &shapes {
            let (a, c) = s.aabb();
            lo = lo.min(a);
            hi = hi.max(c);
        }
        let (center, radius) = if shapes.is_empty() { (b.origin, 0.0) } else { ((lo + hi) * 0.5, (hi - lo).length() * 0.5) };
        self.buildings.insert(b.id, BuildingShapes { center, radius, shapes });
    }

    pub fn remove_building(&mut self, id: BuildingId) {
        self.buildings.remove(&id);
    }

    pub fn set_deployable(&mut self, d: &Deployable) {
        self.deployables.insert(d.id, (d.position, d.shape()));
    }

    pub fn remove_deployable(&mut self, id: DeployableId) {
        self.deployables.remove(&id);
    }

    pub fn clear(&mut self) {
        self.buildings.clear();
        self.deployables.clear();
    }

    /// Ray cast against building pieces only, ignoring deployables above a floor.
    pub fn raycast_building_piece(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(RayHit, BuildingId, PieceId)> {
        let mut best: Option<(RayHit, BuildingId, PieceId)> = None;
        let limit = |b: &Option<(RayHit, BuildingId, PieceId)>| b.map_or(max, |h| h.0.distance);
        for (bid, b) in &self.buildings {
            // Ray vs bounding sphere first.
            let oc = origin - b.center;
            let t = (-oc.dot(dir)).clamp(0.0, limit(&best));
            if (oc + dir * t).length() > b.radius + 0.5 {
                continue;
            }
            for (pid, s) in &b.shapes {
                if let Some(h) = ray_shape(origin, dir, limit(&best), s) {
                    best = Some((h, *bid, *pid));
                }
            }
        }
        best
    }

    /// Ray cast against all structure shapes.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(RayHit, StructureHit)> {
        let mut best = self
            .raycast_building_piece(origin, dir, max)
            .map(|(hit, bid, pid)| (hit, StructureHit::Piece(bid, pid)));
        let limit = |b: &Option<(RayHit, StructureHit)>| b.map_or(max, |h| h.0.distance);
        for (id, (pos, shape)) in &self.deployables {
            if pos.distance(origin) > max + 3.0 {
                continue;
            }
            // Deployables without collision still get an interaction volume.
            let s = shape.unwrap_or(Shape::Sphere { center: *pos + Vec3::Y * 0.25, radius: 0.5 });
            if let Some(h) = ray_shape(origin, dir, limit(&best), &s) {
                best = Some((h, StructureHit::Deployable(*id)));
            }
        }
        best
    }

    /// True if anything solid overlaps the given box (cheap AABB test on shapes).
    pub fn overlaps_box(&self, min: Vec3, max: Vec3) -> bool {
        let mut out = Vec::new();
        self.collect(min, max, &mut out);
        !out.is_empty()
    }
}

impl ShapeSource for StructureIndex {
    fn collect(&self, min: Vec3, max: Vec3, out: &mut Vec<Shape>) {
        let center = (min + max) * 0.5;
        let r = (max - min).length() * 0.5;
        for b in self.buildings.values() {
            if b.center.distance(center) > b.radius + r {
                continue;
            }
            out.extend(b.shapes.iter().map(|(_, s)| *s).filter(|s| shape_aabb_overlaps(s, min, max)));
        }
        for (pos, shape) in self.deployables.values() {
            if let Some(s) = shape
                && pos.distance(center) < r + 2.5
                && shape_aabb_overlaps(s, min, max)
            {
                out.push(*s);
            }
        }
    }
}

/// True if a yaw-rotated box overlaps natural objects (trees, rocks), players
/// or deployables. Shared by server validation and the client's placement preview.
pub fn obstructed_by(
    objects: &corrosion_world::store::ObjectStore,
    is_removed: &dyn Fn(corrosion_world::objects::ObjectId) -> bool,
    players: &[Vec3],
    deployables: &mut dyn Iterator<Item = &Deployable>,
    center: Vec3,
    half: Vec3,
    yaw: f32,
) -> bool {
    if players.iter().any(|p| cylinder_overlaps_box(*p, 0.3, 1.7, center, half, yaw)) {
        return true;
    }
    let r = half.length();
    let mut blocked = false;
    objects.for_each_in(center - Vec3::splat(r), center + Vec3::splat(r), |o| {
        if blocked || is_removed(o.id) {
            return;
        }
        let (base, radius, height) = match o.collider() {
            Some(Shape::Cylinder { base, radius, height }) => (base, radius, height),
            Some(Shape::Sphere { center: c, radius }) => (c - Vec3::Y * radius, radius * 0.8, radius * 2.0),
            _ => return,
        };
        blocked = cylinder_overlaps_box(base, radius, height, center, half, yaw);
    });
    if blocked {
        return true;
    }
    for d in deployables {
        let h = d.kind.half_extents();
        if !d.kind.is_door() && d.position.distance(center) < r + h.length() && cylinder_overlaps_box(d.position, h.x.max(h.z), h.y * 2.0, center, half, yaw) {
            return true;
        }
    }
    false
}

/// Horizontal circle (with vertical span) vs yaw-rotated box overlap test.
pub fn cylinder_overlaps_box(base: Vec3, radius: f32, height: f32, center: Vec3, half: Vec3, yaw: f32) -> bool {
    if base.y > center.y + half.y || base.y + height < center.y - half.y {
        return false;
    }
    let d = base - center;
    let (s, c) = (yaw.sin(), yaw.cos());
    // Into box space (inverse yaw).
    let lx = d.x * c - d.z * s;
    let lz = d.x * s + d.z * c;
    let cx = lx.clamp(-half.x, half.x);
    let cz = lz.clamp(-half.z, half.z);
    (lx - cx).powi(2) + (lz - cz).powi(2) < radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::{BuildEnvironment, Buildings, PieceKind};
    use crate::deployables::DeployableKind;

    struct Flat;
    impl BuildEnvironment for Flat {
        fn ground_height(&self, _: f32, _: f32) -> f32 {
            0.0
        }
        fn obstructed(&self, _: Vec3, _: Vec3, _: f32) -> bool {
            false
        }
    }

    #[test]
    fn raycast_identifies_pieces_and_deployables() {
        let mut b = Buildings::default();
        let p = b.resolve(&Flat, PieceKind::Foundation, Vec3::new(0.0, 0.0, 0.0), 0.0, 0);
        let (bid, found) = b.place(&p, "me");
        let o = b.buildings[0].origin;
        let wp = b.resolve(&Flat, PieceKind::Wall, o + Vec3::new(1.4, 1.0, 0.0), 0.0, 0);
        let (_, wall) = b.place(&wp, "me");
        let mut idx = StructureIndex::default();
        idx.set_building(&b.buildings[0]);
        let d = Deployable::new(DeployableId(7), DeployableKind::StorageBox, o + Vec3::new(-0.5, 0.0, 0.0), 0.0, "me");
        idx.set_deployable(&d);

        let hit = idx.raycast(o + Vec3::new(5.0, 1.0, 0.0), -Vec3::X, 10.0).unwrap();
        assert_eq!(hit.1, StructureHit::Piece(bid, wall.id));
        let hit = idx.raycast(o + Vec3::new(0.7, 3.0, 0.0), -Vec3::Y, 10.0).unwrap();
        assert_eq!(hit.1, StructureHit::Piece(bid, found.id));
        let hit = idx.raycast(o + Vec3::new(-0.5, 3.0, 0.0), -Vec3::Y, 10.0).unwrap();
        assert_eq!(hit.1, StructureHit::Deployable(DeployableId(7)));
        let (_, support_building, support_piece) = idx.raycast_building_piece(o + Vec3::new(-0.5, 3.0, 0.0), -Vec3::Y, 10.0).unwrap();
        assert_eq!(support_building, bid);
        assert_eq!(support_piece, found.id, "deployables must not mask floor support below them");

        let mut shapes = Vec::new();
        idx.collect(o - Vec3::splat(4.0), o + Vec3::splat(4.0), &mut shapes);
        assert_eq!(shapes.len(), 3);
    }

    #[test]
    fn cylinder_box_overlap() {
        assert!(cylinder_overlaps_box(Vec3::new(0.9, 0.0, 0.0), 0.35, 1.8, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 1.0), 0.3));
        assert!(!cylinder_overlaps_box(Vec3::new(3.0, 0.0, 0.0), 0.35, 1.8, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 1.0), 0.0));
        assert!(!cylinder_overlaps_box(Vec3::new(0.0, 5.0, 0.0), 0.35, 1.8, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 1.0), 0.0));
    }
}
