//! Modular base building: pieces on a per-building 3 m grid, snapping,
//! placement validation, structural stability and collision shapes.
//!
//! A building's first foundation defines its origin and yaw; every other piece
//! occupies a typed *slot* of that grid:
//!
//! * cell floor slot `(i, j, level)`: foundation (level 0), floor or roof (level >= 1)
//! * cell volume slot `(i, j, level)`: stairs
//! * edge slot `(i, j, axis, level)`: wall, doorway, window
//! * corner slot `(i, j, level)`: pillar
//!
//! The same code resolves placement on the client (for the preview) and on
//! the server (authoritatively).

use std::collections::HashMap;

use corrosion_shared::Vec3;
use corrosion_world::collision::Shape;
use serde::{Deserialize, Serialize};

/// Grid cell size and storey height in metres.
pub const CELL: f32 = 3.0;
pub const STOREY: f32 = 3.0;
pub const WALL_THICKNESS: f32 = 0.2;
pub const FLOOR_THICKNESS: f32 = 0.2;
/// Minimum stability for a piece to stand.
pub const MIN_STABILITY: f32 = 5.0;
/// New foundations cannot be placed this close to someone else's building.
pub const BUILDING_BLOCK_RADIUS: f32 = 18.0;

/// Height of a half wall in metres.
pub const HALF_WALL_HEIGHT: f32 = 1.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PieceKind {
    Foundation,
    Floor,
    Wall,
    Doorway,
    Window,
    Roof,
    Stairs,
    Pillar,
    /// Waist-high wall (railings, fences); supports nothing above it.
    HalfWall,
}

impl PieceKind {
    pub const ALL: [PieceKind; 9] = [
        PieceKind::Foundation,
        PieceKind::Wall,
        PieceKind::Doorway,
        PieceKind::Window,
        PieceKind::Floor,
        PieceKind::Roof,
        PieceKind::Stairs,
        PieceKind::Pillar,
        PieceKind::HalfWall,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PieceKind::Foundation => "Foundation",
            PieceKind::Floor => "Floor",
            PieceKind::Wall => "Wall",
            PieceKind::Doorway => "Doorway",
            PieceKind::Window => "Window",
            PieceKind::Roof => "Roof",
            PieceKind::Stairs => "Stairs",
            PieceKind::Pillar => "Pillar",
            PieceKind::HalfWall => "Half Wall",
        }
    }

    /// Relative material cost (multiplies the tier cost).
    pub fn cost_factor(self) -> f32 {
        match self {
            PieceKind::Floor | PieceKind::Pillar | PieceKind::HalfWall => 0.5,
            PieceKind::Foundation | PieceKind::Roof | PieceKind::Stairs => 1.0,
            PieceKind::Wall | PieceKind::Doorway | PieceKind::Window => 1.0,
        }
    }

    fn slot_type(self) -> SlotType {
        match self {
            PieceKind::Foundation | PieceKind::Floor | PieceKind::Roof => SlotType::CellFloor,
            PieceKind::Stairs => SlotType::CellVolume,
            PieceKind::Wall | PieceKind::Doorway | PieceKind::Window | PieceKind::HalfWall => SlotType::Edge,
            PieceKind::Pillar => SlotType::Corner,
        }
    }
}

/// Material tier of a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Tier {
    Twig,
    Wood,
    Stone,
    Metal,
}

impl Tier {
    pub const ALL: [Tier; 4] = [Tier::Twig, Tier::Wood, Tier::Stone, Tier::Metal];

