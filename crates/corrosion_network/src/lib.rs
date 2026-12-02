//! The CORROSION network protocol.
//!
//! * Transport: renet over UDP with the netcode handshake (direct IP, no
//!   matchmaker). Identity is a per-server random key sent in the connect
//!   token's user data (see [`ConnectRequest`]).
//! * Encoding: `postcard` (compact, serde based).
//! * Channels: reliable-ordered commands/events, unreliable state, and a
//!   reliable bulk channel for large one-off payloads.
//!
//! The server is authoritative: clients send *intents* (moves, swings,
//! inventory actions) and the server validates and applies them.

use std::time::Duration;

use corrosion_gameplay::ai::Species;
use corrosion_gameplay::building::{Building, BuildingId, PieceId, PieceKind, Tier};
use corrosion_gameplay::deployables::{Deployable, DeployableId};
use corrosion_gameplay::movement::MoveMode;
use corrosion_gameplay::survival::Vitals;
use corrosion_gameplay::weather::Weather;
use corrosion_items::{CraftJob, Inventory, ItemId, ItemStack, PlayerInventory, RecipeId, SlotRef};
use corrosion_shared::Vec3;
use corrosion_world::WorldSettings;
use corrosion_world::objects::ObjectId;
use renet::{ChannelConfig, ConnectionConfig, SendType};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Changes whenever the wire format changes incompatibly.
pub const PROTOCOL_VERSION: u32 = 11;
/// Netcode protocol id ("CORROSN" + version byte).
pub const PROTOCOL_ID: u64 = 0x434F_5252_4F53_4E00 | PROTOCOL_VERSION as u64;
pub const DEFAULT_PORT: u16 = 28_015;

/// Message channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Channel {
    /// Commands and events that must arrive in order.
    Reliable = 0,
    /// Frequent state that may be dropped (movement, snapshots).
    Unreliable = 1,
    /// Large one-off payloads (initial world state).
    Bulk = 2,
}

impl From<Channel> for u8 {
    fn from(c: Channel) -> u8 {
        c as u8
    }
}

fn channels() -> Vec<ChannelConfig> {
    vec![
        ChannelConfig {
            channel_id: Channel::Reliable as u8,
            max_memory_usage_bytes: 5 * 1024 * 1024,
            send_type: SendType::ReliableOrdered { resend_time: Duration::from_millis(200) },
        },
        ChannelConfig {
            channel_id: Channel::Unreliable as u8,
            max_memory_usage_bytes: 5 * 1024 * 1024,
            send_type: SendType::Unreliable,
        },
        ChannelConfig {
            channel_id: Channel::Bulk as u8,
            max_memory_usage_bytes: 16 * 1024 * 1024,
            send_type: SendType::ReliableOrdered { resend_time: Duration::from_millis(300) },
        },
    ]
}

/// Connection configuration shared by client and server.
pub fn connection_config() -> ConnectionConfig {
    ConnectionConfig {
        available_bytes_per_tick: 120_000,
        server_channels_config: channels(),
        client_channels_config: channels(),
    }
}

/// Size of the netcode user-data block.
pub const USER_DATA_BYTES: usize = 256;
pub const MAX_NAME_LEN: usize = 24;

/// Sent inside the netcode connect token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectRequest {
    pub protocol_version: u32,
    pub name: String,
    /// Random per-server secret proving the player's identity on reconnect.
    pub identity: [u8; 16],
}

impl ConnectRequest {
    pub fn to_user_data(&self) -> [u8; USER_DATA_BYTES] {
        let mut out = [0u8; USER_DATA_BYTES];
        let name: String = self.name.chars().take(MAX_NAME_LEN).collect();
        let req = ConnectRequest { name, ..self.clone() };
        // Cannot fail: the payload is far below 256 bytes.
        let used = postcard::to_slice(&req, &mut out).map(|s| s.len()).unwrap_or(0);
        debug_assert!(used > 0);
        out
    }

    pub fn from_user_data(data: &[u8; USER_DATA_BYTES]) -> Option<Self> {
        postcard::from_bytes(data).ok()
    }
}

