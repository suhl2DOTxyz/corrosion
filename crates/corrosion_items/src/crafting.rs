//! Data-driven recipes and the per-player crafting queue.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::def::{ItemId, ItemRegistry, RegistryError, fnv1a};
use crate::inventory::{ItemStack, PlayerInventory};

/// Crafting station required by a recipe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Station {
    /// Craftable anywhere, by hand.
    #[default]
    Hand,
    /// Requires standing near a workbench.
    Workbench,
}

impl Station {
    pub fn label(self) -> &'static str {
        match self {
            Station::Hand => "Hand",
            Station::Workbench => "Workbench",
        }
    }
}

/// How a recipe becomes available to a player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unlock {
    /// Known from the start.
    #[default]
    Default,
    /// Must be learned (researched) first.
    Research,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct RecipeSource {
    id: String,
    output: String,
    #[serde(default = "one")]
    amount: u16,
    inputs: Vec<(String, u32)>,
    time: f32,
    #[serde(default)]
    station: Station,
    #[serde(default)]
    unlock: Unlock,
    /// Scrap needed to learn a Research recipe (0 = default cost).
    #[serde(default)]
    research: u16,
}

fn one() -> u16 {
    1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RecipeId(pub u16);

/// A resolved recipe.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub id: RecipeId,
    pub name: String,
    pub output: ItemId,
    pub amount: u16,
    pub inputs: Vec<(ItemId, u32)>,
    pub time: f32,
    pub station: Station,
    pub unlock: Unlock,
    /// Scrap needed to learn it (0 for recipes known from the start).
    pub research_cost: u16,
}

#[derive(Clone, Debug)]
pub struct RecipeBook {
    recipes: Vec<Recipe>,
    by_name: HashMap<String, RecipeId>,
    checksum: u64,
}

impl RecipeBook {
    pub fn from_ron(text: &str, items: &ItemRegistry) -> Result<Self, RegistryError> {
        let src: Vec<RecipeSource> = ron::from_str(text).map_err(|e| RegistryError::Parse(e.to_string()))?;
        let mut recipes = Vec::new();
        let mut by_name = HashMap::new();
        for (i, r) in src.into_iter().enumerate() {
            let item = |name: &str| items.id(name).ok_or_else(|| RegistryError::Invalid(format!("recipe '{}' uses unknown item '{name}'", r.id)));
            let id = RecipeId(i as u16);
            if by_name.insert(r.id.clone(), id).is_some() {
                return Err(RegistryError::Duplicate(r.id));
            }
            if r.inputs.is_empty() || r.time < 0.0 || r.amount == 0 {
                return Err(RegistryError::Invalid(format!("recipe '{}' is malformed", r.id)));
            }
            recipes.push(Recipe {
                id,
                output: item(&r.output)?,
                amount: r.amount,
                inputs: r.inputs.iter().map(|(n, c)| item(n).map(|i| (i, *c))).collect::<Result<_, _>>()?,
                time: r.time,
                station: r.station,
                unlock: r.unlock,
                research_cost: if r.unlock == Unlock::Research { if r.research == 0 { 40 } else { r.research } } else { 0 },
                name: r.id,
            });
        }
        Ok(Self { recipes, by_name, checksum: fnv1a(text.as_bytes()) })
    }

    pub fn builtin(items: &ItemRegistry) -> Self {
        Self::from_ron(crate::BUILTIN_RECIPES, items).expect("built-in recipes.ron is valid")
    }

    pub fn get(&self, id: RecipeId) -> Option<&Recipe> {
        self.recipes.get(id.0 as usize)
    }

    pub fn id(&self, name: &str) -> Option<RecipeId> {
        self.by_name.get(name).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Recipe> {
        self.recipes.iter()
    }

    pub fn checksum(&self) -> u64 {
        self.checksum
    }

    /// The research-locked recipe that crafts `item`, if any.
    pub fn research_for(&self, item: crate::ItemId) -> Option<&Recipe> {
        self.recipes.iter().find(|r| r.output == item && r.unlock == Unlock::Research)
    }

    /// Recipes known to a player by default.
    pub fn default_known(&self) -> HashSet<RecipeId> {
        self.recipes.iter().filter(|r| r.unlock == Unlock::Default).map(|r| r.id).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftError {
    UnknownRecipe,
    NotLearned,
    MissingStation(Station),
    MissingIngredients,
    QueueFull,
    InvalidCount,
}

impl std::fmt::Display for CraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CraftError::UnknownRecipe => write!(f, "Unknown recipe"),
            CraftError::NotLearned => write!(f, "You have not learned this recipe"),
            CraftError::MissingStation(s) => write!(f, "Requires a {}", s.label()),
            CraftError::MissingIngredients => write!(f, "Not enough resources"),
            CraftError::QueueFull => write!(f, "Crafting queue is full"),
            CraftError::InvalidCount => write!(f, "Invalid amount"),
        }
    }
}

