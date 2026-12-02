//! Placeable objects: storage, crafting stations, fires, furnaces, sleeping
//! bags and doors. Includes fuel burning and smelting/cooking.

use corrosion_items::{Inventory, ItemRegistry, ItemStack};
use corrosion_shared::Vec3;
use corrosion_world::collision::Shape;
use serde::{Deserialize, Serialize};

use crate::building::PieceId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeployableId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeployableKind {
    StorageBox,
    Workbench,
    Campfire,
    Furnace,
    SleepingBag,
    WoodenDoor,
    MetalDoor,
    /// Holds a dead player's belongings; not placeable.
    LootBag,
    /// World-owned crate in a ruin; refilled by the server, indestructible.
    LootCrate,
    /// Learn recipes: slot 0 holds the item to study, slot 1 the scrap.
    ResearchTable,
    /// Collects rain (litres kept in `fuel_left`); players drink from it.
    RainBarrel,
    /// Bigger wooden storage.
    LargeBox,
    /// Stands on a building floor; using it (dis)authorises you on that building.
    ToolCupboard,
    /// Raised garden bed for rain-fed crops.
    PlanterBox,
}

impl DeployableKind {
    pub const ALL: [DeployableKind; 14] = [
        DeployableKind::StorageBox,
        DeployableKind::Workbench,
        DeployableKind::Campfire,
        DeployableKind::Furnace,
        DeployableKind::SleepingBag,
        DeployableKind::WoodenDoor,
        DeployableKind::MetalDoor,
        DeployableKind::LootBag,
        DeployableKind::LootCrate,
        DeployableKind::ResearchTable,
        DeployableKind::RainBarrel,
        DeployableKind::LargeBox,
        DeployableKind::ToolCupboard,
        DeployableKind::PlanterBox,
    ];

