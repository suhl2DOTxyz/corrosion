//! Server-side resources and components.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy::prelude::*;
use bevy_renet::renet::ClientId;
use corrosion_gameplay::building::Buildings;
use corrosion_gameplay::deployables::{Deployable, DeployableId};
use corrosion_gameplay::gathering::{NodeStates, NodeTable};
use corrosion_gameplay::structures::StructureIndex;
use corrosion_gameplay::movement::{MoveMode, MoveParams};
use corrosion_gameplay::survival::{SurvivalRules, Vitals};
use corrosion_items::{CraftQueue, GameData, ItemStack, PlayerInventory, RecipeId};
use corrosion_network::{ClientMessage, NetId};
use corrosion_shared::Vec3;
use corrosion_world::objects::ObjectId;
use corrosion_world::store::{ObjectStore, WorldCollision};
use corrosion_world::{WorldGen, WorldSettings};

use crate::config::ServerConfig;
use crate::persistence::{DroppedItemRecord, PlayerRecord};

/// The authoritative world.
#[derive(Resource)]
pub struct ServerState {
    pub config: ServerConfig,
    pub data: Arc<GameData>,
    pub node_table: NodeTable,
    pub generator: Arc<WorldGen>,
    pub objects: Arc<ObjectStore>,
    pub nodes: NodeStates,
    /// World age in seconds.
    pub clock: f64,
    /// In-game hour 0..24.
    pub time_of_day: f32,
    /// Current (smoothed) weather, replicated to clients.
    pub weather: corrosion_gameplay::weather::Weather,
    /// Admin override; `None` follows natural weather.
    pub weather_override: Option<corrosion_gameplay::weather::Weather>,
    /// Players that are not online right now, keyed by identity hex.
    pub offline_players: HashMap<String, PlayerRecord>,
    /// Ground items restored from the save during startup.
    pub saved_drops: Vec<DroppedItemRecord>,
    pub clients: HashMap<ClientId, Entity>,
    pub next_net_id: u32,
    pub last_save: f64,
    pub survival: SurvivalRules,
    pub move_params: MoveParams,
    pub tick: u64,
    pub buildings: Buildings,
    pub deployables: HashMap<DeployableId, Deployable>,
    pub next_deployable: u32,
    /// Collision index over buildings and deployables.
    pub structures: StructureIndex,
    /// Item stacks to spawn on the ground (queued by systems without `Commands`).
    pub pending_drops: Vec<(Vec3, ItemStack)>,
    /// Sleeping bag respawn cooldowns (world time when usable again).
    pub bag_ready_at: HashMap<DeployableId, f64>,
    /// Arrows and bullets in flight.
    pub projectiles: Vec<crate::combat::LiveProjectile>,
    /// Thrown explosive charges (flying or stuck, fuse burning).
    pub charges: Vec<crate::combat::LiveCharge>,
    pub next_charge: u32,
}

impl ServerState {
    pub fn new(config: ServerConfig, data: GameData) -> Self {
        let settings = WorldSettings { seed: config.world_seed, size: config.world_size };
        let generator = Arc::new(WorldGen::new(settings));
        let node_table = NodeTable::builtin(&data.items);
        Self {
            objects: Arc::new(ObjectStore::new(Arc::clone(&generator))),
            generator,
            node_table,
            data: Arc::new(data),
            nodes: NodeStates::default(),
            clock: 0.0,
            time_of_day: 8.0,
            weather: Default::default(),
            weather_override: None,
            offline_players: HashMap::new(),
            saved_drops: Vec::new(),
            clients: HashMap::new(),
            next_net_id: 1,
            last_save: 0.0,
            survival: SurvivalRules::default(),
            move_params: MoveParams::default(),
            tick: 0,
            buildings: Buildings::default(),
            deployables: HashMap::new(),
            next_deployable: 0,
            structures: StructureIndex::default(),
            pending_drops: Vec::new(),
            bag_ready_at: HashMap::new(),
            projectiles: Vec::new(),
            charges: Vec::new(),
            next_charge: 0,
            config,
        }
    }

    pub fn world_settings(&self) -> WorldSettings {
        self.generator.settings
    }

    pub fn alloc_net_id(&mut self) -> NetId {
        let id = NetId(self.next_net_id);
        self.next_net_id = self.next_net_id.wrapping_add(1).max(1);
        id
    }

    /// Runs `f` with an authoritative collision view of the world.
    pub fn with_collision<R>(&self, f: impl FnOnce(&WorldCollision) -> R) -> R {
        let nodes = &self.nodes;
        let is_removed = |id: ObjectId| nodes.is_depleted(id);
        let col = WorldCollision { generator: &self.generator, objects: &self.objects, is_removed: &is_removed, extra: Some(&self.structures) };
        f(&col)
    }

