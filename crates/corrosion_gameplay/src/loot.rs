//! Loot tables for ruin crates and scavengers.

use corrosion_shared::rng::Pcg32;
use corrosion_world::ruins::RuinKind;

/// (item id, min, max, weight)
type Entry = (&'static str, u16, u16, f32);

const CRATE: &[Entry] = &[
    ("scrap", 5, 25, 10.0),
    ("metal_fragments", 20, 60, 10.0),
    ("cloth", 6, 18, 8.0),
    ("low_grade_fuel", 5, 15, 6.0),
    ("gunpowder", 8, 24, 5.0),
    ("rope", 1, 3, 5.0),
    ("bandage", 1, 3, 5.0),
    ("metal_blade", 1, 2, 4.0),
    ("pistol_round", 6, 16, 4.0),
    ("wooden_arrow", 8, 20, 4.0),
    ("salvaged_cleaver", 1, 1, 1.5),
    ("hunting_bow", 1, 1, 1.5),
    ("scrap_chestplate", 1, 1, 1.0),
    ("metal_pickaxe", 1, 1, 1.0),
    ("metal_hatchet", 1, 1, 1.0),
    ("scrap_pistol", 1, 1, 0.6),
    ("crossbow", 1, 1, 0.8),
    ("pipe_shotgun", 1, 1, 0.5),
    ("handmade_shell", 4, 8, 1.5),
];

const SCAVENGER: &[Entry] = &[
    ("scrap", 3, 10, 8.0),
    ("cloth", 3, 8, 8.0),
    ("metal_fragments", 10, 30, 6.0),
    ("bandage", 1, 2, 5.0),
    ("cooked_meat", 1, 3, 5.0),
    ("pistol_round", 3, 8, 3.0),
    ("burlap_hood", 1, 1, 1.5),
    ("burlap_shirt", 1, 1, 1.5),
    ("stone_spear", 1, 1, 1.5),
    ("salvaged_cleaver", 1, 1, 0.8),
];

fn pick(table: &[Entry], rng: &mut Pcg32) -> (&'static str, u16) {
    let total: f32 = table.iter().map(|e| e.3).sum();
    let mut r = rng.next_f32() * total;
    for &(id, lo, hi, w) in table {
        if r < w {
            return (id, lo + rng.below((hi - lo + 1) as u32) as u16);
        }
        r -= w;
    }
    let (id, lo, _, _) = table[0];
    (id, lo)
}

fn roll(table: &[Entry], picks: u32, rng: &mut Pcg32) -> Vec<(&'static str, u16)> {
    let mut out: Vec<(&'static str, u16)> = Vec::new();
    for _ in 0..picks {
        let (id, n) = pick(table, rng);
        match out.iter_mut().find(|(i, _)| *i == id) {
            Some(e) => e.1 += n,
            None => out.push((id, n)),
        }
    }
    out
}

/// Contents of a freshly stocked ruin crate (warehouses are richer).
pub fn crate_loot(kind: RuinKind, rng: &mut Pcg32) -> Vec<(&'static str, u16)> {
    let picks = match kind {
        RuinKind::Warehouse => 3 + rng.below(2),
        _ => 2 + rng.below(2),
    };
    roll(CRATE, picks, rng)
}

/// What a scavenger drops when killed.
pub fn scavenger_loot(rng: &mut Pcg32) -> Vec<(&'static str, u16)> {
    roll(SCAVENGER, 2 + rng.below(2), rng)
}

/// Every item id used by the loot tables (validated against the item data in tests).
pub fn item_ids() -> impl Iterator<Item = &'static str> {
    CRATE.iter().chain(SCAVENGER).map(|e| e.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_is_varied_bounded_and_uses_real_items() {
        let items = corrosion_items::ItemRegistry::builtin();
        for id in item_ids() {
            assert!(items.id(id).is_some(), "unknown loot item {id}");
        }
        let mut rng = Pcg32::new(9);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..400 {
            let l = crate_loot(RuinKind::Warehouse, &mut rng);
            assert!(!l.is_empty() && l.len() <= 4);
            for (id, n) in &l {
                assert!(*n >= 1);
                seen.insert(*id);
            }
        }
        assert!(seen.len() >= 12, "only {} different items", seen.len());
        assert!(seen.contains("scrap_pistol"), "rare items do appear");
        let s = scavenger_loot(&mut rng);
        assert!(!s.is_empty());
    }
}