/// Server-assigned id of a replicated entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NetId(pub u32);

/// Movement state reported by a client every few frames.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoveUpdate {
    pub seq: u32,
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub mode: MoveMode,
    pub crouch: f32,
    pub sprinting: bool,
    /// True if the player jumped since the previous update.
    pub jumped: bool,
}

/// Inventory manipulation requested by a client.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum InventoryAction {
    Move { from: SlotRef, to: SlotRef, amount: Option<u16> },
    Split(SlotRef),
    Drop { slot: SlotRef, amount: u16 },
    /// Eat / drink / apply / equip the item in a slot.
    Use(SlotRef),
}

/// Client -> server messages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    Move(MoveUpdate),
    /// Swing / attack / fire with the active hotbar item along a view ray.
    Primary { origin: Vec3, dir: Vec3 },
    /// Interact (E): pick up, open, drink...
    Interact { origin: Vec3, dir: Vec3 },
    SelectSlot(u8),
    Inventory(InventoryAction),
    Craft { recipe: RecipeId, count: u16 },
    CancelCraft { job: u32 },
    /// Respawn on a beach, or at one of your sleeping bags.
    Respawn { bag: Option<DeployableId> },
    Chat(String),
    /// Place a building piece (needs a building plan in hand) where the view ray ends.
    Build { kind: PieceKind, aim: Vec3, yaw: f32, rotation: u8 },
    /// Hammer actions.
    Upgrade { piece: PieceId, tier: Tier },
    Demolish { piece: PieceId },
    Rotate { piece: PieceId },
    /// Place the deployable item in the active hotbar slot.
    Deploy { aim: Vec3, yaw: f32 },
    /// Open a door / container, or pick up an empty deployable's prompt target.
    UseDeployable { id: DeployableId },
    /// Light or extinguish a fire / furnace.
    ToggleBurning { id: DeployableId },
    /// Study the item in a research table's first slot, paying scrap from its second.
    Research { table: DeployableId },
    /// Accept offer `offer` (index into `corrosion_gameplay::trade::OFFERS`) from a trader.
    Trade { trader: NetId, offer: u8 },
    /// Stop looking into a container.
    CloseContainer,
    /// Reload the ranged weapon in the active hotbar slot.
    Reload,
}

/// Kind of a replicated entity (sent once, when it starts being replicated).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EntityKind {
    Player { name: String },
    DroppedItem { item: ItemId, count: u16 },
    Animal { species: Species },
    Corpse { species: Species },
}

/// Per-entity state in a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntityState {
    pub id: NetId,
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Animation flags (see `anim` constants).
    pub flags: u8,
    pub held: Option<ItemId>,
}

pub mod master;
pub mod query;

pub mod anim {
    pub const CROUCH: u8 = 1;
    pub const SPRINT: u8 = 2;
    pub const AIRBORNE: u8 = 4;
    pub const SWIMMING: u8 = 8;
    pub const SWING: u8 = 16;
    pub const DEAD: u8 = 32;
}

/// Sent once after a successful connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub your_id: NetId,
    pub server_name: String,
    pub motd: String,
    pub world: WorldSettings,
    pub tick_rate: u16,
    pub data_checksum: u64,
    pub day_length_secs: f32,
}

