//! Versioned, crash-safe world saves.
//!
//! Saves are RON (self-describing, so new fields with defaults load from old
//! files) wrapped in a header with a format version. Writes go to a temporary
//! file which is fsynced and atomically renamed over the previous save; the
//! previous save is kept as `world.ron.bak`.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use corrosion_gameplay::building::Buildings;
use corrosion_gameplay::deployables::Deployable;
use corrosion_gameplay::gathering::NodeStates;
use corrosion_gameplay::survival::Vitals;
use corrosion_items::{CraftQueue, ItemStack, PlayerInventory, RecipeId};
use corrosion_shared::Vec3;
use corrosion_world::WorldSettings;
use serde::{Deserialize, Serialize};

/// Current save format version. Bump and add a migration step when the
/// meaning of existing fields changes.
pub const SAVE_VERSION: u32 = 3;

/// Persistent state of one player (online or offline).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerRecord {
    pub name: String,
    pub position: Vec3,
    #[serde(default)]
    pub yaw: f32,
    pub vitals: Vitals,
    pub inventory: PlayerInventory,
    #[serde(default)]
    pub active_slot: u8,
    #[serde(default)]
    pub known_recipes: Vec<RecipeId>,
    #[serde(default)]
    pub crafting: CraftQueue,
    #[serde(default)]
    pub dead: bool,
    /// Seconds played in total.
    #[serde(default)]
    pub play_time: f64,
}

/// A stack left on the ground, persisted with its remaining world-clock lifetime.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DroppedItemRecord {
    pub stack: ItemStack,
    pub position: Vec3,
    pub remaining_lifetime: f64,
}

/// Everything persisted about a world.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveData {
    pub version: u32,
    pub world: WorldSettings,
    /// Server clock in seconds (world age).
    pub world_time: f64,
    pub time_of_day: f32,
    pub nodes: NodeStates,
    /// Keyed by hex-encoded identity.
    pub players: HashMap<String, PlayerRecord>,
    /// Added in version 2.
    #[serde(default)]
    pub buildings: Buildings,
    /// Added in version 2.
    #[serde(default)]
    pub deployables: Vec<Deployable>,
    #[serde(default)]
    pub next_deployable: u32,
    /// World generator that produced the object ids in `nodes` (saves without it are 1).
    #[serde(default = "worldgen_v1")]
    pub worldgen: u32,
    /// Added in version 3; old saves have no persisted ground loot.
    #[serde(default)]
    pub dropped_items: Vec<DroppedItemRecord>,
}

fn worldgen_v1() -> u32 {
    1
}

#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    Format(String),
    UnsupportedVersion(u32),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Io(e) => write!(f, "I/O error: {e}"),
            SaveError::Format(e) => write!(f, "corrupt save: {e}"),
            SaveError::UnsupportedVersion(v) => write!(f, "save version {v} is newer than this server supports ({SAVE_VERSION})"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Io(e)
    }
}

pub fn save_path(dir: &Path) -> PathBuf {
    dir.join("world.ron")
}