    /// The item that places this deployable (matches `deploys` in items.ron).
    pub fn item_id(self) -> &'static str {
        match self {
            DeployableKind::StorageBox => "storage_box",
            DeployableKind::Workbench => "workbench",
            DeployableKind::Campfire => "campfire",
            DeployableKind::Furnace => "furnace",
            DeployableKind::SleepingBag => "sleeping_bag",
            DeployableKind::WoodenDoor => "wooden_door",
            DeployableKind::MetalDoor => "metal_door",
            DeployableKind::LootBag => "loot_bag",
            DeployableKind::LootCrate => "loot_crate",
            DeployableKind::ResearchTable => "research_table",
            DeployableKind::RainBarrel => "rain_barrel",
            DeployableKind::LargeBox => "large_box",
            DeployableKind::ToolCupboard => "tool_cupboard",
            DeployableKind::PlanterBox => "planter_box",
        }
    }

    /// True for kinds that are placed from an item.
    pub fn placeable(self) -> bool {
        !matches!(self, DeployableKind::LootBag | DeployableKind::LootCrate)
    }

    /// World objects nobody can damage or destroy.
    pub fn indestructible(self) -> bool {
        self == DeployableKind::LootCrate
    }

    pub fn from_item(id: &str) -> Option<Self> {
        Self::ALL.into_iter().filter(|k| k.placeable()).find(|k| k.item_id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            DeployableKind::StorageBox => "Storage Box",
            DeployableKind::Workbench => "Workbench",
            DeployableKind::Campfire => "Campfire",
            DeployableKind::Furnace => "Furnace",
            DeployableKind::SleepingBag => "Sleeping Bag",
            DeployableKind::WoodenDoor => "Wooden Door",
            DeployableKind::MetalDoor => "Metal Door",
            DeployableKind::LootBag => "Belongings",
            DeployableKind::LootCrate => "Crate",
            DeployableKind::ResearchTable => "Research Table",
            DeployableKind::RainBarrel => "Rain Barrel",
            DeployableKind::LargeBox => "Large Wooden Box",
            DeployableKind::ToolCupboard => "Tool Cupboard",
            DeployableKind::PlanterBox => "Planter Box",
        }
    }

    pub fn is_door(self) -> bool {
        matches!(self, DeployableKind::WoodenDoor | DeployableKind::MetalDoor)
    }

    pub fn container_slots(self) -> usize {
        match self {
            DeployableKind::StorageBox => 18,
            DeployableKind::LootBag => 36,
            DeployableKind::LootCrate => 12,
            DeployableKind::ResearchTable => 2,
            DeployableKind::LargeBox => 36,
            DeployableKind::Campfire | DeployableKind::Furnace => 6,
            _ => 0,
        }
    }

    pub fn burns(self) -> bool {
        matches!(self, DeployableKind::Campfire | DeployableKind::Furnace)
    }

    pub fn max_health(self) -> f32 {
        match self {
            DeployableKind::StorageBox => 150.0,
            DeployableKind::Workbench => 300.0,
            DeployableKind::Campfire => 100.0,
            DeployableKind::Furnace => 500.0,
            DeployableKind::SleepingBag => 50.0,
            DeployableKind::WoodenDoor => 300.0,
            DeployableKind::MetalDoor => 800.0,
            DeployableKind::LootBag => 100.0,
            DeployableKind::LootCrate => 10_000.0,
            DeployableKind::ResearchTable => 400.0,
            DeployableKind::RainBarrel => 200.0,
            DeployableKind::LargeBox => 300.0,
            DeployableKind::ToolCupboard => 800.0,
            DeployableKind::PlanterBox => 250.0,
        }
    }

    /// Half extents of the collision box (local; base at y = 0).
    pub fn half_extents(self) -> Vec3 {
        match self {
            DeployableKind::StorageBox => Vec3::new(0.5, 0.35, 0.35),
            DeployableKind::Workbench => Vec3::new(0.9, 0.45, 0.45),
            DeployableKind::Campfire => Vec3::new(0.45, 0.15, 0.45),
            DeployableKind::Furnace => Vec3::new(0.6, 0.8, 0.6),
            DeployableKind::SleepingBag => Vec3::new(0.4, 0.08, 1.0),
            DeployableKind::WoodenDoor | DeployableKind::MetalDoor => Vec3::new(0.6, 1.1, 0.05),
            DeployableKind::LootBag => Vec3::new(0.35, 0.2, 0.35),
            DeployableKind::LootCrate => Vec3::new(0.55, 0.4, 0.4),
            DeployableKind::ResearchTable => Vec3::new(0.8, 0.45, 0.45),
            DeployableKind::RainBarrel => Vec3::new(0.4, 0.5, 0.4),
            DeployableKind::LargeBox => Vec3::new(0.8, 0.45, 0.45),
            DeployableKind::ToolCupboard => Vec3::new(0.45, 0.95, 0.3),
            DeployableKind::PlanterBox => Vec3::new(0.9, 0.35, 0.6),
        }
    }

    /// Warmth (degrees Celsius) given to players within `HEAT_RADIUS` while lit.
    pub fn heat(self) -> f32 {
        match self {
            DeployableKind::Campfire => 18.0,
            DeployableKind::Furnace => 10.0,
            _ => 0.0,
        }
    }
}

pub const HEAT_RADIUS: f32 = 4.5;
/// Most identities a building's authorisation list holds.
pub const MAX_AUTHORISED: usize = 16;
/// Rain barrel capacity in litres.
pub const BARREL_CAPACITY: f32 = 100.0;
/// Litres a barrel gathers per second in full rain.
pub const BARREL_FILL_RATE: f32 = 0.25;
/// Litres (= thirst points) drunk per use.
pub const BARREL_SIP: f32 = 25.0;
/// Workbench recipes are available within this distance of a workbench.
pub const STATION_RADIUS: f32 = 4.0;
/// A berry crop reaches harvest after two minutes of watered growth.
pub const BERRY_GROWTH_SECS: f32 = 120.0;
pub const MUSHROOM_GROWTH_SECS: f32 = 150.0;
pub const HEMP_GROWTH_SECS: f32 = 160.0;
/// A planter collects rain like a shallow barrel.
pub const PLANTER_RAIN_RATE: f32 = 0.25;
pub const PLANTER_WATER_CAPACITY: f32 = 30.0;
pub const PLANTER_WATER_USE_RATE: f32 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CropKind {
    RedBerry,
    Mushroom,
    Hemp,
}