    pub fn label(self) -> &'static str {
        match self {
            Tier::Twig => "Twig",
            Tier::Wood => "Wood",
            Tier::Stone => "Stone",
            Tier::Metal => "Sheet Metal",
        }
    }

    pub fn max_health(self) -> f32 {
        match self {
            Tier::Twig => 10.0,
            Tier::Wood => 250.0,
            Tier::Stone => 500.0,
            Tier::Metal => 1000.0,
        }
    }

    /// (item id, amount) needed for a full-size piece of this tier.
    pub fn cost(self) -> (&'static str, u32) {
        match self {
            Tier::Twig => ("wood", 50),
            Tier::Wood => ("wood", 200),
            Tier::Stone => ("stone", 300),
            Tier::Metal => ("metal_fragments", 200),
        }
    }

    pub fn cost_for(self, kind: PieceKind) -> (&'static str, u32) {
        let (item, n) = self.cost();
        (item, ((n as f32) * kind.cost_factor()).round() as u32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Axis {
    /// The +X edge of cell (i, j).
    X,
    /// The +Z edge of cell (i, j).
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SlotType {
    CellFloor,
    CellVolume,
    Edge,
    Corner,
}

/// Where in the building grid a piece sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Slot {
    Cell { i: i32, j: i32, level: i32 },
    Edge { i: i32, j: i32, axis: Axis, level: i32 },
    Corner { i: i32, j: i32, level: i32 },
}

impl Slot {
    pub fn level(self) -> i32 {
        match self {
            Slot::Cell { level, .. } | Slot::Edge { level, .. } | Slot::Corner { level, .. } => level,
        }
    }

    /// Local-space centre of the slot at its floor height.
    pub fn local_base(self) -> Vec3 {
        let y = |l: i32| l as f32 * STOREY;
        match self {
            Slot::Cell { i, j, level } => Vec3::new(i as f32 * CELL, y(level), j as f32 * CELL),
            Slot::Edge { i, j, axis: Axis::X, level } => Vec3::new(i as f32 * CELL + CELL * 0.5, y(level), j as f32 * CELL),
            Slot::Edge { i, j, axis: Axis::Z, level } => Vec3::new(i as f32 * CELL, y(level), j as f32 * CELL + CELL * 0.5),
            Slot::Corner { i, j, level } => Vec3::new(i as f32 * CELL + CELL * 0.5, y(level), j as f32 * CELL + CELL * 0.5),
        }
    }
}

/// Unique occupancy key (a cell can hold a floor-slot piece *and* stairs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SlotKey(SlotType, Slot);

fn key(kind: PieceKind, slot: Slot) -> SlotKey {
    SlotKey(kind.slot_type(), slot)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PieceId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BuildingId(pub u32);

/// One building block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub id: PieceId,
    pub kind: PieceKind,
    pub tier: Tier,
    pub slot: Slot,
    /// Quarter turns (stairs direction).
    #[serde(default)]
    pub rotation: u8,
    pub health: f32,
    /// For foundations: how far the collision volume extends below the top.
    #[serde(default = "default_depth")]
    pub depth: f32,
    #[serde(skip)]
    pub stability: f32,
}

fn default_depth() -> f32 {
    1.0
}

/// A connected structure sharing one grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Building {
    pub id: BuildingId,
    /// World position of cell (0, 0) at level 0 (the top of the first foundation).
    pub origin: Vec3,
    pub yaw: f32,
    /// Identity keys of players allowed to build here and use its doors.
    pub owners: Vec<String>,
    pub pieces: Vec<Piece>,
}

#[inline]
fn rotate_y(v: Vec3, yaw: f32) -> Vec3 {
    let (s, c) = (yaw.sin(), yaw.cos());
    Vec3::new(v.x * c + v.z * s, v.y, -v.x * s + v.z * c)
}

impl Building {
    pub fn to_world(&self, local: Vec3) -> Vec3 {
        self.origin + rotate_y(local, self.yaw)
    }

    pub fn to_local(&self, world: Vec3) -> Vec3 {
        rotate_y(world - self.origin, -self.yaw)
    }

    pub fn is_owner(&self, identity: &str) -> bool {
        self.owners.iter().any(|o| o == identity)
    }

    fn index(&self) -> HashMap<SlotKey, usize> {
        self.pieces.iter().enumerate().map(|(i, p)| (key(p.kind, p.slot), i)).collect()
    }

    pub fn piece(&self, id: PieceId) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.id == id)
    }

    pub fn piece_mut(&mut self, id: PieceId) -> Option<&mut Piece> {
        self.pieces.iter_mut().find(|p| p.id == id)
    }

    fn at(&self, kind_type: SlotType, slot: Slot) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.kind.slot_type() == kind_type && p.slot == slot)
    }

    /// The floor-slot piece (foundation/floor/roof) of a cell at a level.
    pub fn floor_at(&self, i: i32, j: i32, level: i32) -> Option<&Piece> {
        self.at(SlotType::CellFloor, Slot::Cell { i, j, level })
    }

    pub fn edge_at(&self, i: i32, j: i32, axis: Axis, level: i32) -> Option<&Piece> {
        self.at(SlotType::Edge, Slot::Edge { i, j, axis, level })
    }

    /// Collision shapes of every piece, in world space.
    pub fn shapes(&self, out: &mut Vec<(PieceId, Shape)>) {
        for p in &self.pieces {
            for s in piece_shapes_local(p) {
                out.push((p.id, self.shape_to_world(s)));
            }
        }
    }

    fn shape_to_world(&self, s: Shape) -> Shape {
        match s {
            Shape::Box { center, half, yaw } => Shape::Box { center: self.to_world(center), half, yaw: yaw + self.yaw },
            Shape::Ramp { center, half, yaw } => Shape::Ramp { center: self.to_world(center), half, yaw: yaw + self.yaw },
            Shape::Cylinder { base, radius, height } => Shape::Cylinder { base: self.to_world(base), radius, height },
            Shape::Sphere { center, radius } => Shape::Sphere { center: self.to_world(center), radius },
        }
    }

    /// World-space shapes of a single piece.
    pub fn piece_shapes(&self, p: &Piece) -> Vec<Shape> {
        piece_shapes_local(p).into_iter().map(|s| self.shape_to_world(s)).collect()
    }

    /// Recomputes stability; returns the ids of pieces that can no longer stand.
    pub fn update_stability(&mut self) -> Vec<PieceId> {
        let index = self.index();
        let n = self.pieces.len();
        let mut stab: Vec<f32> = self.pieces.iter().map(|p| if p.kind == PieceKind::Foundation { 100.0 } else { 0.0 }).collect();
        let get = |stab: &Vec<f32>, k: SlotKey| index.get(&k).map_or(0.0, |&i| stab[i]);
        // Stability an edge piece passes upwards (half walls bear no load).
        let bearing = |stab: &Vec<f32>, i: i32, j: i32, axis: Axis, level: i32| {
            index
                .get(&SlotKey(SlotType::Edge, Slot::Edge { i, j, axis, level }))
                .filter(|&&k| self.pieces[k].kind != PieceKind::HalfWall)
                .map_or(0.0, |&k| stab[k])
        };
        // Max-propagation until stable (support graphs are small and acyclic in practice).
        for _ in 0..64 {
            let mut changed = false;
            for idx in 0..n {
                let p = &self.pieces[idx];
                let s = match (p.kind, p.slot) {
                    (PieceKind::Foundation, _) => 100.0,
                    (PieceKind::Wall | PieceKind::Doorway | PieceKind::Window | PieceKind::HalfWall, Slot::Edge { i, j, axis, level }) => {
                        let (a, b) = edge_cells(i, j, axis);
                        let below = bearing(&stab, i, j, axis, level - 1) - 10.0;
                        let on_a = get(&stab, SlotKey(SlotType::CellFloor, Slot::Cell { i: a.0, j: a.1, level }));
                        let on_b = get(&stab, SlotKey(SlotType::CellFloor, Slot::Cell { i: b.0, j: b.1, level }));
                        below.max(on_a).max(on_b)
                    }
                    (PieceKind::Floor | PieceKind::Roof, Slot::Cell { i, j, level }) => {
                        let mut best: f32 = 0.0;
                        for (ei, ej, axis) in cell_edges(i, j) {
                            best = best.max(bearing(&stab, ei, ej, axis, level - 1) - 10.0);
                        }
                        for (ci, cj) in cell_corners(i, j) {
                            best = best.max(get(&stab, SlotKey(SlotType::Corner, Slot::Corner { i: ci, j: cj, level: level - 1 })) - 10.0);
                        }
                        for (ni, nj) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                            let neighbour = SlotKey(SlotType::CellFloor, Slot::Cell { i: ni, j: nj, level });
                            if index.get(&neighbour).is_some_and(|&k| self.pieces[k].kind != PieceKind::Roof) {
                                best = best.max(get(&stab, neighbour) * 0.5);
                            }
                        }
                        best
                    }
                    (PieceKind::Stairs, Slot::Cell { i, j, level }) => get(&stab, SlotKey(SlotType::CellFloor, Slot::Cell { i, j, level })),
                    (PieceKind::Pillar, Slot::Corner { i, j, level }) => {
                        let mut best = get(&stab, SlotKey(SlotType::Corner, Slot::Corner { i, j, level: level - 1 })) - 10.0;
                        for (ci, cj) in corner_cells(i, j) {
                            best = best.max(get(&stab, SlotKey(SlotType::CellFloor, Slot::Cell { i: ci, j: cj, level })));
                        }
                        best
                    }
                    _ => 0.0,
                };
                let s = s.clamp(0.0, 100.0);
                if (s - stab[idx]).abs() > 1e-3 {
                    stab[idx] = s;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (p, s) in self.pieces.iter_mut().zip(stab.iter()) {
            p.stability = *s;
        }
        self.pieces.iter().filter(|p| p.stability < MIN_STABILITY).map(|p| p.id).collect()
    }

    /// Removes pieces and everything that collapses as a result. Returns all removed ids.
    pub fn remove_with_collapse(&mut self, ids: &[PieceId]) -> Vec<PieceId> {
        let mut removed: Vec<PieceId> = Vec::new();
        let mut pending: Vec<PieceId> = ids.to_vec();
        while !pending.is_empty() {
            self.pieces.retain(|p| !pending.contains(&p.id));
            removed.extend(pending.iter().copied());
            pending = self.update_stability();
        }
        removed
    }
}

fn edge_cells(i: i32, j: i32, axis: Axis) -> ((i32, i32), (i32, i32)) {
    match axis {
        Axis::X => ((i, j), (i + 1, j)),
        Axis::Z => ((i, j), (i, j + 1)),
    }
}

/// The four edges of a cell as canonical (i, j, axis).
fn cell_edges(i: i32, j: i32) -> [(i32, i32, Axis); 4] {
    [(i, j, Axis::X), (i - 1, j, Axis::X), (i, j, Axis::Z), (i, j - 1, Axis::Z)]
}

/// The four corners of a cell as canonical corner indices.
fn cell_corners(i: i32, j: i32) -> [(i32, i32); 4] {
    [(i, j), (i - 1, j), (i, j - 1), (i - 1, j - 1)]
}

/// The four cells touching a corner.
fn corner_cells(i: i32, j: i32) -> [(i32, i32); 4] {
    [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)]
}

