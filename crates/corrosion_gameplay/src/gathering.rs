//! Resource nodes: how natural objects are gathered and what they yield.

use std::collections::HashMap;

use corrosion_items::def::{GatherMaterial, MeleeDef};
use corrosion_items::{ItemId, ItemRegistry, ItemStack};
use corrosion_world::objects::{ObjectId, ObjectKind, WorldObject};
use serde::{Deserialize, Serialize};

/// How a node is harvested.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GatherMethod {
    /// Hit with a tool; damage depends on the tool's power for this material.
    Hit(GatherMaterial),
    /// Collected in one go with the interact key.
    Pickup,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct NodeSource {
    kind: ObjectKind,
    gather: GatherMethod,
    health: f32,
    yields: Vec<(String, u32)>,
    respawn: f32,
}

/// Resolved node definition.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeDef {
    pub kind: ObjectKind,
    pub gather: GatherMethod,
    pub health: f32,
    pub yields: Vec<(ItemId, u32)>,
    pub respawn_secs: f32,
}

/// Built-in node definitions.
pub const BUILTIN_NODES: &str = include_str!("../../../assets/data/nodes.ron");

/// All node definitions by object kind.
#[derive(Clone, Debug)]
pub struct NodeTable {
    defs: HashMap<ObjectKind, NodeDef>,
}

impl NodeTable {
    pub fn from_ron(text: &str, items: &ItemRegistry) -> Result<Self, String> {
        let src: Vec<NodeSource> = ron::from_str(text).map_err(|e| e.to_string())?;
        let mut defs = HashMap::new();
        for s in src {
            let yields = s
                .yields
                .iter()
                .map(|(name, n)| items.id(name).map(|id| (id, *n)).ok_or_else(|| format!("node {:?}: unknown item '{name}'", s.kind)))
                .collect::<Result<Vec<_>, _>>()?;
            if s.health <= 0.0 {
                return Err(format!("node {:?}: health must be positive", s.kind));
            }
            defs.insert(s.kind, NodeDef { kind: s.kind, gather: s.gather, health: s.health, yields, respawn_secs: s.respawn });
        }
        Ok(Self { defs })
    }

    pub fn builtin(items: &ItemRegistry) -> Self {
        Self::from_ron(BUILTIN_NODES, items).expect("built-in nodes.ron is valid")
    }

    pub fn get(&self, kind: ObjectKind) -> Option<&NodeDef> {
        self.defs.get(&kind)
    }
}

/// Gathering power with no tool in hand.
pub const BARE_HANDS: MeleeDef = MeleeDef {
    damage: 4.0,
    swing_time: 0.75,
    range: 1.7,
    wood: 3.0,
    stone: 2.0,
    flesh: 0.2,
    wear_per_hit: 0.0,
};

/// Items that `before -> after` health damage releases from a node with
/// `max_health` and the given total yields. Using cumulative floors means the
/// sum over all hits is exactly the total yield, regardless of hit sizes.
pub fn yield_for_damage(yields: &[(ItemId, u32)], scale: f32, max_health: f32, before: f32, after: f32) -> Vec<ItemStack> {
    let frac = |h: f32| (1.0 - (h / max_health).clamp(0.0, 1.0)) as f64;
    yields
        .iter()
        .filter_map(|&(item, total)| {
            let total = (total as f64 * scale as f64).round();
            let n = ((total * frac(after)).floor() - (total * frac(before)).floor()) as i64;
            (n > 0).then(|| ItemStack::new(item, n.min(u16::MAX as i64) as u16))
        })
        .collect()
}

/// Damaged / depleted state of resource nodes (authoritative on the server).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NodeStates {
    /// Remaining health of nodes that have been hit but not depleted.
    pub damaged: HashMap<ObjectId, f32>,
    /// Depleted nodes and the world time (seconds) at which they respawn.
    pub depleted: HashMap<ObjectId, f64>,
}

/// Outcome of a gathering hit.
#[derive(Clone, Debug, PartialEq)]
pub struct GatherResult {
    pub items: Vec<ItemStack>,
    pub depleted: bool,
    /// Remaining health fraction (0 when depleted).
    pub health_fraction: f32,
}

impl NodeStates {
    pub fn is_depleted(&self, id: ObjectId) -> bool {
        self.depleted.contains_key(&id)
    }