/// One queued crafting order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CraftJob {
    pub job: u32,
    pub recipe: RecipeId,
    /// Items (batches) still to be produced.
    pub remaining: u16,
    /// Seconds spent on the current batch.
    pub progress: f32,
}

pub const MAX_QUEUE: usize = 8;

/// A player's crafting queue. Ingredients are taken when a job is queued and
/// refunded for unfinished batches when it is cancelled.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CraftQueue {
    pub jobs: VecDeque<CraftJob>,
    next_job: u32,
}

impl CraftQueue {
    /// Maximum number of batches the inventory can pay for.
    pub fn max_affordable(recipe: &Recipe, inv: &PlayerInventory) -> u32 {
        recipe.inputs.iter().map(|(item, n)| inv.count(*item) / (*n).max(1)).min().unwrap_or(0)
    }

    pub fn check(
        book: &RecipeBook,
        recipe: RecipeId,
        count: u16,
        inv: &PlayerInventory,
        known: &HashSet<RecipeId>,
        stations: &[Station],
    ) -> Result<(), CraftError> {
        let r = book.get(recipe).ok_or(CraftError::UnknownRecipe)?;
        if count == 0 || count > 100 {
            return Err(CraftError::InvalidCount);
        }
        if !known.contains(&recipe) {
            return Err(CraftError::NotLearned);
        }
        if r.station != Station::Hand && !stations.contains(&r.station) {
            return Err(CraftError::MissingStation(r.station));
        }
        if Self::max_affordable(r, inv) < count as u32 {
            return Err(CraftError::MissingIngredients);
        }
        Ok(())
    }

    /// Queues `count` batches, removing the ingredients. Returns the job id.
    pub fn enqueue(
        &mut self,
        book: &RecipeBook,
        recipe: RecipeId,
        count: u16,
        inv: &mut PlayerInventory,
        known: &HashSet<RecipeId>,
        stations: &[Station],
    ) -> Result<u32, CraftError> {
        if self.jobs.len() >= MAX_QUEUE {
            return Err(CraftError::QueueFull);
        }
        Self::check(book, recipe, count, inv, known, stations)?;
        let r = book.get(recipe).ok_or(CraftError::UnknownRecipe)?;
        for (item, n) in &r.inputs {
            let removed = inv.remove(*item, n * count as u32);
            debug_assert_eq!(removed, n * count as u32);
        }
        self.next_job = self.next_job.wrapping_add(1);
        let job = self.next_job;
        self.jobs.push_back(CraftJob { job, recipe, remaining: count, progress: 0.0 });
        Ok(job)
    }

    /// Cancels a job and returns the refunded ingredients.
    pub fn cancel(&mut self, book: &RecipeBook, job: u32) -> Vec<ItemStack> {
        let Some(pos) = self.jobs.iter().position(|j| j.job == job) else { return Vec::new() };
        let j = self.jobs.remove(pos).expect("position is valid");
        let Some(r) = book.get(j.recipe) else { return Vec::new() };
        r.inputs
            .iter()
            .map(|(item, n)| (*item, n * j.remaining as u32))
            .flat_map(|(item, total)| split_into_stacks(item, total))
            .collect()
    }

    /// Advances the front job. Returns finished output stacks.
    pub fn tick(&mut self, book: &RecipeBook, dt: f32) -> Vec<ItemStack> {
        let mut out = Vec::new();
        let mut budget = dt;
        while budget > 0.0 {
            let Some(front) = self.jobs.front_mut() else { break };
            let Some(r) = book.get(front.recipe) else {
                self.jobs.pop_front();
                continue;
            };
            let need = r.time - front.progress;
            if budget < need {
                front.progress += budget;
                break;
            }
            budget -= need.max(0.0);
            front.progress = 0.0;
            front.remaining -= 1;
            out.push(ItemStack::new(r.output, r.amount));
            if front.remaining == 0 {
                self.jobs.pop_front();
            }
        }
        out
    }
}