/// Local-space collision shapes of a piece.
pub fn piece_shapes_local(p: &Piece) -> Vec<Shape> {
    let base = p.slot.local_base();
    let half_cell = CELL * 0.5;
    let t = WALL_THICKNESS * 0.5;
    let bx = |c: Vec3, h: Vec3| Shape::Box { center: c, half: h, yaw: 0.0 };
    match (p.kind, p.slot) {
        (PieceKind::Foundation, _) => {
            let d = p.depth.max(0.3);
            vec![bx(base - Vec3::Y * (d * 0.5), Vec3::new(half_cell, d * 0.5, half_cell))]
        }
        (PieceKind::Floor, _) => vec![bx(base - Vec3::Y * (FLOOR_THICKNESS * 0.5), Vec3::new(half_cell, FLOOR_THICKNESS * 0.5, half_cell))],
        (PieceKind::Roof, _) => {
            // Gable roof: two ramps meeting at a 1.5 m ridge along local X.
            let rise = 1.5;
            vec![
                Shape::Ramp { center: base + Vec3::new(0.0, rise * 0.5, -half_cell * 0.5), half: Vec3::new(half_cell, rise * 0.5, half_cell * 0.5), yaw: 0.0 },
                Shape::Ramp { center: base + Vec3::new(0.0, rise * 0.5, half_cell * 0.5), half: Vec3::new(half_cell, rise * 0.5, half_cell * 0.5), yaw: std::f32::consts::PI },
            ]
        }
        (PieceKind::Stairs, _) => {
            let yaw = p.rotation as f32 * std::f32::consts::FRAC_PI_2;
            vec![Shape::Ramp { center: base + Vec3::Y * (STOREY * 0.5), half: Vec3::new(half_cell * 0.6, STOREY * 0.5, half_cell), yaw }]
        }
        (PieceKind::Pillar, _) => vec![bx(base + Vec3::Y * (STOREY * 0.5), Vec3::new(0.2, STOREY * 0.5, 0.2))],
        (kind @ (PieceKind::Wall | PieceKind::Doorway | PieceKind::Window | PieceKind::HalfWall), Slot::Edge { axis, .. }) => {
            // Build in an edge-aligned frame (wall spans local X), then rotate for Z edges.
            let parts: Vec<(Vec3, Vec3)> = match kind {
                PieceKind::Wall => vec![(Vec3::new(0.0, STOREY * 0.5, 0.0), Vec3::new(half_cell, STOREY * 0.5, t))],
                PieceKind::HalfWall => vec![(Vec3::new(0.0, HALF_WALL_HEIGHT * 0.5, 0.0), Vec3::new(half_cell, HALF_WALL_HEIGHT * 0.5, t))],
                PieceKind::Doorway => vec![
                    (Vec3::new(-1.05, STOREY * 0.5, 0.0), Vec3::new(0.45, STOREY * 0.5, t)),
                    (Vec3::new(1.05, STOREY * 0.5, 0.0), Vec3::new(0.45, STOREY * 0.5, t)),
                    (Vec3::new(0.0, 2.6, 0.0), Vec3::new(0.6, 0.4, t)),
                ],
                _ => vec![
                    (Vec3::new(0.0, 0.5, 0.0), Vec3::new(half_cell, 0.5, t)),
                    (Vec3::new(0.0, 2.6, 0.0), Vec3::new(half_cell, 0.4, t)),
                    (Vec3::new(-1.05, 1.6, 0.0), Vec3::new(0.45, 0.6, t)),
                    (Vec3::new(1.05, 1.6, 0.0), Vec3::new(0.45, 0.6, t)),
                ],
            };
            parts
                .into_iter()
                .map(|(c, h)| match axis {
                    // X edges run along local Z: swap the horizontal axes.
                    Axis::X => bx(base + Vec3::new(c.z, c.y, c.x), Vec3::new(h.z, h.y, h.x)),
                    Axis::Z => bx(base + c, h),
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Where a piece would go.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub kind: PieceKind,
    /// `None` = start a new building at `origin`/`yaw`.
    pub building: Option<BuildingId>,
    pub origin: Vec3,
    pub yaw: f32,
    pub slot: Slot,
    pub rotation: u8,
    /// Foundation depth (distance from top to the lowest ground point).
    pub depth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaceError {
    NoSupport,
    Occupied,
    NotOwner,
    BuildingBlocked,
    BadTerrain,
    Obstructed,
    TooFar,
}

impl std::fmt::Display for PlaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PlaceError::NoSupport => "Needs support",
            PlaceError::Occupied => "Space already occupied",
            PlaceError::NotOwner => "You are not authorised to build here",
            PlaceError::BuildingBlocked => "Too close to another player's building",
            PlaceError::BadTerrain => "Terrain is too uneven",
            PlaceError::Obstructed => "Something is in the way",
            PlaceError::TooFar => "Too far away",
        })
    }
}

/// Terrain / object / player information needed to validate placement.
pub trait BuildEnvironment {
    fn ground_height(&self, x: f32, z: f32) -> f32;
    /// True if the world-space box (yaw-rotated) overlaps a tree, rock, player or deployable.
    fn obstructed(&self, center: Vec3, half: Vec3, yaw: f32) -> bool;
}

/// All buildings in the world.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Buildings {
    pub buildings: Vec<Building>,
    pub next_building: u32,
    pub next_piece: u32,
}

