//! Data-driven item definitions loaded from RON.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Compact runtime item id: index into the [`ItemRegistry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemCategory {
    Resource,
    Tool,
    Weapon,
    Ammo,
    Clothing,
    Food,
    Medical,
    Construction,
    Deployable,
    Component,
}

impl ItemCategory {
    pub fn label(self) -> &'static str {
        match self {
            ItemCategory::Resource => "Resource",
            ItemCategory::Tool => "Tool",
            ItemCategory::Weapon => "Weapon",
            ItemCategory::Ammo => "Ammunition",
            ItemCategory::Clothing => "Clothing",
            ItemCategory::Food => "Food",
            ItemCategory::Medical => "Medical",
            ItemCategory::Construction => "Construction",
            ItemCategory::Deployable => "Deployable",
            ItemCategory::Component => "Component",
        }
    }
}

/// What a tool or weapon is good at gathering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GatherMaterial {
    Wood,
    Stone,
    Flesh,
}

/// Melee/gathering stats of a held item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeleeDef {
    /// Damage dealt to creatures and players per hit.
    pub damage: f32,
    /// Seconds between swings.
    pub swing_time: f32,
    /// Reach in metres.
    pub range: f32,
    /// Damage dealt to wood resource nodes per hit.
    #[serde(default)]
    pub wood: f32,
    /// Damage dealt to stone/ore nodes per hit.
    #[serde(default)]
    pub stone: f32,
    /// Yield multiplier when harvesting corpses.
    #[serde(default)]
    pub flesh: f32,
    /// Durability lost per hit (fraction of 1.0).
    #[serde(default)]
    pub wear_per_hit: f32,
}

impl MeleeDef {
    pub fn gather_power(&self, material: GatherMaterial) -> f32 {
        match material {
            GatherMaterial::Wood => self.wood,
            GatherMaterial::Stone => self.stone,
            GatherMaterial::Flesh => self.flesh,
        }
    }
}

/// Thrown explosive stats.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThrowDef {
    /// Damage at the centre of the blast.
    pub damage: f32,
    /// Blast radius in metres.
    pub radius: f32,
    /// Seconds from throwing to the explosion.
    pub fuse: f32,
    /// Throw speed in m/s.
    pub velocity: f32,
}

/// Ranged weapon stats.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RangedDef {
    pub ammo: String,
    pub damage: f32,
    /// Projectile launch speed in m/s.
    pub velocity: f32,
    /// Seconds between shots.
    pub fire_time: f32,
    pub reload_time: f32,
    pub magazine: u16,
    /// Cone half-angle of inaccuracy in degrees.
    #[serde(default)]
    pub spread: f32,
    #[serde(default)]
    pub wear_per_shot: f32,
    /// Projectiles per shot (shotguns fire several pellets).
    #[serde(default = "one_pellet")]
    pub pellets: u8,
}

fn one_pellet() -> u8 {
    1
}

/// Effects of eating, drinking or applying an item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConsumableDef {
    #[serde(default)]
    pub health: f32,
    /// Health restored gradually over a few seconds.
    #[serde(default)]
    pub heal_over_time: f32,
    #[serde(default)]
    pub hunger: f32,
    #[serde(default)]
    pub thirst: f32,
    #[serde(default)]
    pub radiation: f32,
    /// Stops bleeding.
    #[serde(default)]
    pub bandage: bool,
}

/// Equipment slot a wearable item occupies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WearSlot {
    Head,
    Torso,
    Legs,
    Feet,
    Hands,
    Back,
}

impl WearSlot {
    /// Order of the wear container.
    pub const ORDER: [WearSlot; 6] = [WearSlot::Head, WearSlot::Torso, WearSlot::Legs, WearSlot::Feet, WearSlot::Hands, WearSlot::Back];