impl CropKind {
    pub const ALL: [CropKind; 3] = [CropKind::RedBerry, CropKind::Mushroom, CropKind::Hemp];

    pub fn seed_item(self) -> &'static str {
        match self {
            CropKind::RedBerry => "berry_seed",
            CropKind::Mushroom => "mushroom_spore",
            CropKind::Hemp => "hemp_seed",
        }
    }

    pub fn from_seed_item(item: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.seed_item() == item)
    }

    pub fn label(self) -> &'static str {
        match self {
            CropKind::RedBerry => "red berries",
            CropKind::Mushroom => "mushrooms",
            CropKind::Hemp => "hemp",
        }
    }

    pub fn growth_secs(self) -> f32 {
        match self {
            CropKind::RedBerry => BERRY_GROWTH_SECS,
            CropKind::Mushroom => MUSHROOM_GROWTH_SECS,
            CropKind::Hemp => HEMP_GROWTH_SECS,
        }
    }

    pub fn harvest(self) -> [(&'static str, u16); 2] {
        match self {
            CropKind::RedBerry => [("red_berries", 6), ("berry_seed", 2)],
            CropKind::Mushroom => [("mushroom", 4), ("mushroom_spore", 2)],
            CropKind::Hemp => [("cloth", 8), ("hemp_seed", 2)],
        }
    }
}

/// Server-authoritative planted crop state; moisture and growth are saved with its planter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CropState {
    pub kind: CropKind,
    pub growth_secs: f32,
    pub moisture: f32,
}

impl CropState {
    pub fn new(kind: CropKind) -> Self {
        Self { kind, growth_secs: 0.0, moisture: 0.0 }
    }

    /// Growth stage 0–3; stage 3 is ready to harvest.
    pub fn stage(self) -> u8 {
        let duration = self.kind.growth_secs();
        if self.growth_secs >= duration {
            3
        } else if self.growth_secs >= duration * 2.0 / 3.0 {
            2
        } else if self.growth_secs >= duration / 3.0 {
            1
        } else {
            0
        }
    }

    pub fn ready(self) -> bool {
        self.stage() == 3
    }

    /// Adds rainwater, then advances only for the time supported by available moisture.
    /// Returns true when the visible growth stage changes.
    pub fn advance(&mut self, dt: f32, rain: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 {
            return false;
        }
        let old_stage = self.stage();
        if !self.growth_secs.is_finite() {
            self.growth_secs = 0.0;
        }
        if !self.moisture.is_finite() {
            self.moisture = 0.0;
        }
        let growth_duration = self.kind.growth_secs();
        self.growth_secs = self.growth_secs.clamp(0.0, growth_duration);
        self.moisture = self.moisture.clamp(0.0, PLANTER_WATER_CAPACITY);
        let rain = if rain.is_finite() { rain.clamp(0.0, 1.0) } else { 0.0 };
        self.moisture = (self.moisture + rain * PLANTER_RAIN_RATE * dt).min(PLANTER_WATER_CAPACITY);
        if self.moisture > 0.0 && self.growth_secs < growth_duration {
            let grown = dt.min(self.moisture / PLANTER_WATER_USE_RATE);
            self.growth_secs = (self.growth_secs + grown).min(growth_duration);
            self.moisture = (self.moisture - grown * PLANTER_WATER_USE_RATE).max(0.0);
        }
        old_stage != self.stage()
    }
}