impl Buildings {
    pub fn get(&self, id: BuildingId) -> Option<&Building> {
        self.buildings.iter().find(|b| b.id == id)
    }

    pub fn get_mut(&mut self, id: BuildingId) -> Option<&mut Building> {
        self.buildings.iter_mut().find(|b| b.id == id)
    }

    /// Finds the building containing a piece.
    pub fn find_piece(&self, id: PieceId) -> Option<(&Building, &Piece)> {
        self.buildings.iter().find_map(|b| b.piece(id).map(|p| (b, p)))
    }

    pub fn find_piece_mut(&mut self, id: PieceId) -> Option<(&mut Building, usize)> {
        self.buildings.iter_mut().find_map(|b| {
            let idx = b.pieces.iter().position(|p| p.id == id)?;
            Some((b, idx))
        })
    }

    pub fn piece_count(&self) -> usize {
        self.buildings.iter().map(|b| b.pieces.len()).sum()
    }

    /// Buildings whose origin is within `radius` of a point (cheap broad phase).
    pub fn near(&self, p: Vec3, radius: f32) -> impl Iterator<Item = &Building> {
        self.buildings.iter().filter(move |b| {
            let extent = b.pieces.iter().map(|q| q.slot.local_base().length()).fold(0.0, f32::max) + CELL;
            Vec3::new(b.origin.x - p.x, 0.0, b.origin.z - p.z).length() <= radius + extent
        })
    }

