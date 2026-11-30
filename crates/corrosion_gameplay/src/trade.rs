//! Village traders: fixed offers paid in (or paid out as) scrap.

use corrosion_items::{ItemRegistry, ItemStack, PlayerInventory};

/// What the player hands over and what they receive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    pub give: (&'static str, u16),
    pub get: (&'static str, u16),
}

const fn buy(item: &'static str, n: u16, scrap: u16) -> Offer {
    Offer { give: ("scrap", scrap), get: (item, n) }
}

const fn sell(item: &'static str, n: u16, scrap: u16) -> Offer {
    Offer { give: (item, n), get: ("scrap", scrap) }
}

/// Every trader's offers (indexed by the network message).
pub const OFFERS: &[Offer] = &[
    buy("bandage", 3, 10),
    buy("cooked_meat", 4, 12),
    buy("wooden_arrow", 20, 15),
    buy("pistol_round", 10, 30),
    buy("handmade_shell", 4, 30),
    buy("low_grade_fuel", 20, 20),
    buy("gunpowder", 30, 35),
    buy("metal_fragments", 100, 40),
    buy("rope", 2, 15),
    buy("research_table", 1, 75),
    buy("crossbow", 1, 150),
    buy("scrap_chestplate", 1, 120),
    sell("cloth", 50, 8),
    sell("leather", 20, 10),
    sell("metal_fragments", 150, 20),
    sell("animal_fat", 20, 6),
];

/// Carries out an offer on the player's inventory: takes the payment and
/// returns what to hand over (which the caller adds to the inventory).
pub fn execute(offer: &Offer, inv: &mut PlayerInventory, reg: &ItemRegistry) -> Result<ItemStack, String> {
    let give = reg.id(offer.give.0).ok_or("unknown item")?;
    let get = reg.id(offer.get.0).ok_or("unknown item")?;
    let need = offer.give.1 as u32;
    if inv.count(give) < need {
        return Err(format!("You need {} {}", offer.give.1, reg.get(give).name));
    }
    // Room check after paying: paying may free a slot.
    let mut after = inv.clone();
    after.remove(give, need);
    if after.space_for(reg, get) < offer.get.1 as u32 {
        return Err("No room in your inventory".into());
    }
    inv.remove(give, need);
    Ok(ItemStack::new(get, offer.get.1))
}

/// Button text: "3 Bandage for 10 scrap" or "Sell 50 Cloth for 8 scrap".
pub fn describe(offer: &Offer, reg: &ItemRegistry) -> String {
    let name = |id: &str| reg.id(id).map_or(id.to_string(), |i| reg.get(i).name.clone());
    if offer.give.0 == "scrap" {
        format!("{} {} for {} scrap", offer.get.1, name(offer.get.0), offer.give.1)
    } else {
        format!("Sell {} {} for {} scrap", offer.give.1, name(offer.give.0), offer.get.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_use_real_items_and_trades_balance() {
        let reg = ItemRegistry::builtin();
        for o in OFFERS {
            assert!(reg.id(o.give.0).is_some() && reg.id(o.get.0).is_some(), "{o:?}");
            assert!(o.give.0 == "scrap" || o.get.0 == "scrap", "every trade involves scrap");
        }
        // Selling never pays more scrap than buying the same thing back costs.
        for s in OFFERS.iter().filter(|o| o.get.0 == "scrap") {
            if let Some(b) = OFFERS.iter().find(|b| b.get.0 == s.give.0) {
                let sell_rate = s.get.1 as f32 / s.give.1 as f32;
                let buy_rate = b.give.1 as f32 / b.get.1 as f32;
                assert!(sell_rate < buy_rate, "{} can be traded for profit", s.give.0);
            }
        }
    }

    #[test]
    fn offers_read_naturally() {
        let reg = ItemRegistry::builtin();
        assert_eq!(describe(&OFFERS[0], &reg), "3 Bandage for 10 scrap");
        let sell = OFFERS.iter().find(|o| o.give.0 == "cloth").unwrap();
        assert_eq!(describe(sell, &reg), "Sell 50 Cloth for 8 scrap");
    }

    #[test]
    fn buying_takes_scrap_and_refuses_when_poor() {
        let reg = ItemRegistry::builtin();
        let mut inv = PlayerInventory::default();
        let scrap = reg.id("scrap").unwrap();
        inv.add(&reg, ItemStack::new(scrap, 40));
        let bandages = OFFERS.iter().find(|o| o.get.0 == "bandage").unwrap();
        let got = execute(bandages, &mut inv, &reg).unwrap();
        assert_eq!((got.item, got.count), (reg.id("bandage").unwrap(), 3));
        assert_eq!(inv.count(scrap), 30);
        let crossbow = OFFERS.iter().find(|o| o.get.0 == "crossbow").unwrap();
        assert!(execute(crossbow, &mut inv, &reg).unwrap_err().contains("150"));
        assert_eq!(inv.count(scrap), 30, "failed trades take nothing");
    }
}