/// A placed object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deployable {
    pub id: DeployableId,
    pub kind: DeployableKind,
    /// Base position.
    pub position: Vec3,
    pub yaw: f32,
    pub owner: String,
    pub health: f32,
    #[serde(default)]
    pub container: Option<Inventory>,
    /// Burning (fires/furnaces) or open (doors).
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub fuel_left: f32,
    #[serde(default)]
    pub process_timer: f32,
    #[serde(default)]
    pub wood_burnt: u32,
    /// Doors are mounted in a doorway piece.
    #[serde(default)]
    pub attached_to: Option<PieceId>,
    /// Planted crop, if this is a planter box. Missing in older saves and protocol versions.
    #[serde(default)]
    pub crop: Option<CropState>,
}

impl Deployable {
    pub fn new(id: DeployableId, kind: DeployableKind, position: Vec3, yaw: f32, owner: &str) -> Self {
        let slots = kind.container_slots();
        Self {
            id,
            kind,
            position,
            yaw,
            owner: owner.to_string(),
            health: kind.max_health(),
            container: (slots > 0).then(|| Inventory::new(slots)),
            active: false,
            fuel_left: 0.0,
            process_timer: 0.0,
            wood_burnt: 0,
            attached_to: None,
            crop: None,
        }
    }

    /// Collision shape (closed doors block, open doors swing out of the way).
    pub fn shape(&self) -> Option<Shape> {
        let half = self.kind.half_extents();
        if matches!(self.kind, DeployableKind::SleepingBag | DeployableKind::Campfire | DeployableKind::LootBag) {
            return None;
        }
        if self.kind.is_door() {
            let yaw = if self.active { self.yaw + std::f32::consts::FRAC_PI_2 } else { self.yaw };
            // Hinged at one side: an open door swings 90 degrees around its hinge.
            let hinge_offset = if self.active {
                let (s, c) = (self.yaw.sin(), self.yaw.cos());
                // Hinge at local x = -0.6; open door centre is 0.6 along the swing direction.
                Vec3::new(-0.6 * c, 0.0, 0.6 * s) + Vec3::new(0.6 * s, 0.0, 0.6 * c) * -1.0
            } else {
                Vec3::ZERO
            };
            return Some(Shape::Box { center: self.position + hinge_offset + Vec3::Y * half.y, half, yaw });
        }
        Some(Shape::Box { center: self.position + Vec3::Y * half.y, half, yaw: self.yaw })
    }
}

/// A conversion performed by a burning deployable.
#[derive(Clone, Copy, Debug)]
pub struct Process {
    pub station: DeployableKind,
    pub input: &'static str,
    pub output: &'static str,
    pub seconds: f32,
}

/// Smelting and cooking table.
pub const PROCESSES: &[Process] = &[
    Process { station: DeployableKind::Furnace, input: "metal_ore", output: "metal_fragments", seconds: 2.0 },
    Process { station: DeployableKind::Furnace, input: "sulfur_ore", output: "sulfur", seconds: 1.5 },
    Process { station: DeployableKind::Campfire, input: "raw_meat", output: "cooked_meat", seconds: 8.0 },
    Process { station: DeployableKind::Furnace, input: "raw_meat", output: "cooked_meat", seconds: 6.0 },
];

/// Seconds of burn time per unit of fuel.
fn fuel_value(reg: &ItemRegistry, item: corrosion_items::ItemId) -> f32 {
    reg.get(item).fuel
}