/// Writes the save atomically.
pub fn write_save(dir: &Path, data: &SaveData) -> Result<(), SaveError> {
    std::fs::create_dir_all(dir)?;
    let text = ron::ser::to_string_pretty(data, ron::ser::PrettyConfig::new().depth_limit(4).indentor(" ".to_string()))
        .map_err(|e| SaveError::Format(e.to_string()))?;
    let path = save_path(dir);
    let tmp = dir.join("world.ron.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    if path.exists() {
        // Keep the previous good save; ignore failures (e.g. on exotic filesystems).
        let _ = std::fs::copy(&path, dir.join("world.ron.bak"));
    }
    std::fs::rename(&tmp, &path)?;
    // Persist the rename itself.
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Loads a save if one exists. Falls back to the backup if the main file is corrupt.
pub fn read_save(dir: &Path) -> Result<Option<SaveData>, SaveError> {
    let path = save_path(dir);
    if !path.exists() {
        return Ok(None);
    }
    match read_file(&path) {
        Ok(d) => Ok(Some(d)),
        Err(SaveError::UnsupportedVersion(v)) => Err(SaveError::UnsupportedVersion(v)),
        Err(e) => {
            let bak = dir.join("world.ron.bak");
            if bak.exists() {
                eprintln!("warning: {} is unreadable ({e}); loading backup", path.display());
                read_file(&bak).map(Some)
            } else {
                Err(e)
            }
        }
    }
}

fn read_file(path: &Path) -> Result<SaveData, SaveError> {
    let text = std::fs::read_to_string(path)?;
    // Read the version first so newer saves are rejected with a clear message.
    #[derive(Deserialize)]
    struct VersionOnly {
        version: u32,
    }
    let v: VersionOnly = ron::from_str(&text).map_err(|e| SaveError::Format(e.to_string()))?;
    if v.version > SAVE_VERSION {
        return Err(SaveError::UnsupportedVersion(v.version));
    }
    let data: SaveData = ron::from_str(&text).map_err(|e| SaveError::Format(e.to_string()))?;
    Ok(migrate(data))
}

/// Upgrades older saves to the current version.
fn migrate(mut data: SaveData) -> SaveData {
    if data.version < 2 {
        // v1 had no buildings or deployables; serde defaults already give empty
        // collections. Make sure id counters start above anything that exists.
        data.next_deployable = data.deployables.iter().map(|d| d.id.0).max().unwrap_or(0);
        data.version = 2;
    }
    data.version = SAVE_VERSION;
    data
}

/// Hex encoding of an identity key (used as the player map key).
pub fn identity_hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrosion_items::{ItemRegistry, ItemStack};
    use corrosion_shared::ChunkCoord;
    use corrosion_world::objects::ObjectId;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("corrosion-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn sample() -> SaveData {
        let reg = ItemRegistry::builtin();
        let mut inv = PlayerInventory::default();
        inv.add(&reg, ItemStack::new(reg.expect_id("wood"), 321));
        let mut nodes = NodeStates::default();
        nodes.damaged.insert(ObjectId::new(ChunkCoord::new(3, -4), 7), 12.5);
        nodes.depleted.insert(ObjectId::new(ChunkCoord::new(1, 2), 9), 1234.5);
        let mut players = HashMap::new();
        players.insert(
            identity_hex(&[0xAB; 16]),
            PlayerRecord {
                name: "Tester".into(),
                position: Vec3::new(1.5, 2.25, 3.125),
                yaw: 0.5,
                vitals: Vitals::spawn(),
                inventory: inv,
                active_slot: 2,
                known_recipes: vec![RecipeId(0), RecipeId(3)],
                crafting: CraftQueue::default(),
                dead: false,
                play_time: 99.0,
            },
        );
        SaveData {
            version: SAVE_VERSION,
            world: WorldSettings { seed: 42, size: 2048.0 },
            world_time: 5000.25,
            time_of_day: 13.5,
            nodes,
            players,
            buildings: Buildings::default(),
            deployables: Vec::new(),
            next_deployable: 0,
            worldgen: corrosion_world::WORLDGEN_VERSION,
            dropped_items: vec![DroppedItemRecord {
                stack: ItemStack::new(reg.expect_id("stone"), 4),
                position: Vec3::new(4.0, 5.0, 6.0),
                remaining_lifetime: 123.0,
            }],
        }
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = temp_dir("roundtrip");
        let data = sample();
        write_save(&dir, &data).unwrap();
        let back = read_save(&dir).unwrap().unwrap();
        assert_eq!(back.world, data.world);
        assert_eq!(back.world_time, data.world_time);
        assert_eq!(back.players, data.players);
        assert_eq!(back.nodes.damaged, data.nodes.damaged);
        assert_eq!(back.nodes.depleted, data.nodes.depleted);
        assert_eq!(back.dropped_items, data.dropped_items);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_save_is_none_and_corrupt_save_falls_back_to_backup() {
        let dir = temp_dir("corrupt");
        assert!(read_save(&dir).unwrap().is_none());
        let data = sample();
        write_save(&dir, &data).unwrap();
        write_save(&dir, &data).unwrap(); // creates a .bak
        std::fs::write(save_path(&dir), "this is not ron {{{").unwrap();
        let back = read_save(&dir).unwrap().expect("backup used");
        assert_eq!(back.world_time, data.world_time);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_1_saves_migrate_to_current() {
        let dir = temp_dir("v1");
        std::fs::create_dir_all(&dir).unwrap();
        // A minimal save as written by version 1 (no buildings/deployables fields).
        let v1 = "(version: 1, world: (seed: 9, size: 2048.0), world_time: 10.0, time_of_day: 12.0, nodes: (damaged: {}, depleted: {}), players: {})";
        std::fs::write(save_path(&dir), v1).unwrap();
        let data = read_save(&dir).unwrap().unwrap();
        assert_eq!(data.version, SAVE_VERSION);
        assert_eq!(data.world.seed, 9);
        assert!(data.buildings.buildings.is_empty() && data.deployables.is_empty());
        assert!(data.dropped_items.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn newer_versions_are_rejected() {
        let dir = temp_dir("newer");
        let mut data = sample();
        data.version = SAVE_VERSION + 1;
        write_save(&dir, &data).unwrap();
        assert!(matches!(read_save(&dir), Err(SaveError::UnsupportedVersion(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