    /// Resolves where `kind` would be placed when aiming at `aim` (a world point,
    /// usually the end of the view ray). `yaw` is the player's view yaw.
    pub fn resolve(&self, env: &impl BuildEnvironment, kind: PieceKind, aim: Vec3, yaw: f32, rotation: u8) -> Placement {
        let mut best: Option<(f32, Placement)> = None;
        for b in self.near(aim, 6.0) {
            let l = b.to_local(aim);
            let cand = match kind.slot_type() {
                SlotType::CellFloor => {
                    let i = (l.x / CELL).round() as i32;
                    let j = (l.z / CELL).round() as i32;
                    let level = if kind == PieceKind::Foundation { 0 } else { ((l.y / STOREY).round() as i32).max(1) };
                    let d = Vec3::new(l.x - i as f32 * CELL, 0.0, l.z - j as f32 * CELL).length();
                    (d < CELL * 1.2).then_some((d, Slot::Cell { i, j, level }))
                }
                SlotType::CellVolume => {
                    let i = (l.x / CELL).round() as i32;
                    let j = (l.z / CELL).round() as i32;
                    let level = ((l.y + 0.5) / STOREY).floor().max(0.0) as i32;
                    Some((0.0, Slot::Cell { i, j, level }))
                }
                SlotType::Edge => {
                    let fi = (l.x / CELL).round();
                    let fj = (l.z / CELL).round();
                    let dx = l.x - fi * CELL;
                    let dz = l.z - fj * CELL;
                    let (i, j) = (fi as i32, fj as i32);
                    let level = ((l.y + 0.5) / STOREY).floor().max(0.0) as i32;
                    let slot = if dx.abs() > dz.abs() {
                        Slot::Edge { i: if dx > 0.0 { i } else { i - 1 }, j, axis: Axis::X, level }
                    } else {
                        Slot::Edge { i, j: if dz > 0.0 { j } else { j - 1 }, axis: Axis::Z, level }
                    };
                    let d = (CELL * 0.5 - dx.abs().max(dz.abs())).abs();
                    Some((d, slot))
                }
                SlotType::Corner => {
                    let i = ((l.x - CELL * 0.5) / CELL).round() as i32;
                    let j = ((l.z - CELL * 0.5) / CELL).round() as i32;
                    let level = ((l.y + 0.5) / STOREY).floor().max(0.0) as i32;
                    Some((0.0, Slot::Corner { i, j, level }))
                }
            };
            if let Some((d, slot)) = cand {
                let depth = if kind == PieceKind::Foundation {
                    depth_below(env, b.to_world(slot.local_base()), b.yaw, b.origin.y)
                } else {
                    1.0
                };
                let p = Placement { kind, building: Some(b.id), origin: b.origin, yaw: b.yaw, slot, rotation, depth };
                // Prefer snaps that would actually be supported.
                let score = d + if self.check_support(b, &p) { 0.0 } else { 100.0 };
                if best.is_none_or(|(s, _)| score < s) {
                    best = Some((score, p));
                }
            }
        }
        if let Some((score, p)) = best
            && (score < 100.0 || kind != PieceKind::Foundation)
        {
            return p;
        }
        // Free-standing new foundation: snap yaw to 15 degrees plus quarter-turn rotation.
        let step = std::f32::consts::PI / 12.0;
        let yaw = (yaw / step).round() * step + rotation as f32 * std::f32::consts::FRAC_PI_2;
        let (top, depth) = foundation_height(env, aim, yaw);
        Placement { kind, building: None, origin: Vec3::new(aim.x, top, aim.z), yaw, slot: Slot::Cell { i: 0, j: 0, level: 0 }, rotation, depth }
    }