/// Advances a burning deployable by `dt`. Returns true if its container changed.
pub fn tick_burning(d: &mut Deployable, reg: &ItemRegistry, dt: f32) -> bool {
    if !d.kind.burns() || !d.active {
        return false;
    }
    let Some(inv) = d.container.as_mut() else { return false };
    let mut changed = false;
    d.fuel_left -= dt;
    if d.fuel_left <= 0.0 {
        // Consume the next unit of fuel.
        let fuel = inv.slots.iter().flatten().map(|s| s.item).find(|i| fuel_value(reg, *i) > 0.0);
        match fuel {
            Some(item) => {
                inv.remove(item, 1);
                d.fuel_left += fuel_value(reg, item);
                changed = true;
                if reg.get(item).id == "wood" {
                    d.wood_burnt += 1;
                    // Furnaces leave charcoal behind.
                    if d.kind == DeployableKind::Furnace
                        && d.wood_burnt.is_multiple_of(2)
                        && let Some(charcoal) = reg.id("charcoal")
                    {
                        let _ = inv.add(reg, ItemStack::new(charcoal, 1));
                    }
                }
            }
            None => {
                d.active = false;
                d.fuel_left = 0.0;
                d.process_timer = 0.0;
                return true;
            }
        }
    }
    // Process the first convertible input.
    let next = PROCESSES.iter().find(|p| p.station == d.kind && reg.id(p.input).is_some_and(|i| inv.count(i) > 0));
    match next {
        Some(p) => {
            d.process_timer += dt;
            if d.process_timer >= p.seconds {
                d.process_timer -= p.seconds;
                let (input, output) = (reg.id(p.input), reg.id(p.output));
                if let (Some(input), Some(output)) = (input, output)
                    && inv.space_for(reg, output) > 0
                {
                    inv.remove(input, 1);
                    let _ = inv.add(reg, ItemStack::new(output, 1));
                    changed = true;
                }
            }
        }
        None => d.process_timer = 0.0,
    }
    changed
}