fn split_into_stacks(item: ItemId, total: u32) -> Vec<ItemStack> {
    let mut v = Vec::new();
    let mut left = total;
    while left > 0 {
        let n = left.min(u16::MAX as u32) as u16;
        v.push(ItemStack::new(item, n));
        left -= n as u32;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (ItemRegistry, RecipeBook) {
        let items = ItemRegistry::builtin();
        let book = RecipeBook::builtin(&items);
        (items, book)
    }

    #[test]
    fn builtin_data_is_consistent() {
        let (items, book) = setup();
        assert!(items.len() > 30);
        assert!(book.iter().count() > 10);
        // Every recipe output must be a real item and inputs must exist.
        for r in book.iter() {
            assert!(items.try_get(r.output).is_some());
            assert!(r.inputs.iter().all(|(i, n)| items.try_get(*i).is_some() && *n > 0));
        }
    }

    #[test]
    fn crafting_consumes_ingredients_and_produces_output_after_time() {
        let (items, book) = setup();
        let mut inv = PlayerInventory::default();
        let wood = items.expect_id("wood");
        let stone = items.expect_id("stone");
        inv.add(&items, ItemStack::new(wood, 500));
        inv.add(&items, ItemStack::new(stone, 500));
        let recipe = book.id("stone_hatchet").unwrap();
        let r = book.get(recipe).unwrap().clone();
        let known = book.default_known();
        let mut q = CraftQueue::default();
        q.enqueue(&book, recipe, 2, &mut inv, &known, &[]).unwrap();
        let wood_cost: u32 = r.inputs.iter().filter(|(i, _)| *i == wood).map(|(_, n)| n * 2).sum();
        assert_eq!(inv.count(wood), 500 - wood_cost);

        assert!(q.tick(&book, r.time * 0.5).is_empty());
        let out = q.tick(&book, r.time * 0.6);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].item, r.output);
        let out = q.tick(&book, r.time * 10.0);
        assert_eq!(out.len(), 1);
        assert!(q.jobs.is_empty());
    }

    #[test]
    fn cancel_refunds_unfinished_batches() {
        let (items, book) = setup();
        let mut inv = PlayerInventory::default();
        let cloth = items.expect_id("cloth");
        inv.add(&items, ItemStack::new(cloth, 100));
        let recipe = book.id("bandage").unwrap();
        let r = book.get(recipe).unwrap().clone();
        let known = book.default_known();
        let mut q = CraftQueue::default();
        let job = q.enqueue(&book, recipe, 3, &mut inv, &known, &[]).unwrap();
        let produced = q.tick(&book, r.time + 0.01);
        assert_eq!(produced.len(), 1);
        for s in q.cancel(&book, job) {
            inv.add(&items, s);
        }
        let per = r.inputs.iter().find(|(i, _)| *i == cloth).unwrap().1;
        assert_eq!(inv.count(cloth), 100 - per);
    }

    #[test]
    fn crafting_rejects_missing_resources_station_and_unknown_recipes() {
        let (items, book) = setup();
        let mut inv = PlayerInventory::default();
        let known = book.default_known();
        let mut q = CraftQueue::default();
        let hatchet = book.id("stone_hatchet").unwrap();
        assert_eq!(q.enqueue(&book, hatchet, 1, &mut inv, &known, &[]), Err(CraftError::MissingIngredients));
        if let Some(wb) = book.iter().find(|r| r.station == Station::Workbench) {
            for (i, n) in &wb.inputs {
                inv.add(&items, ItemStack::new(*i, (*n).min(1000) as u16));
            }
            let mut known_all = known.clone();
            known_all.insert(wb.id);
            assert_eq!(q.enqueue(&book, wb.id, 1, &mut inv, &known_all, &[]), Err(CraftError::MissingStation(Station::Workbench)));
        }
        let none = HashSet::new();
        assert_eq!(q.enqueue(&book, hatchet, 1, &mut inv, &none, &[]), Err(CraftError::NotLearned));
    }
}