    fn check_support(&self, b: &Building, p: &Placement) -> bool {
        match (p.kind, p.slot) {
            (PieceKind::Foundation, Slot::Cell { i, j, .. }) => {
                [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)].iter().any(|&(a, c)| b.floor_at(a, c, 0).is_some_and(|f| f.kind == PieceKind::Foundation))
            }
            (PieceKind::Wall | PieceKind::Doorway | PieceKind::Window | PieceKind::HalfWall, Slot::Edge { i, j, axis, level }) => {
                let (a, c) = edge_cells(i, j, axis);
                let floor = |cell: (i32, i32)| b.floor_at(cell.0, cell.1, level).is_some_and(|f| f.kind != PieceKind::Roof);
                floor(a) || floor(c) || b.edge_at(i, j, axis, level - 1).is_some_and(|e| e.kind != PieceKind::HalfWall)
            }
            (PieceKind::Floor | PieceKind::Roof, Slot::Cell { i, j, level }) => {
                cell_edges(i, j).iter().any(|&(ei, ej, ax)| b.edge_at(ei, ej, ax, level - 1).is_some_and(|e| e.kind != PieceKind::HalfWall))
                    || cell_corners(i, j).iter().any(|&(ci, cj)| b.at(SlotType::Corner, Slot::Corner { i: ci, j: cj, level: level - 1 }).is_some())
                    || (p.kind == PieceKind::Floor
                        && [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)]
                            .iter()
                            .any(|&(a, c)| b.floor_at(a, c, level).is_some_and(|f| f.kind == PieceKind::Floor && f.stability >= 20.0)))
            }
            (PieceKind::Stairs, Slot::Cell { i, j, level }) => {
                b.floor_at(i, j, level).is_some_and(|f| f.kind != PieceKind::Roof) && b.floor_at(i, j, level + 1).is_none()
            }
            (PieceKind::Pillar, Slot::Corner { i, j, level }) => {
                corner_cells(i, j).iter().any(|&(a, c)| b.floor_at(a, c, level).is_some_and(|f| f.kind != PieceKind::Roof))
                    || b.at(SlotType::Corner, Slot::Corner { i, j, level: level - 1 }).is_some()
            }
            _ => false,
        }
    }

    /// Full validation of a placement. `is_mine` says whether the player may
    /// build on a building (the server checks owner identities, the client
    /// uses the list of buildings it was told it is authorised on).
    pub fn validate(&self, env: &impl BuildEnvironment, p: &Placement, is_mine: &dyn Fn(&Building) -> bool) -> Result<(), PlaceError> {
        match p.building {
            None => {
                if p.kind != PieceKind::Foundation {
                    return Err(PlaceError::NoSupport);
                }
                if p.depth > 3.0 || p.depth < 0.1 {
                    return Err(PlaceError::BadTerrain);
                }
                for b in self.near(p.origin, BUILDING_BLOCK_RADIUS) {
                    if !is_mine(b) {
                        return Err(PlaceError::BuildingBlocked);
                    }
                    // Also refuse overlapping our own buildings' foundations.
                    for q in &b.pieces {
                        if q.kind == PieceKind::Foundation && b.to_world(q.slot.local_base()).distance(p.origin) < CELL * 1.05 {
                            return Err(PlaceError::Occupied);
                        }
                    }
                }
                let half = Vec3::new(CELL * 0.5 - 0.05, 0.4, CELL * 0.5 - 0.05);
                if env.obstructed(p.origin - Vec3::Y * 0.4 + Vec3::Y * 0.6, half + Vec3::Y * 0.2, p.yaw) {
                    return Err(PlaceError::Obstructed);
                }
                Ok(())
            }
            Some(id) => {
                let b = self.get(id).ok_or(PlaceError::NoSupport)?;
                if !is_mine(b) {
                    return Err(PlaceError::NotOwner);
                }
                if b.at(p.kind.slot_type(), p.slot).is_some() {
                    return Err(PlaceError::Occupied);
                }
                // Walls cannot share an edge position with a different wall type, etc. (handled by slot).
                if !self.check_support(b, p) {
                    return Err(PlaceError::NoSupport);
                }
                if p.kind == PieceKind::Foundation {
                    // Ground must stay below the top and be at most 4 m beneath it.
                    let lowest = depth_below(env, b.to_world(p.slot.local_base()), b.yaw, b.origin.y);
                    if !(0.05..=4.0).contains(&lowest) {
                        return Err(PlaceError::BadTerrain);
                    }
                }
                // Do not trap players or block trees/rocks.
                let probe = Piece { id: PieceId(0), kind: p.kind, tier: Tier::Twig, slot: p.slot, rotation: p.rotation, health: 1.0, depth: 1.0, stability: 0.0 };
                for s in b.piece_shapes(&probe) {
                    if let Shape::Box { center, half, yaw } = s
                        && p.kind != PieceKind::Foundation
                        && env.obstructed(center, half - Vec3::splat(0.05), yaw)
                    {
                        return Err(PlaceError::Obstructed);
                    }
                }
                Ok(())
            }
        }
    }

    /// Applies a validated placement. Returns (building id, new piece).
    pub fn place(&mut self, p: &Placement, identity: &str) -> (BuildingId, Piece) {
        self.next_piece += 1;
        let id = PieceId(self.next_piece);
        let tier = Tier::Twig;
        let bid = match p.building {
            Some(b) => b,
            None => {
                self.next_building += 1;
                let bid = BuildingId(self.next_building);
                self.buildings.push(Building { id: bid, origin: p.origin, yaw: p.yaw, owners: vec![identity.to_string()], pieces: Vec::new() });
                bid
            }
        };
        let b = self.get_mut(bid).expect("building exists");
        let depth = p.depth.clamp(0.3, 4.0);
        let piece = Piece { id, kind: p.kind, tier, slot: p.slot, rotation: p.rotation, health: tier.max_health(), depth, stability: 100.0 };
        b.pieces.push(piece.clone());
        b.update_stability();
        let stability = b.piece(id).map_or(0.0, |p| p.stability);
        (bid, Piece { stability, ..piece })
    }
}

/// Height of a new foundation's top and how deep its base must reach.
fn foundation_height(env: &impl BuildEnvironment, center: Vec3, yaw: f32) -> (f32, f32) {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for (dx, dz) in [(-1.4, -1.4), (1.4, -1.4), (-1.4, 1.4), (1.4, 1.4), (0.0, 0.0), (0.0, 1.4), (1.4, 0.0), (-1.4, 0.0), (0.0, -1.4)] {
        let p = center + rotate_y(Vec3::new(dx, 0.0, dz), yaw);
        let h = env.ground_height(p.x, p.z);
        lo = lo.min(h);
        hi = hi.max(h);
    }
    let top = hi + 0.25;
    (top, top - lo)
}