    /// Applies a tool hit (or pickup) to a node. Returns `None` if the node
    /// cannot be gathered this way or is already depleted.
    pub fn gather(&mut self, table: &NodeTable, object: &WorldObject, tool: &MeleeDef, pickup: bool, now: f64) -> Option<GatherResult> {
        if self.is_depleted(object.id) {
            return None;
        }
        let def = table.get(object.kind)?;
        let max = def.health * object.scale;
        let damage = match (def.gather, pickup) {
            (GatherMethod::Pickup, true) => max,
            (GatherMethod::Hit(material), false) => tool.gather_power(material),
            _ => return None,
        };
        if damage <= 0.0 {
            return None;
        }
        let before = self.damaged.get(&object.id).copied().unwrap_or(max);
        let after = (before - damage).max(0.0);
        let items = yield_for_damage(&def.yields, object.scale, max, before, after);
        let depleted = after <= 0.0;
        if depleted {
            self.damaged.remove(&object.id);
            self.depleted.insert(object.id, now + def.respawn_secs as f64);
        } else {
            self.damaged.insert(object.id, after);
        }
        Some(GatherResult { items, depleted, health_fraction: after / max })
    }

    /// Respawns nodes whose timer elapsed; returns their ids.
    pub fn respawn_due(&mut self, now: f64) -> Vec<ObjectId> {
        let due: Vec<ObjectId> = self.depleted.iter().filter(|(_, t)| **t <= now).map(|(id, _)| *id).collect();
        for id in &due {
            self.depleted.remove(id);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrosion_shared::{ChunkCoord, Vec3};

    fn tree(scale: f32) -> WorldObject {
        WorldObject {
            id: ObjectId::new(ChunkCoord::new(1, 1), 3),
            kind: ObjectKind::OakTree,
            position: Vec3::ZERO,
            yaw: 0.0,
            scale,
            variant: 0,
        }
    }

    fn setup() -> (ItemRegistry, NodeTable) {
        let items = ItemRegistry::builtin();
        let table = NodeTable::builtin(&items);
        (items, table)
    }

    #[test]
    fn every_object_kind_has_a_node_definition() {
        let (_, table) = setup();
        for k in ObjectKind::ALL {
            assert!(table.get(k).is_some(), "{k:?} missing from nodes.ron");
        }
    }

    #[test]
    fn chopping_a_tree_yields_exactly_its_total() {
        let (items, table) = setup();
        let hatchet = items.get(items.expect_id("stone_hatchet")).melee.clone().unwrap();
        let wood = items.expect_id("wood");
        let mut states = NodeStates::default();
        let t = tree(1.1);
        let mut total = 0u32;
        let mut hits = 0;
        loop {
            let r = states.gather(&table, &t, &hatchet, false, 0.0).expect("tree can be chopped");
            hits += 1;
            total += r.items.iter().filter(|s| s.item == wood).map(|s| s.count as u32).sum::<u32>();
            if r.depleted {
                break;
            }
            assert!(hits < 100);
        }
        assert_eq!(total, (400.0f32 * 1.1).round() as u32);
        // 160 * 1.1 health / 20 per hit = 9 hits.
        assert_eq!(hits, 9);
        assert!(states.is_depleted(t.id));
        assert!(states.gather(&table, &t, &hatchet, false, 1.0).is_none(), "depleted node must not yield");
    }

    #[test]
    fn better_tools_gather_faster() {
        let (items, table) = setup();
        let count_hits = |tool: &str| {
            let melee = items.get(items.expect_id(tool)).melee.clone().unwrap();
            let mut s = NodeStates::default();
            let mut n = 0;
            while !s.gather(&table, &tree(1.0), &melee, false, 0.0).unwrap().depleted {
                n += 1;
            }
            n + 1
        };
        assert!(count_hits("metal_hatchet") < count_hits("stone_hatchet"));
        assert!(count_hits("stone_hatchet") < count_hits("hand_rock"));
    }

    #[test]
    fn pickups_need_interact_and_respawn() {
        let (items, table) = setup();
        let hemp = WorldObject { kind: ObjectKind::Hemp, ..tree(1.0) };
        let mut s = NodeStates::default();
        assert!(s.gather(&table, &hemp, &BARE_HANDS, false, 0.0).is_none(), "hemp is not hit-gatherable");
        let r = s.gather(&table, &hemp, &BARE_HANDS, true, 0.0).unwrap();
        assert!(r.depleted);
        assert_eq!(r.items, vec![ItemStack::new(items.expect_id("cloth"), 10)]);
        assert!(s.respawn_due(100.0).is_empty());
        assert_eq!(s.respawn_due(601.0), vec![hemp.id]);
        assert!(!s.is_depleted(hemp.id));
    }
}