    /// 0 at night, 1 at midday (matches the client's sun model).
    pub fn daylight(&self) -> f32 {
        corrosion_gameplay::environment::daylight(self.time_of_day)
    }

    /// Air temperature at a position, including the day/night swing and weather.
    pub fn air_temperature(&self, p: Vec3) -> f32 {
        self.generator.base_temperature_c(p.x, p.z)
            - corrosion_gameplay::environment::NIGHT_COOLING_C * (1.0 - self.daylight())
            - self.weather.cooling_c()
    }

    /// The weather the world is heading towards (natural or admin override).
    pub fn target_weather(&self) -> corrosion_gameplay::weather::Weather {
        self.weather_override.unwrap_or_else(|| corrosion_gameplay::weather::natural(self.config.world_seed, self.clock, self.time_of_day))
    }

    /// Whether something built is overhead (a roof keeps the rain off).
    pub fn sheltered(&self, p: Vec3) -> bool {
        self.structures.raycast(p + Vec3::Y * 1.7, Vec3::Y, 30.0).is_some()
    }
}

/// A connected player.
#[derive(Component)]
pub struct ServerPlayer {
    pub client_id: ClientId,
    pub net_id: NetId,
    pub name: String,
    pub identity: String,
    pub session_start: f64,
    pub play_time_before: f64,
}

/// Authoritative physical state of a player.
#[derive(Component, Clone, Debug)]
pub struct Body {
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub mode: MoveMode,
    pub crouch: f32,
    pub sprinting: bool,
    pub jumped: bool,
    pub last_move_time: f64,
    pub last_seq: u32,
    /// Highest point since last on the ground (for fall damage).
    pub fall_peak: f32,
    pub last_teleport: f64,
    /// A rejected move is waiting for a (rate-limited) correction to be sent.
    pub correction_pending: bool,
    pub violations: f32,
    pub swing_until: f64,
}

impl Body {
    pub fn at(position: Vec3, yaw: f32, now: f64) -> Self {
        Self {
            position,
            velocity: Vec3::ZERO,
            yaw,
            pitch: 0.0,
            mode: MoveMode::Grounded,
            crouch: 0.0,
            sprinting: false,
            jumped: false,
            last_move_time: now,
            last_seq: 0,
            fall_peak: position.y,
            last_teleport: now - 1.0,
            correction_pending: false,
            violations: 0.0,
            swing_until: 0.0,
        }
    }

    pub fn eye(&self, params: &MoveParams) -> Vec3 {
        let eye = params.stand_eye + (params.crouch_eye - params.stand_eye) * self.crouch;
        self.position + Vec3::Y * eye
    }
}

/// Vitals plus what last hurt the player (for the death message).
#[derive(Component, Clone, Debug)]
pub struct PlayerVitals(pub Vitals, pub Option<String>);

#[derive(Component, Clone, Debug, Default)]
pub struct PlayerInv {
    pub inv: PlayerInventory,
    pub active: u8,
}

#[derive(Component, Clone, Debug, Default)]
pub struct PlayerCrafting {
    pub queue: CraftQueue,
    pub known: HashSet<RecipeId>,
}

/// What needs to be (re)sent to the owning client.
#[derive(Component, Default)]
pub struct SyncState {
    pub inventory: bool,
    pub crafting: bool,
    pub vitals_timer: f32,
    /// Entities currently replicated to this client.
    pub replicated: HashSet<NetId>,
    pub gained: Vec<ItemStack>,
    /// Container (storage box, furnace...) the player is looking into.
    pub open_container: Option<DeployableId>,
    pub container_dirty: bool,
    pub authorised_dirty: bool,
    pub bags_dirty: bool,
}

#[derive(Component, Default)]
pub struct Cooldowns {
    pub next_primary: f64,
    pub next_interact: f64,
    pub messages_this_tick: u32,
}

/// Marks a dead player awaiting respawn.
#[derive(Component)]
pub struct Dead;

/// An item stack lying in the world.
#[derive(Component, Clone, Debug)]
pub struct DroppedItem {
    pub net_id: NetId,
    pub stack: ItemStack,
    pub position: Vec3,
    pub expires: f64,
}

/// A decoded message from a client.
#[derive(Message, Clone, Debug)]
pub struct Incoming {
    pub client: ClientId,
    pub entity: Entity,
    pub msg: ClientMessage,
}

/// Connection event queued by the renet observer.
#[derive(Clone, Debug)]
pub enum ConnectionEvent {
    Connected(ClientId),
    Disconnected(ClientId, String),
}

/// Connection events queued by the renet observer.
#[derive(Resource, Default)]
pub struct PendingConnections(pub Vec<ConnectionEvent>);

/// Set to request a graceful shutdown (save, disconnect everyone, exit).
#[derive(Resource, Clone, Default)]
pub struct ShutdownSignal(pub Arc<std::sync::atomic::AtomicBool>);

impl ShutdownSignal {
    pub fn requested(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}
