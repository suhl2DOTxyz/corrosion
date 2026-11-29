//! Items, inventories and crafting.
//!
//! Item and recipe definitions are data (`assets/data/*.ron`) embedded into
//! the binary at compile time, so client and server always agree. A server
//! can override them at runtime for modding (see [`GameData::load`]).

pub mod crafting;
pub mod def;
pub mod inventory;

pub use crafting::{CraftError, CraftJob, CraftQueue, Recipe, RecipeBook, RecipeId, Station};
pub use def::{ItemCategory, ItemDef, ItemId, ItemRegistry, WearSlot};
pub use inventory::{ContainerId, Inventory, ItemStack, PlayerInventory, SlotRef};

/// Built-in item definitions.
pub const BUILTIN_ITEMS: &str = include_str!("../../../assets/data/items.ron");
/// Built-in recipes.
pub const BUILTIN_RECIPES: &str = include_str!("../../../assets/data/recipes.ron");

/// Items and recipes together.
#[derive(Clone, Debug)]
pub struct GameData {
    pub items: ItemRegistry,
    pub recipes: RecipeBook,
}

impl GameData {
    /// The built-in data set.
    pub fn builtin() -> Self {
        let items = ItemRegistry::builtin();
        let recipes = RecipeBook::builtin(&items);
        Self { items, recipes }
    }

    /// Loads `items.ron` and `recipes.ron` from a directory (for mods), falling
    /// back to the built-in files for any that are missing.
    pub fn load(dir: Option<&std::path::Path>) -> Result<Self, def::RegistryError> {
        let read = |name: &str, builtin: &str| -> String {
            dir.and_then(|d| std::fs::read_to_string(d.join(name)).ok()).unwrap_or_else(|| builtin.to_string())
        };
        let items = ItemRegistry::from_ron(&read("items.ron", BUILTIN_ITEMS))?;
        let recipes = RecipeBook::from_ron(&read("recipes.ron", BUILTIN_RECIPES), &items)?;
        Ok(Self { items, recipes })
    }

    /// Combined checksum; the server sends it so clients can detect mismatched data.
    pub fn checksum(&self) -> u64 {
        self.items.checksum() ^ self.recipes.checksum().rotate_left(17)
    }
}