    pub fn index(self) -> usize {
        Self::ORDER.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn label(self) -> &'static str {
        match self {
            WearSlot::Head => "Head",
            WearSlot::Torso => "Torso",
            WearSlot::Legs => "Legs",
            WearSlot::Feet => "Feet",
            WearSlot::Hands => "Hands",
            WearSlot::Back => "Back",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WearableDef {
    pub slot: WearSlot,
    /// Fraction of incoming physical damage absorbed (summed over worn items, capped).
    #[serde(default)]
    pub protection: f32,
    /// Degrees Celsius of cold protection.
    #[serde(default)]
    pub insulation: f32,
    #[serde(default)]
    pub radiation_protection: f32,
}

/// Simple vector icon description; drawn procedurally by the client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IconDef {
    /// Pictogram name, e.g. "log", "axe", "shirt".
    pub shape: String,
    /// sRGB primary colour.
    pub primary: (f32, f32, f32),
    /// sRGB secondary colour.
    #[serde(default = "default_secondary")]
    pub secondary: (f32, f32, f32),
}

fn default_secondary() -> (f32, f32, f32) {
    (0.55, 0.5, 0.45)
}

/// A single item type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: ItemCategory,
    #[serde(default = "one")]
    pub stack: u16,
    pub icon: IconDef,
    #[serde(default)]
    pub melee: Option<MeleeDef>,
    #[serde(default)]
    pub ranged: Option<RangedDef>,
    #[serde(default)]
    pub consumable: Option<ConsumableDef>,
    #[serde(default)]
    pub wearable: Option<WearableDef>,
    /// Id of the deployable or building action this item places.
    #[serde(default)]
    pub deploys: Option<String>,
    /// Thrown with the primary action (explosive charges).
    #[serde(default)]
    pub throwable: Option<ThrowDef>,
    /// True if the item has durability (condition) that wears down.
    #[serde(default)]
    pub durable: bool,
    /// Fuel value in seconds when burnt.
    #[serde(default)]
    pub fuel: f32,
}

fn one() -> u16 {
    1
}

/// All item types, indexed by [`ItemId`].
#[derive(Clone, Debug)]
pub struct ItemRegistry {
    defs: Vec<ItemDef>,
    by_name: HashMap<String, ItemId>,
    checksum: u64,
}

#[derive(Debug)]
pub enum RegistryError {
    Parse(String),
    Duplicate(String),
    Invalid(String),
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegistryError::Parse(e) => write!(f, "parse error: {e}"),
            RegistryError::Duplicate(id) => write!(f, "duplicate item id '{id}'"),
            RegistryError::Invalid(e) => write!(f, "invalid definition: {e}"),
        }
    }
}

impl std::error::Error for RegistryError {}

impl ItemRegistry {
    pub fn from_ron(text: &str) -> Result<Self, RegistryError> {
        let defs: Vec<ItemDef> = ron::from_str(text).map_err(|e| RegistryError::Parse(e.to_string()))?;
        Self::from_defs(defs, text)
    }

    fn from_defs(defs: Vec<ItemDef>, source: &str) -> Result<Self, RegistryError> {
        let mut by_name = HashMap::new();
        for (i, d) in defs.iter().enumerate() {
            if d.stack == 0 {
                return Err(RegistryError::Invalid(format!("'{}' has stack 0", d.id)));
            }
            if d.durable && d.stack != 1 {
                return Err(RegistryError::Invalid(format!("durable item '{}' must have stack 1", d.id)));
            }
            if by_name.insert(d.id.clone(), ItemId(i as u16)).is_some() {
                return Err(RegistryError::Duplicate(d.id.clone()));
            }
        }
        for d in &defs {
            if let Some(r) = &d.ranged
                && !by_name.contains_key(&r.ammo)
            {
                return Err(RegistryError::Invalid(format!("'{}' uses unknown ammo '{}'", d.id, r.ammo)));
            }
        }
        Ok(Self { defs, by_name, checksum: fnv1a(source.as_bytes()) })
    }

    /// The built-in item set shipped with the game.
    pub fn builtin() -> Self {
        Self::from_ron(crate::BUILTIN_ITEMS).expect("built-in items.ron is valid")
    }

    pub fn get(&self, id: ItemId) -> &ItemDef {
        &self.defs[id.0 as usize]
    }

    pub fn try_get(&self, id: ItemId) -> Option<&ItemDef> {
        self.defs.get(id.0 as usize)
    }

    pub fn id(&self, name: &str) -> Option<ItemId> {
        self.by_name.get(name).copied()
    }

    /// Like [`Self::id`] but panics with a helpful message; for ids known to exist.
    pub fn expect_id(&self, name: &str) -> ItemId {
        self.id(name).unwrap_or_else(|| panic!("unknown item '{name}'"))
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (ItemId, &ItemDef)> {
        self.defs.iter().enumerate().map(|(i, d)| (ItemId(i as u16), d))
    }

    /// Hash of the source data; client and server must agree.
    pub fn checksum(&self) -> u64 {
        self.checksum
    }

    pub fn max_stack(&self, id: ItemId) -> u16 {
        self.get(id).stack
    }
}

/// FNV-1a 64-bit; used for data checksums (not security).
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}