/// True if the deployable has something it can burn.
pub fn has_fuel(d: &Deployable, reg: &ItemRegistry) -> bool {
    d.fuel_left > 0.0 || d.container.as_ref().is_some_and(|inv| inv.slots.iter().flatten().any(|s| fuel_value(reg, s.item) > 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn furnace(reg: &ItemRegistry) -> Deployable {
        let mut d = Deployable::new(DeployableId(1), DeployableKind::Furnace, Vec3::ZERO, 0.0, "me");
        let inv = d.container.as_mut().unwrap();
        inv.add(reg, ItemStack::new(reg.expect_id("wood"), 10));
        inv.add(reg, ItemStack::new(reg.expect_id("metal_ore"), 5));
        d.active = true;
        d
    }

    #[test]
    fn every_deployable_item_exists() {
        let reg = ItemRegistry::builtin();
        for k in DeployableKind::ALL.into_iter().filter(|k| k.placeable()) {
            let id = reg.id(k.item_id()).unwrap_or_else(|| panic!("missing item {}", k.item_id()));
            assert_eq!(reg.get(id).deploys.as_deref(), Some(k.item_id()));
        }
    }

    #[test]
    fn furnace_smelts_ore_and_burns_wood() {
        let reg = ItemRegistry::builtin();
        let mut d = furnace(&reg);
        for _ in 0..(12 * 10) {
            tick_burning(&mut d, &reg, 0.1);
        }
        let inv = d.container.as_ref().unwrap();
        assert_eq!(inv.count(reg.expect_id("metal_fragments")), 5);
        assert_eq!(inv.count(reg.expect_id("metal_ore")), 0);
        // 12 s of burning at 4 s per wood = 3 wood.
        assert_eq!(inv.count(reg.expect_id("wood")), 7);
        assert!(inv.count(reg.expect_id("charcoal")) >= 1);
    }

    #[test]
    fn fire_goes_out_without_fuel() {
        let reg = ItemRegistry::builtin();
        let mut d = Deployable::new(DeployableId(2), DeployableKind::Campfire, Vec3::ZERO, 0.0, "me");
        d.container.as_mut().unwrap().add(&reg, ItemStack::new(reg.expect_id("wood"), 1));
        d.active = true;
        for _ in 0..100 {
            tick_burning(&mut d, &reg, 0.1);
        }
        assert!(!d.active, "fire should burn out after its only log");
        assert!(!has_fuel(&d, &reg));
    }

    #[test]
    fn closed_doors_block_and_open_doors_rotate() {
        let mut d = Deployable::new(DeployableId(3), DeployableKind::WoodenDoor, Vec3::ZERO, 0.0, "me");
        let closed = d.shape().unwrap();
        d.active = true;
        let open = d.shape().unwrap();
        assert_ne!(closed, open);
    }

    #[test]
    fn crops_require_water_and_advance_through_harvest_stages() {
        let mut crop = CropState::new(CropKind::RedBerry);
        assert!(!crop.advance(40.0, 0.0));
        assert_eq!(crop.growth_secs, 0.0, "dry crops should wait for rain");
        assert!(crop.advance(40.0, 1.0));
        assert_eq!(crop.stage(), 1);
        assert!(crop.advance(40.0, 1.0));
        assert_eq!(crop.stage(), 2);
        assert!(crop.advance(40.0, 1.0));
        assert!(crop.ready());
        assert_eq!(crop.kind.harvest(), [("red_berries", 6), ("berry_seed", 2)]);
    }

    #[test]
    fn mushroom_spores_grow_in_rain_and_return_spores() {
        let mut crop = CropState::new(CropKind::Mushroom);
        assert_eq!(CropKind::from_seed_item("mushroom_spore"), Some(CropKind::Mushroom));
        assert!(!crop.advance(60.0, 0.0));
        assert_eq!(crop.growth_secs, 0.0, "dry spores should not grow");
        assert!(crop.advance(50.0, 1.0));
        assert_eq!(crop.stage(), 1);
        assert!(crop.advance(50.0, 1.0));
        assert_eq!(crop.stage(), 2);
        assert!(crop.advance(50.0, 1.0));
        assert!(crop.ready());
        assert_eq!(crop.kind.harvest(), [("mushroom", 4), ("mushroom_spore", 2)]);
    }

    #[test]
    fn hemp_seeds_grow_in_rain_and_return_fiber_and_seeds() {
        let mut crop = CropState::new(CropKind::Hemp);
        assert_eq!(CropKind::from_seed_item("hemp_seed"), Some(CropKind::Hemp));
        assert!(!crop.advance(60.0, 0.0));
        assert_eq!(crop.growth_secs, 0.0);
        assert!(crop.advance(60.0, 1.0));
        assert_eq!(crop.stage(), 1);
        assert!(crop.advance(60.0, 1.0));
        assert_eq!(crop.stage(), 2);
        assert!(crop.advance(40.0, 1.0));
        assert!(crop.ready());
        assert_eq!(crop.kind.harvest(), [("cloth", 8), ("hemp_seed", 2)]);
    }

    #[test]
    fn old_deployable_records_default_to_no_crop() {
        #[derive(Serialize)]
        struct VersionThreeDeployable {
            id: DeployableId,
            kind: DeployableKind,
            position: Vec3,
            yaw: f32,
            owner: String,
            health: f32,
            container: Option<Inventory>,
            active: bool,
            fuel_left: f32,
            process_timer: f32,
            wood_burnt: u32,
            attached_to: Option<PieceId>,
        }
        let current = Deployable::new(DeployableId(1), DeployableKind::StorageBox, Vec3::ZERO, 0.0, "old-save");
        let old = ron::to_string(&VersionThreeDeployable {
            id: current.id,
            kind: current.kind,
            position: current.position,
            yaw: current.yaw,
            owner: current.owner,
            health: current.health,
            container: current.container,
            active: current.active,
            fuel_left: current.fuel_left,
            process_timer: current.process_timer,
            wood_burnt: current.wood_burnt,
            attached_to: current.attached_to,
        })
        .unwrap();
        let d: Deployable = ron::from_str(&old).unwrap();
        assert_eq!(d.crop, None);
    }
}