/// Server -> client messages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Welcome(Welcome),
    /// Full world delta state (bulk channel) sent after `Welcome`.
    WorldState { removed_objects: Vec<ObjectId>, node_weakpoints: Vec<(ObjectId, u8)>, time_of_day: f32, weather: Weather },
    ObjectsRemoved(Vec<ObjectId>),
    ObjectsRestored(Vec<ObjectId>),
    /// Feedback for a successful gathering hit.
    NodeHit { id: ObjectId, point: Vec3, health_fraction: f32 },
    /// Current weakpoint index for a shared natural resource node.
    NodeWeakpoint { id: ObjectId, index: u8 },
    Inventory(PlayerInventory),
    ActiveSlot(u8),
    Vitals(Vitals),
    Crafting(Vec<CraftJob>),
    KnownRecipes(Vec<RecipeId>),
    ItemsGained(Vec<ItemStack>),
    /// Authoritative position after a rejected or forced move.
    Teleport { position: Vec3, velocity: Vec3 },
    EntitySpawned { id: NetId, kind: EntityKind },
    EntityDespawned(NetId),
    /// Periodic state of nearby entities (unreliable channel).
    Snapshot { time: f64, time_of_day: f32, weather: Weather, entities: Vec<EntityState> },
    Died { cause: String },
    Respawned { position: Vec3 },
    Chat { from: String, text: String },
    Notice(String),
    /// Every building (bulk channel, on join).
    Buildings(Vec<Building>),
    BuildingUpdated(Building),
    BuildingRemoved(BuildingId),
    /// Every deployable (container contents stripped), on join.
    Deployables(Vec<Deployable>),
    DeployableUpdated(Deployable),
    DeployableRemoved(DeployableId),
    /// Contents of the container you opened (and later changes to it).
    ContainerOpened { id: DeployableId, inventory: Inventory },
    ContainerClosed,
    /// Your sleeping bags (for the respawn screen).
    SleepingBags(Vec<(DeployableId, Vec3)>),
    /// Building pieces you may build on / doors you may open.
    Authorised(Vec<BuildingId>),
    /// Your attack hit a creature or player.
    HitConfirm { killed: bool },
    /// You were hurt; `from` is where the damage came from.
    Damaged { amount: f32, from: Vec3 },
    /// A projectile was fired (for visuals; the server simulates the real one).
    ProjectileFired { origin: Vec3, velocity: Vec3, gravity_scale: f32, arrow: bool },
    /// An explosive charge was thrown (clients simulate its flight for visuals).
    ChargeThrown { id: u32, origin: Vec3, velocity: Vec3 },
    /// A charge stuck to a surface and is about to blow.
    ChargeStuck { id: u32, position: Vec3 },
    /// A charge exploded.
    Explosion { id: u32, position: Vec3, radius: f32 },
}

#[derive(Debug)]
pub struct DecodeError(pub String);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "decode error: {}", self.0)
    }
}

impl std::error::Error for DecodeError {}

pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    postcard::to_allocvec(msg).expect("protocol messages always serialise")
}

pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, DecodeError> {
    postcard::from_bytes(bytes).map_err(|e| DecodeError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_request_round_trips_through_user_data() {
        let req = ConnectRequest { protocol_version: PROTOCOL_VERSION, name: "Scrapper".into(), identity: [7; 16] };
        let data = req.to_user_data();
        assert_eq!(ConnectRequest::from_user_data(&data), Some(req));
    }

    #[test]
    fn long_names_are_truncated_not_rejected() {
        let req = ConnectRequest { protocol_version: 1, name: "x".repeat(500), identity: [1; 16] };
        let back = ConnectRequest::from_user_data(&req.to_user_data()).unwrap();
        assert_eq!(back.name.len(), MAX_NAME_LEN);
    }

    #[test]
    fn messages_round_trip_and_are_compact() {
        let m = ClientMessage::Move(MoveUpdate {
            seq: 42,
            position: Vec3::new(100.5, 3.25, 900.0),
            velocity: Vec3::new(1.0, 0.0, -2.0),
            yaw: 1.5,
            pitch: -0.2,
            mode: MoveMode::Grounded,
            crouch: 0.0,
            sprinting: true,
            jumped: false,
        });
        let bytes = encode(&m);
        assert!(bytes.len() < 48, "move update is {} bytes", bytes.len());
        assert_eq!(decode::<ClientMessage>(&bytes).unwrap(), m);

        let inv = ServerMessage::Inventory(PlayerInventory::default());
        assert_eq!(decode::<ServerMessage>(&encode(&inv)).unwrap(), inv);
    }

    #[test]
    fn garbage_is_rejected_not_panicking() {
        assert!(decode::<ClientMessage>(&[0xFF, 0xFF, 0xFF, 0x01]).is_err());
        assert!(decode::<ClientMessage>(&[]).is_err());
    }
}