/// Distance from `top` down to the lowest ground point under a foundation footprint.
fn depth_below(env: &impl BuildEnvironment, center: Vec3, yaw: f32, top: f32) -> f32 {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for (dx, dz) in [(-1.4, -1.4), (1.4, -1.4), (-1.4, 1.4), (1.4, 1.4), (0.0, 0.0)] {
        let p = center + rotate_y(Vec3::new(dx, 0.0, dz), yaw);
        let h = env.ground_height(p.x, p.z);
        lo = lo.min(h);
        hi = hi.max(h);
    }
    // Ground poking through the top is not allowed.
    if hi > top - 0.02 {
        return -1.0;
    }
    top - lo
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat(f32);
    impl BuildEnvironment for Flat {
        fn ground_height(&self, _x: f32, _z: f32) -> f32 {
            self.0
        }
        fn obstructed(&self, _c: Vec3, _h: Vec3, _y: f32) -> bool {
            false
        }
    }

    const ME: &str = "me";

    fn place(b: &mut Buildings, kind: PieceKind, aim: Vec3) -> Result<Piece, PlaceError> {
        let env = Flat(0.0);
        let p = b.resolve(&env, kind, aim, 0.0, 0);
        b.validate(&env, &p, &|b: &Building| b.is_owner(ME))?;
        Ok(b.place(&p, ME).1)
    }

    fn hut() -> Buildings {
        let mut b = Buildings::default();
        place(&mut b, PieceKind::Foundation, Vec3::new(10.0, 0.0, 10.0)).unwrap();
        b
    }

    #[test]
    fn first_foundation_creates_building_above_ground() {
        let b = hut();
        assert_eq!(b.buildings.len(), 1);
        let bld = &b.buildings[0];
        assert!((bld.origin.y - 0.25).abs() < 1e-4);
        assert_eq!(bld.owners, vec![ME.to_string()]);
    }

    #[test]
    fn foundations_snap_next_to_each_other() {
        let mut b = hut();
        let f2 = place(&mut b, PieceKind::Foundation, Vec3::new(13.2, 0.3, 10.1)).unwrap();
        assert_eq!(f2.slot, Slot::Cell { i: 1, j: 0, level: 0 });
        assert_eq!(b.buildings.len(), 1, "snapped into the same building");
        // The same cell cannot be filled twice.
        let env = Flat(0.0);
        let p = b.resolve(&env, PieceKind::Foundation, Vec3::new(13.0, 0.3, 10.0), 0.0, 0);
        assert_eq!(b.validate(&env, &p, &|b: &Building| b.is_owner(ME)), Err(PlaceError::Occupied));
    }

    #[test]
    fn walls_snap_to_nearest_edge_and_need_support() {
        let mut b = hut();
        let o = b.buildings[0].origin;
        // Aim just inside the +X edge of the foundation, at chest height.
        let w = place(&mut b, PieceKind::Wall, o + Vec3::new(1.3, 1.0, 0.2)).unwrap();
        assert_eq!(w.slot, Slot::Edge { i: 0, j: 0, axis: Axis::X, level: 0 });
        assert_eq!(w.stability, 100.0);
        // A wall far away from any floor has no support.
        let env = Flat(0.0);
        let p = Placement { kind: PieceKind::Wall, building: Some(BuildingId(1)), origin: o, yaw: 0.0, slot: Slot::Edge { i: 5, j: 5, axis: Axis::Z, level: 0 }, rotation: 0, depth: 1.0 };
        assert_eq!(b.validate(&env, &p, &|b: &Building| b.is_owner(ME)), Err(PlaceError::NoSupport));
    }

    #[test]
    fn half_walls_fence_but_support_nothing_above() {
        let mut b = hut();
        let o = b.buildings[0].origin;
        for aim in [Vec3::new(1.4, 0.6, 0.0), Vec3::new(-1.4, 0.6, 0.0), Vec3::new(0.0, 0.6, 1.4), Vec3::new(0.0, 0.6, -1.4)] {
            place(&mut b, PieceKind::HalfWall, o + aim).unwrap();
        }
        // Waist-high: collision ends at 1.2 m.
        let mut shapes = Vec::new();
        b.buildings[0].shapes(&mut shapes);
        let top = shapes.iter().filter(|(id, _)| b.buildings[0].pieces.iter().any(|p| p.id == *id && p.kind == PieceKind::HalfWall)).map(|(_, s)| s.aabb().1.y).fold(0.0f32, f32::max);
        assert!((top - (o.y + HALF_WALL_HEIGHT)).abs() < 0.05, "half wall top {top}");
        // A floor above four half walls has nothing to rest on.
        assert_eq!(place(&mut b, PieceKind::Floor, o + Vec3::new(0.0, 3.0, 0.0)).err(), Some(PlaceError::NoSupport));
        // A full wall cannot stand on a half wall either.
        assert_eq!(place(&mut b, PieceKind::Wall, o + Vec3::new(1.4, 4.0, 0.0)).err().is_some(), true);
    }

    #[test]
    fn floors_need_walls_and_stability_decays() {
        let mut b = hut();
        let o = b.buildings[0].origin;
        for aim in [Vec3::new(1.4, 1.0, 0.0), Vec3::new(-1.4, 1.0, 0.0), Vec3::new(0.0, 1.0, 1.4), Vec3::new(0.0, 1.0, -1.4)] {
            place(&mut b, PieceKind::Wall, o + aim).unwrap();
        }
        let floor = place(&mut b, PieceKind::Floor, o + Vec3::new(0.0, 3.0, 0.0)).unwrap();
        assert_eq!(floor.slot, Slot::Cell { i: 0, j: 0, level: 1 });
        assert!((floor.stability - 90.0).abs() < 1e-3);
        // The neighbouring cell shares the +X wall, so it is wall-supported too.
        let next = place(&mut b, PieceKind::Floor, o + Vec3::new(3.0, 3.0, 0.0)).unwrap();
        assert!((next.stability - 90.0).abs() < 1e-3);
        // Two cells out there is no wall: a cantilever gets half its neighbour's stability.
        let cant = place(&mut b, PieceKind::Floor, o + Vec3::new(6.0, 3.0, 0.0)).unwrap();
        assert!((cant.stability - 45.0).abs() < 1e-3, "stability {}", cant.stability);
        let cant2 = place(&mut b, PieceKind::Floor, o + Vec3::new(9.0, 3.0, 0.0)).unwrap();
        assert!((cant2.stability - 22.5).abs() < 1e-3);
        place(&mut b, PieceKind::Floor, o + Vec3::new(12.0, 3.0, 0.0)).unwrap();
        // Too far out: unsupported.
        assert_eq!(place(&mut b, PieceKind::Floor, o + Vec3::new(15.0, 3.0, 0.0)).err(), Some(PlaceError::NoSupport));
    }

    #[test]
    fn removing_a_support_collapses_dependents() {
        let mut b = hut();
        let o = b.buildings[0].origin;
        let wall = place(&mut b, PieceKind::Wall, o + Vec3::new(1.4, 1.0, 0.0)).unwrap();
        let floor = place(&mut b, PieceKind::Floor, o + Vec3::new(0.0, 3.0, 0.0)).unwrap();
        let foundation = b.buildings[0].pieces[0].id;
        let removed = b.buildings[0].remove_with_collapse(&[foundation]);
        assert!(removed.contains(&wall.id) && removed.contains(&floor.id), "{removed:?}");
        assert!(b.buildings[0].pieces.is_empty());
    }

    #[test]
    fn others_cannot_build_on_or_near_my_base() {
        let b = hut();
        let env = Flat(0.0);
        let o = b.buildings[0].origin;
        let wall = b.resolve(&env, PieceKind::Wall, o + Vec3::new(1.4, 1.0, 0.0), 0.0, 0);
        assert_eq!(b.validate(&env, &wall, &|b: &Building| b.is_owner("stranger")), Err(PlaceError::NotOwner));
        let near = b.resolve(&env, PieceKind::Foundation, o + Vec3::new(9.0, 0.0, 9.0), 0.0, 0);
        assert_eq!(near.building, None);
        assert_eq!(b.validate(&env, &near, &|b: &Building| b.is_owner("stranger")), Err(PlaceError::BuildingBlocked));
        let far = b.resolve(&env, PieceKind::Foundation, o + Vec3::new(60.0, 0.0, 0.0), 0.0, 0);
        assert_eq!(b.validate(&env, &far, &|b: &Building| b.is_owner("stranger")), Ok(()));
    }

    #[test]
    fn steep_terrain_rejects_free_foundation() {
        struct Slope;
        impl BuildEnvironment for Slope {
            fn ground_height(&self, x: f32, _z: f32) -> f32 {
                x * 1.5
            }
            fn obstructed(&self, _c: Vec3, _h: Vec3, _y: f32) -> bool {
                false
            }
        }
        let b = Buildings::default();
        let p = b.resolve(&Slope, PieceKind::Foundation, Vec3::new(10.0, 15.0, 0.0), 0.0, 0);
        assert_eq!(b.validate(&Slope, &p, &|b: &Building| b.is_owner(ME)), Err(PlaceError::BadTerrain));
    }

    #[test]
    fn wall_collision_blocks_players_and_doorway_lets_them_through() {
        use corrosion_world::collision::cylinder_vs_shape;
        let mut b = hut();
        let o = b.buildings[0].origin;
        place(&mut b, PieceKind::Wall, o + Vec3::new(1.4, 1.0, 0.0)).unwrap();
        let door = {
            let env = Flat(0.0);
            let p = b.resolve(&env, PieceKind::Doorway, o + Vec3::new(-1.4, 1.0, 0.0), 0.0, 0);
            b.validate(&env, &p, &|b: &Building| b.is_owner(ME)).unwrap();
            b.place(&p, ME).1
        };
        let mut shapes = Vec::new();
        b.buildings[0].shapes(&mut shapes);
        // Standing in the wall at +X is blocked.
        let feet = o + Vec3::new(1.5, 0.0, 0.0);
        assert!(shapes.iter().any(|(_, s)| cylinder_vs_shape(feet, 0.35, 1.8, 0.0, false, s).is_some()));
        // Standing in the middle of the doorway at -X is not blocked by the doorway.
        let feet = o + Vec3::new(-1.5, 0.0, 0.0);
        let blocked = shapes.iter().filter(|(id, _)| *id == door.id).any(|(_, s)| cylinder_vs_shape(feet, 0.35, 1.8, 0.0, false, s).is_some());
        assert!(!blocked, "doorway opening is blocked");
    }

    #[test]
    fn stairs_need_floor_and_free_cell_above() {
        let mut b = hut();
        let o = b.buildings[0].origin;
        let s = place(&mut b, PieceKind::Stairs, o + Vec3::new(0.2, 0.1, 0.1)).unwrap();
        assert_eq!(s.slot, Slot::Cell { i: 0, j: 0, level: 0 });
        assert_eq!(s.stability, 100.0);
    }

    #[test]
    fn buildings_round_trip_through_ron() {
        let b = hut();
        let text = ron::to_string(&b).unwrap();
        let back: Buildings = ron::from_str(&text).unwrap();
        assert_eq!(back.buildings[0].pieces[0].slot, b.buildings[0].pieces[0].slot);
        assert_eq!(back.next_piece, b.next_piece);
    }
}
