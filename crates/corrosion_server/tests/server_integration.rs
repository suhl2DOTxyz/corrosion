//! End-to-end tests: real UDP clients against an embedded server.
//!
//! Covers connection/handshake, movement validation, authoritative gathering,
//! multi-client replication, and persistence across a server restart.

use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use bevy_renet::netcode::{ClientAuthentication, NetcodeClientTransport};
use bevy_renet::renet::RenetClient;
use corrosion_gameplay::movement::MoveMode;
use corrosion_items::{ItemRegistry, PlayerInventory};
use corrosion_network::*;
use corrosion_server::{EmbeddedServer, ServerConfig};
use corrosion_shared::Vec3;
use corrosion_world::objects::{ObjectClass, WorldObject};
use corrosion_world::store::ObjectStore;
use corrosion_world::{WorldGen, WorldSettings};

struct TestClient {
    client: RenetClient,
    transport: NetcodeClientTransport,
    last: Instant,
    seq: u32,
    pub position: Vec3,
    pub inventory: Option<PlayerInventory>,
    pub welcome: Option<Welcome>,
    pub teleports: u32,
    pub spawned_players: Vec<String>,
    pub removed: Vec<corrosion_world::objects::ObjectId>,
    pub buildings: std::collections::HashMap<u32, corrosion_gameplay::building::Building>,
    pub deployables: std::collections::HashMap<u32, corrosion_gameplay::deployables::Deployable>,
    pub notices: Vec<String>,
    pub damage_taken: f32,
    pub hits: u32,
    pub kills: u32,
    pub died: Option<String>,
    pub animals: std::collections::HashMap<u32, (corrosion_gameplay::ai::Species, Vec3)>,
    pub corpses: std::collections::HashMap<u32, Vec3>,
    pub entity_kinds: std::collections::HashMap<u32, EntityKind>,
    pub opened: bool,
    pub opened_items: u32,
    pub water: f32,
    pub node_hits: Vec<(corrosion_world::objects::ObjectId, Vec3, f32)>,
    pub weakpoints: std::collections::HashMap<corrosion_world::objects::ObjectId, u8>,
}

impl TestClient {
    fn connect(addr: SocketAddr, name: &str, identity: [u8; 16]) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
        let req = ConnectRequest { protocol_version: PROTOCOL_VERSION, name: name.into(), identity };
        let auth = ClientAuthentication::Unsecure {
            protocol_id: PROTOCOL_ID,
            client_id: u64::from_le_bytes(identity[..8].try_into().unwrap()) ^ now.as_nanos() as u64,
            server_addr: addr,
            user_data: Some(req.to_user_data()),
        };
        let transport = NetcodeClientTransport::new(now, auth, socket).unwrap();
        Self {
            client: RenetClient::new(connection_config()),
            transport,
            last: Instant::now(),
            seq: 0,
            position: Vec3::ZERO,
            inventory: None,
            welcome: None,
            teleports: 0,
            spawned_players: Vec::new(),
            removed: Vec::new(),
            buildings: Default::default(),
            deployables: Default::default(),
            notices: Vec::new(),
            damage_taken: 0.0,
            hits: 0,
            kills: 0,
            died: None,
            animals: Default::default(),
            corpses: Default::default(),
            entity_kinds: Default::default(),
            opened: false,
            opened_items: 0,
            water: 0.0,
            node_hits: Vec::new(),
            weakpoints: Default::default(),
        }
    }

    /// Pumps the network for `dur`, processing incoming messages.
    fn pump(&mut self, dur: Duration) {
        let end = Instant::now() + dur;
        loop {
            let now = Instant::now();
            let dt = now - self.last;
            self.last = now;
            self.client.update(dt);
            self.transport.update(dt, &mut self.client).unwrap();
            for ch in [Channel::Reliable, Channel::Unreliable, Channel::Bulk] {
                while let Some(bytes) = self.client.receive_message(ch) {
                    let msg: ServerMessage = decode(&bytes).expect("server sent valid message");
                    match msg {
                        ServerMessage::Welcome(w) => self.welcome = Some(w),
                        ServerMessage::WorldState { node_weakpoints, .. } => self.weakpoints.extend(node_weakpoints),
                        ServerMessage::NodeHit { id, point, health_fraction } => self.node_hits.push((id, point, health_fraction)),
                        ServerMessage::NodeWeakpoint { id, index } => {
                            self.weakpoints.insert(id, index);
                        }
                        ServerMessage::Teleport { position, .. } => {
                            self.position = position;
                            self.teleports += 1;
                        }
                        ServerMessage::Inventory(inv) => self.inventory = Some(inv),
                        ServerMessage::EntitySpawned { id, kind } => {
                            if let EntityKind::Player { name } = &kind {
                                self.spawned_players.push(name.clone());
                            }
                            self.entity_kinds.insert(id.0, kind);
                        }
                        ServerMessage::Snapshot { entities, .. } => {
                            for e in entities {
                                match self.entity_kinds.get(&e.id.0) {
                                    Some(EntityKind::Animal { species }) => {
                                        self.animals.insert(e.id.0, (*species, e.position));
                                    }
                                    Some(EntityKind::Corpse { .. }) => {
                                        self.corpses.insert(e.id.0, e.position);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        ServerMessage::EntityDespawned(id) => {
                            self.animals.remove(&id.0);
                            self.corpses.remove(&id.0);
                            self.entity_kinds.remove(&id.0);
                        }
                        ServerMessage::Damaged { amount, .. } => self.damage_taken += amount,
                        ServerMessage::HitConfirm { killed } => {
                            self.hits += 1;
                            if killed {
                                self.kills += 1;
                            }
                        }
                        ServerMessage::Died { cause } => self.died = Some(cause),
                        ServerMessage::ObjectsRemoved(ids) => {
                            for id in &ids {
                                self.weakpoints.remove(id);
                            }
                            self.removed.extend(ids);
                        }
                        ServerMessage::Buildings(list) => {
                            self.buildings = list.into_iter().map(|b| (b.id.0, b)).collect();
                        }
                        ServerMessage::BuildingUpdated(b) => {
                            self.buildings.insert(b.id.0, b);
                        }
                        ServerMessage::BuildingRemoved(id) => {
                            self.buildings.remove(&id.0);
                        }
                        ServerMessage::Deployables(list) => {
                            self.deployables = list.into_iter().map(|d| (d.id.0, d)).collect();
                        }
                        ServerMessage::DeployableUpdated(d) => {
                            self.deployables.insert(d.id.0, d);
                        }
                        ServerMessage::Notice(n) => self.notices.push(n),
                        ServerMessage::Vitals(v) => self.water = v.water,
                        ServerMessage::ContainerOpened { inventory, .. } => {
                            self.opened_items = inventory.slots.iter().flatten().map(|s| s.count as u32).sum();
                            self.opened = true;
                        }
                        _ => {}
                    }
                }
            }
            self.transport.send_packets(&mut self.client).unwrap();
            if Instant::now() >= end {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn send(&mut self, msg: &ClientMessage) {
        let ch = if matches!(msg, ClientMessage::Move(_)) { Channel::Unreliable } else { Channel::Reliable };
        self.client.send_message(ch, encode(msg));
    }

    fn send_move(&mut self, position: Vec3, yaw: f32) {
        self.seq += 1;
        let m = MoveUpdate {
            seq: self.seq,
            position,
            velocity: Vec3::ZERO,
            yaw,
            pitch: 0.0,
            mode: MoveMode::Grounded,
            crouch: 0.0,
            sprinting: false,
            jumped: false,
        };
        self.send(&ClientMessage::Move(m));
        self.position = position;
    }

    fn wait_for_welcome(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while (self.welcome.is_none() || self.inventory.is_none() || self.teleports == 0) && Instant::now() < deadline {
            self.pump(Duration::from_millis(20));
        }
        assert!(self.welcome.is_some(), "no welcome from server");
    }

    fn count(&self, reg: &ItemRegistry, item: &str) -> u32 {
        self.inventory.as_ref().map_or(0, |i| i.count(reg.expect_id(item)))
    }
}

fn temp_save(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("corrosion-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn config(save: PathBuf) -> ServerConfig {
    ServerConfig { save_dir: save, world_seed: 1337, world_size: 2048.0, autosave_secs: 0, ..Default::default() }
}

/// Puts the named item (given via /give) into a hotbar slot and selects it.
fn equip(c: &mut TestClient, reg: &ItemRegistry, item: &str, hotbar_slot: u8) {
    use corrosion_items::{ContainerId, SlotRef};
    c.send(&ClientMessage::Chat(format!("/give {item} 1")));
    c.pump(Duration::from_millis(300));
    let id = reg.expect_id(item);
    let inv = c.inventory.clone().unwrap();
    let from = inv
        .main
        .slots
        .iter()
        .position(|s| s.is_some_and(|s| s.item == id))
        .map(|i| SlotRef::new(ContainerId::Main, i))
        .expect("item arrived in main inventory");
    let to = SlotRef::new(ContainerId::Hotbar, hotbar_slot as usize);
    c.send(&ClientMessage::Inventory(InventoryAction::Move { from, to, amount: None }));
    c.send(&ClientMessage::SelectSlot(hotbar_slot));
    c.pump(Duration::from_millis(300));
}

/// Finds a tree near `from` and a clear standing point next to it.
fn find_tree(from: Vec3) -> (WorldObject, Vec3) {
    let wg = std::sync::Arc::new(WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 }));
    let store = ObjectStore::new(wg.clone());
    let mut best: Option<(f32, WorldObject)> = None;
    store.for_each_in(from - Vec3::splat(150.0), from + Vec3::splat(150.0), |o| {
        if o.kind.class() == ObjectClass::Tree {
            let d = o.position.distance(from);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, *o));
            }
        }
    });
    let tree = best.expect("a tree within 150 m of spawn").1;
    // Stand 1.4 m from the trunk, on the side facing the spawn.
    let dir = Vec3::new(from.x - tree.position.x, 0.0, from.z - tree.position.z).normalize();
    let mut stand = tree.position + dir * 1.4;
    stand.y = wg.ground_height(stand.x, stand.z);
    (tree, stand)
}

/// Walks to `target` with plausible speed; returns false if the server rejected the path.
fn walk_to(c: &mut TestClient, target: Vec3) -> bool {
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let start_teleports = c.teleports;
    let mut pos = c.position;
    let step = 0.15; // 4.5 m/s at ~30 updates per second
    while pos.distance(Vec3::new(target.x, pos.y, target.z)) > step {
        let d = Vec3::new(target.x - pos.x, 0.0, target.z - pos.z).normalize() * step;
        pos += d;
        pos.y = wg.ground_height(pos.x, pos.z);
        c.send_move(pos, 0.0);
        c.pump(Duration::from_millis(33));
        if c.teleports > start_teleports {
            return false;
        }
    }
    true
}

/// An identity whose (deterministic) spawn point is within 350 m of `near`.
fn identity_spawning_near(near: Vec3) -> [u8; 16] {
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    for k in 0..=255u8 {
        let id = [k, 0x5A, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        let spawn = wg.find_spawn_point(u64::from_le_bytes(id[..8].try_into().unwrap()));
        if spawn.distance(near) < 350.0 {
            return id;
        }
    }
    panic!("no identity spawns near {near}");
}

#[test]
fn combat_pvp_ranged_and_hunting() {
    let reg = ItemRegistry::builtin();
    let save = temp_save("combat");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");
    let mut a = TestClient::connect(server.addr, "Hunter", [0xD4; 16]);
    a.wait_for_welcome();
    let mut b = TestClient::connect(server.addr, "Target", identity_spawning_near(a.position));
    b.wait_for_welcome();

    // Put B 1.5 m in front of A (A faces -Z at yaw 0).
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let spot = a.position;
    b.send(&ClientMessage::Chat(format!("/tp {} {}", spot.x, spot.z - 1.5)));
    b.pump(Duration::from_millis(500));
    a.pump(Duration::from_millis(100));
    let aim_at = |from: Vec3, to: Vec3| (to - from).normalize();

    // Melee: the hand rock hurts B.
    let eye = a.position + Vec3::Y * 1.65;
    let b_chest = b.position + Vec3::Y * 1.2;
    a.send(&ClientMessage::Primary { origin: eye, dir: aim_at(eye, b_chest) });
    a.pump(Duration::from_millis(300));
    b.pump(Duration::from_millis(100));
    assert!(b.damage_taken > 0.0, "melee did no damage (hits {})", a.hits);
    assert!(a.hits >= 1, "attacker got no hit confirmation");

    // Ranged: reload a pistol and shoot B until dead.
    a.send(&ClientMessage::Chat("/give pistol_round 30".into()));
    equip(&mut a, &reg, "scrap_pistol", 2);
    a.send(&ClientMessage::Reload);
    a.pump(Duration::from_millis(2500));
    for _ in 0..12 {
        if b.died.is_some() {
            break;
        }
        let eye = a.position + Vec3::Y * 1.65;
        a.send(&ClientMessage::Primary { origin: eye, dir: aim_at(eye, b.position + Vec3::Y * 1.0) });
        a.pump(Duration::from_millis(500));
        b.pump(Duration::from_millis(50));
    }
    let cause = b.died.clone().unwrap_or_else(|| panic!("target survived; took {} damage, notices {:?}", b.damage_taken, a.notices));
    assert!(cause.contains("Hunter"), "death cause should name the killer: {cause}");
    assert!(a.kills >= 1);
    // Their belongings are in a loot bag.
    a.pump(Duration::from_millis(200));
    assert!(
        a.deployables.values().any(|d| d.kind == corrosion_gameplay::deployables::DeployableKind::LootBag),
        "no loot bag after death"
    );

    // Hunting: a freshly spawned rabbit stands still for a second; one pistol round kills it.
    a.send(&ClientMessage::Reload);
    a.pump(Duration::from_millis(2400));
    a.send(&ClientMessage::Chat("/spawn rabbit".into()));
    a.pump(Duration::from_millis(250));
    // Wild animals may also be around: pick the one we just spawned (the nearest).
    let me = a.position;
    let (rabbit_id, pos) = a
        .animals
        .iter()
        .map(|(id, (_, p))| (*id, *p))
        .min_by(|x, y| x.1.distance(me).total_cmp(&y.1.distance(me)))
        .expect("rabbit replicated");
    let eye = a.position + Vec3::Y * 1.65;
    a.send(&ClientMessage::Primary { origin: eye, dir: aim_at(eye, pos + Vec3::Y * 0.2) });
    a.pump(Duration::from_millis(600));
    let hotbar: Vec<_> = a.inventory.as_ref().unwrap().hotbar.slots.iter().map(|s| s.map(|s| (s.item, s.ammo))).collect();
    assert!(
        !a.animals.contains_key(&rabbit_id),
        "rabbit survived the shot (hits {}), a at {}, rabbit at {pos}, hotbar {hotbar:?}, notices {:?}, deployables {:?}",
        a.hits,
        a.position,
        a.notices,
        a.deployables.values().map(|d| (d.kind, d.position)).collect::<Vec<_>>()
    );
    let corpse = *a.corpses.values().min_by(|x, y| x.distance(me).total_cmp(&y.distance(me))).expect("rabbit left a corpse");
    // Walk up (teleport) and butcher with a bone knife.
    a.send(&ClientMessage::Chat(format!("/tp {} {}", corpse.x, corpse.z + 1.4)));
    equip(&mut a, &reg, "bone_knife", 3);
    a.pump(Duration::from_millis(300));
    let meat_before = a.count(&reg, "raw_meat");
    for _ in 0..6 {
        let eye = a.position + Vec3::Y * 1.65;
        a.send(&ClientMessage::Primary { origin: eye, dir: aim_at(eye, corpse + Vec3::Y * 0.3) });
        a.pump(Duration::from_millis(700));
    }
    assert!(a.count(&reg, "raw_meat") > meat_before, "butchering yielded no meat");
    let _ = wg;
    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn build_lock_and_persist_a_base() {
    use corrosion_gameplay::building::PieceKind;
    let reg = ItemRegistry::builtin();
    let save = temp_save("build");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let mut server = EmbeddedServer::start(cfg.clone()).expect("server starts");

    let id_owner = [0xC3; 16];
    let mut a = TestClient::connect(server.addr, "Owner", id_owner);
    a.wait_for_welcome();
    a.send(&ClientMessage::Chat("/give wood 3000".into()));
    equip(&mut a, &reg, "building_plan", 2);

    // Find a flat, clear spot in front of the player: try several directions.
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let mut built = false;
    for k in 0..16 {
        let ang = k as f32 * 0.4;
        let aim_xz = a.position + Vec3::new(ang.cos(), 0.0, ang.sin()) * 3.5;
        let aim = Vec3::new(aim_xz.x, wg.ground_height(aim_xz.x, aim_xz.z), aim_xz.z);
        a.send(&ClientMessage::Build { kind: PieceKind::Foundation, aim, yaw: 0.0, rotation: 0 });
        a.pump(Duration::from_millis(250));
        if !a.buildings.is_empty() {
            built = true;
            break;
        }
    }
    assert!(built, "could not place a foundation near spawn: {:?}", a.notices);
    let b0 = a.buildings.values().next().unwrap().clone();
    let world = |l: Vec3| b0.origin + Vec3::new(l.x * b0.yaw.cos() + l.z * b0.yaw.sin(), l.y, -l.x * b0.yaw.sin() + l.z * b0.yaw.cos());
    a.send(&ClientMessage::Build { kind: PieceKind::Wall, aim: world(Vec3::new(1.4, 1.0, 0.0)), yaw: 0.0, rotation: 0 });
    a.send(&ClientMessage::Build { kind: PieceKind::Doorway, aim: world(Vec3::new(-1.4, 1.0, 0.0)), yaw: 0.0, rotation: 0 });
    a.pump(Duration::from_millis(400));
    let pieces = a.buildings[&b0.id.0].pieces.len();
    assert_eq!(pieces, 3, "foundation + wall + doorway expected, notices: {:?}", a.notices);

    // Fit a door into the doorway.
    equip(&mut a, &reg, "wooden_door", 3);
    a.send(&ClientMessage::Deploy { aim: world(Vec3::new(-1.5, 1.0, 0.0)), yaw: 0.0 });
    a.pump(Duration::from_millis(400));
    let door = a.deployables.values().find(|d| d.kind.is_door()).cloned().unwrap_or_else(|| panic!("no door placed: {:?}", a.notices));
    assert!(!door.active, "doors start closed");

    // A stranger cannot open it; the owner can.
    let mut b = TestClient::connect(server.addr, "Stranger", identity_spawning_near(a.position));
    b.wait_for_welcome();
    b.send(&ClientMessage::Chat(format!("/tp {} {}", door.position.x + 1.5, door.position.z + 1.5)));
    b.pump(Duration::from_millis(400));
    b.send(&ClientMessage::UseDeployable { id: door.id });
    b.pump(Duration::from_millis(300));
    assert!(b.notices.iter().any(|n| n.contains("locked")), "stranger was not refused: {:?}", b.notices);
    a.send(&ClientMessage::Chat(format!("/tp {} {}", door.position.x + 1.5, door.position.z - 1.5)));
    a.pump(Duration::from_millis(400));
    a.send(&ClientMessage::UseDeployable { id: door.id });
    a.pump(Duration::from_millis(300));
    assert!(a.deployables[&door.id.0].active, "owner could not open the door: {:?}", a.notices);

    // Restart: the base and door must survive.
    a.transport.disconnect();
    b.transport.disconnect();
    drop(a);
    drop(b);
    std::thread::sleep(Duration::from_millis(200));
    server.stop();
    let server2 = EmbeddedServer::start(cfg).expect("server restarts");
    let mut a2 = TestClient::connect(server2.addr, "Owner", id_owner);
    a2.wait_for_welcome();
    a2.pump(Duration::from_millis(300));
    assert_eq!(a2.buildings.get(&b0.id.0).map(|b| b.pieces.len()), Some(3), "building lost across restart");
    assert!(a2.deployables.values().any(|d| d.kind.is_door()), "door lost across restart");
    drop(server2);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn dropped_items_survive_server_restart() {
    use corrosion_items::{ContainerId, SlotRef};

    let reg = ItemRegistry::builtin();
    let save = temp_save("dropped-persistence");
    let cfg = config(save.clone());
    let mut server = EmbeddedServer::start(cfg.clone()).expect("server starts");
    let identity = [0xD6; 16];
    let mut first = TestClient::connect(server.addr, "Dropper", identity);
    first.wait_for_welcome();

    first.send(&ClientMessage::Inventory(InventoryAction::Drop {
        slot: SlotRef::new(ContainerId::Hotbar, 0),
        amount: 1,
    }));
    first.pump(Duration::from_millis(500));
    let rock = reg.expect_id("hand_rock");
    assert!(first.entity_kinds.values().any(|kind| matches!(kind, EntityKind::DroppedItem { item, count: 1 } if *item == rock)),
        "starter hand rock did not appear on the ground: {:?}", first.entity_kinds);

    first.transport.disconnect();
    drop(first);
    std::thread::sleep(Duration::from_millis(150));
    server.stop();

    let server = EmbeddedServer::start(cfg).expect("server restarts");
    let mut second = TestClient::connect(server.addr, "Dropper", identity);
    second.wait_for_welcome();
    second.pump(Duration::from_millis(500));
    assert!(second.entity_kinds.values().any(|kind| matches!(kind, EntityKind::DroppedItem { item, count: 1 } if *item == rock)),
        "ground item was lost across restart: {:?}", second.entity_kinds);

    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn connect_gather_replicate_and_persist() {
    let reg = ItemRegistry::builtin();
    let save = temp_save("main");
    let mut server = EmbeddedServer::start(config(save.clone())).expect("server starts");

    // --- Connect and receive initial state.
    let id_a = [0xA1; 16];
    let mut a = TestClient::connect(server.addr, "Alpha", id_a);
    a.wait_for_welcome();
    let w = a.welcome.clone().unwrap();
    assert_eq!(w.world, WorldSettings { seed: 1337, size: 2048.0 });
    assert_eq!(a.count(&reg, "hand_rock"), 1, "starter kit contains a hand rock");
    let spawn = a.position;
    assert!(spawn.y > 0.0, "spawned above water at {spawn}");

    // --- Cheating: a 50 m jump in one update is rejected with a teleport back.
    let teleports = a.teleports;
    a.send_move(spawn + Vec3::new(50.0, 0.0, 0.0), 0.0);
    a.pump(Duration::from_millis(300));
    assert!(a.teleports > teleports, "speed hack was not corrected");
    assert!(a.position.distance(spawn) < 1.0, "server should teleport back to spawn, got {}", a.position);

    // --- Walk to a tree and chop it with the hand rock (server-side ray cast).
    let (tree, stand) = find_tree(spawn);
    assert!(walk_to(&mut a, stand), "walking to the tree was rejected near {}", a.position);
    let eye = a.position + Vec3::Y * 1.65;
    let aim = (tree.position + Vec3::Y * 1.2 - eye).normalize();
    let wood_before = a.count(&reg, "wood");
    for _ in 0..4 {
        a.send(&ClientMessage::Primary { origin: eye, dir: aim });
        a.pump(Duration::from_millis(950));
    }
    let wood_after = a.count(&reg, "wood");
    assert!(wood_after > wood_before, "no wood gathered ({wood_before} -> {wood_after})");

    // --- Swinging faster than the tool allows yields nothing extra.
    let before_spam = a.count(&reg, "wood");
    for _ in 0..10 {
        a.send(&ClientMessage::Primary { origin: eye, dir: aim });
    }
    a.pump(Duration::from_millis(200));
    let gained = a.count(&reg, "wood") - before_spam;
    let per_hit = (wood_after - wood_before) / 4 + 2;
    assert!(gained <= per_hit * 2, "swing spam yielded {gained} wood (one normal hit is ~{per_hit}; one weakpoint hit is at most twice that)");

    // --- A second client (chosen to spawn near Alpha) sees the first one and vice versa.
    let mut b = TestClient::connect(server.addr, "Bravo", identity_spawning_near(a.position));
    b.wait_for_welcome();
    assert!(b.position.distance(a.position) < 400.0);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !(a.spawned_players.contains(&"Bravo".to_string()) && b.spawned_players.contains(&"Alpha".to_string())) {
        a.pump(Duration::from_millis(20));
        b.pump(Duration::from_millis(20));
    }
    assert!(a.spawned_players.contains(&"Bravo".to_string()), "Alpha did not see Bravo");
    assert!(b.spawned_players.contains(&"Alpha".to_string()), "Bravo did not see Alpha");

    // --- Persistence: disconnect, restart the server, reconnect with the same identity.
    let wood_saved = a.count(&reg, "wood");
    let pos_saved = a.position;
    a.transport.disconnect();
    b.transport.disconnect();
    drop(a);
    drop(b);
    std::thread::sleep(Duration::from_millis(300));
    server.stop();
    assert!(save.join("world.ron").exists(), "no save written on shutdown");

    let server2 = EmbeddedServer::start(config(save.clone())).expect("server restarts");
    let mut a2 = TestClient::connect(server2.addr, "Alpha", id_a);
    a2.wait_for_welcome();
    assert_eq!(a2.count(&reg, "wood"), wood_saved, "inventory lost across restart");
    assert!(a2.position.distance(pos_saved) < 1.0, "position lost: {} vs {}", a2.position, pos_saved);
    drop(server2);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn hosted_world_accepts_players_on_its_public_port() {
    let save = temp_save("hosted");
    let port = 38_000 + (std::process::id() % 2000) as u16;
    let cfg = ServerConfig { port, ..config(save.clone()) };
    let server = EmbeddedServer::start_hosted(cfg).expect("hosted server starts");
    assert_eq!(server.addr.port(), port);
    // A friend connects to the machine's port (any interface), not the loopback-only socket.
    let mut friend = TestClient::connect(SocketAddr::from(([127, 0, 0, 1], port)), "Friend", [0xE5; 16]);
    friend.wait_for_welcome();
    assert!(friend.welcome.is_some());
    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}

/// The EOS bridge tunnels netcode datagrams through a relay that changes the
/// addresses on both sides and splits big datagrams into P2P-sized fragments.
/// This runs the same relay logic over loopback UDP (no EOS needed) to check
/// that a client can join, and that real game traffic survives fragmentation.
#[test]
fn join_through_a_fragmenting_relay_like_the_eos_bridge() {
    use corrosion_eos::frag::{MAX_P2P_PACKET, Reassembler, Splitter};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let save = temp_save("relay");
    // A long message of the day makes the Welcome message span several
    // 1200-byte renet slices, which are too big for one EOS P2P packet.
    let motd: String = (0..90).map(|i| format!("Welcome line {i:02}. ")).collect();
    let server = EmbeddedServer::start(ServerConfig { motd: motd.clone(), ..config(save.clone()) }).expect("server starts");
    let front = UdpSocket::bind("127.0.0.1:0").unwrap();
    let back = UdpSocket::bind("127.0.0.1:0").unwrap();
    back.connect(server.addr).unwrap();
    front.set_nonblocking(true).unwrap();
    back.set_nonblocking(true).unwrap();
    let relay_addr = front.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let fragmented = Arc::new(AtomicUsize::new(0));
    let largest = Arc::new(AtomicUsize::new(0));
    let relay = {
        let (stop, fragmented, largest) = (Arc::clone(&stop), Arc::clone(&fragmented), Arc::clone(&largest));
        std::thread::spawn(move || {
            let (mut up_split, mut up_join) = (Splitter::default(), Reassembler::default());
            let (mut down_split, mut down_join) = (Splitter::default(), Reassembler::default());
            let mut client = None;
            let mut buf = [0u8; 2048];
            while !stop.load(Ordering::Relaxed) {
                while let Ok((n, from)) = front.recv_from(&mut buf) {
                    client = Some(from);
                    for p in up_split.split(&buf[..n]) {
                        assert!(p.len() <= MAX_P2P_PACKET);
                        if let Some(d) = up_join.push(&p) {
                            back.send(&d).unwrap();
                        }
                    }
                }
                while let Ok(n) = back.recv(&mut buf) {
                    largest.fetch_max(n, Ordering::Relaxed);
                    let packets = down_split.split(&buf[..n]);
                    if packets.len() > 1 {
                        fragmented.fetch_add(1, Ordering::Relaxed);
                    }
                    // Deliver fragments out of order, as P2P may.
                    for p in packets.iter().rev() {
                        assert!(p.len() <= MAX_P2P_PACKET);
                        if let (Some(d), Some(c)) = (down_join.push(p), client) {
                            front.send_to(&d, c).unwrap();
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };

    let mut c = TestClient::connect(relay_addr, "Tunneled", [0xE0; 16]);
    c.wait_for_welcome();
    assert!(c.inventory.is_some(), "inventory arrived through the relay");
    assert_eq!(c.welcome.as_ref().map(|w| w.motd.as_str()), Some(motd.as_str()), "large message intact after fragmentation");
    // The bulk world state and inventories exceed one P2P packet.
    c.pump(Duration::from_millis(500));
    stop.store(true, Ordering::Relaxed);
    relay.join().unwrap();
    eprintln!("largest datagram {} bytes, {} fragmented", largest.load(Ordering::Relaxed), fragmented.load(Ordering::Relaxed));
    assert!(fragmented.load(Ordering::Relaxed) > 0, "no datagram needed fragmenting; test does not cover the split path");
    drop(server);
    let _ = std::fs::remove_dir_all(save);
}

/// The server browser asks servers for their info on `port + 1`.
#[test]
fn server_answers_browser_queries_with_live_player_counts() {
    use corrosion_network::query::query_blocking;
    let save = temp_save("query");
    let server = EmbeddedServer::start(ServerConfig { name: "Query Test".into(), max_players: 12, ..config(save.clone()) }).expect("server starts");
    let (info, ping) = query_blocking(server.addr, Duration::from_secs(3)).expect("server answers queries");
    assert_eq!(info.name, "Query Test");
    assert_eq!((info.players, info.max_players), (0, 12));
    assert!(info.compatible());
    assert!(ping < Duration::from_secs(1));
    let mut c = TestClient::connect(server.addr, "Browser", [0xB0; 16]);
    c.wait_for_welcome();
    let (info, _) = query_blocking(server.addr, Duration::from_secs(3)).expect("still answering");
    assert_eq!(info.players, 1, "player count is live");
    drop(server);
    let _ = std::fs::remove_dir_all(save);
}

/// Ruins hold loot crates and are guarded by hostile scavengers.
#[test]
fn ruins_have_stocked_crates_and_hostile_guards() {
    let save = temp_save("ruins");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let ruin = wg.ruins().sites.first().expect("a ruin").clone();
    let mut c = TestClient::connect(server.addr, "Looter", [0x10; 16]);
    c.wait_for_welcome();
    let (spot, _) = ruin.crates[0];
    c.send(&ClientMessage::Chat(format!("/tp {} {}", spot.x + 1.0, spot.z + 1.0)));
    c.pump(Duration::from_secs(3));
    let crate_id = c
        .deployables
        .values()
        .find(|d| d.kind == corrosion_gameplay::deployables::DeployableKind::LootCrate && d.position.distance(spot) < 0.6)
        .map(|d| d.id)
        .expect("a loot crate stands at the crate spot");
    let n_crates = c.deployables.values().filter(|d| d.kind == corrosion_gameplay::deployables::DeployableKind::LootCrate).count();
    let total_spots: usize = wg.ruins().sites.iter().map(|r| r.crates.len()).sum();
    assert_eq!(n_crates, total_spots, "every crate spot is stocked");
    c.send(&ClientMessage::UseDeployable { id: crate_id });
    c.pump(Duration::from_millis(500));
    assert!(c.opened && c.opened_items > 0, "the crate opens and holds loot");
    let scavengers = c.entity_kinds.values().filter(|k| matches!(k, EntityKind::Animal { species: corrosion_gameplay::ai::Species::Scavenger })).count();
    assert!(scavengers >= ruin.guards.len().min(2), "guards are replicated ({scavengers})");
    // Standing among them gets you attacked.
    c.pump(Duration::from_secs(6));
    assert!(c.damage_taken > 0.0, "scavengers attack");
    drop(server);
    let _ = std::fs::remove_dir_all(save);
}

/// A pipe shotgun fires several pellets per shot: up close, most of them hit.
#[test]
fn shotgun_pellets_hit_at_close_range() {
    let reg = ItemRegistry::builtin();
    let save = temp_save("shotgun");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");
    let mut a = TestClient::connect(server.addr, "Gunner", [0xA7; 16]);
    a.wait_for_welcome();
    let mut b = TestClient::connect(server.addr, "Target", identity_spawning_near(a.position));
    b.wait_for_welcome();
    let spot = a.position;
    b.send(&ClientMessage::Chat(format!("/tp {} {}", spot.x, spot.z - 3.0)));
    b.pump(Duration::from_millis(500));
    a.send(&ClientMessage::Chat("/give handmade_shell 4".into()));
    equip(&mut a, &reg, "pipe_shotgun", 2);
    a.send(&ClientMessage::Reload);
    a.pump(Duration::from_millis(3500));
    b.pump(Duration::from_millis(50));
    let before = a.hits;
    let eye = a.position + Vec3::Y * 1.65;
    let dir = (b.position + Vec3::Y * 1.1 - eye).normalize();
    a.send(&ClientMessage::Primary { origin: eye, dir });
    a.pump(Duration::from_millis(400));
    b.pump(Duration::from_millis(100));
    let pellets_hit = a.hits - before;
    assert!(pellets_hit >= 3, "only {pellets_hit} pellets hit at 3 m");
    assert!(b.damage_taken > 13.0 * 2.0, "took only {} damage", b.damage_taken);
    drop(server);
    let _ = std::fs::remove_dir_all(save);
}

/// Big maps scale: a 4 km world stocks every ruin and lets players reach far corners.
#[test]
fn four_kilometre_world_is_playable() {
    let save = temp_save("big");
    let mut cfg = config(save.clone());
    cfg.world_size = 4096.0;
    cfg.allow_cheats = true;
    let started = Instant::now();
    let server = EmbeddedServer::start(cfg).expect("server starts");
    let mut c = TestClient::connect(server.addr, "Explorer", [0x4B; 16]);
    c.wait_for_welcome();
    let welcome = c.welcome.clone().unwrap();
    assert_eq!(welcome.world.size, 4096.0);
    let wg = WorldGen::new(welcome.world);
    let ruins = wg.ruins();
    assert!(ruins.sites.len() >= 30, "only {} ruins on a 4 km map", ruins.sites.len());
    // The ruin furthest from spawn.
    let far = ruins.sites.iter().max_by(|a, b| a.center.distance(c.position).total_cmp(&b.center.distance(c.position))).unwrap();
    c.send(&ClientMessage::Chat(format!("/tp {} {}", far.center.x + 14.0, far.center.z + 14.0)));
    c.pump(Duration::from_secs(3));
    assert!(c.position.distance(far.center) < 30.0, "teleported across the map");
    let crates = c.deployables.values().filter(|d| d.kind == corrosion_gameplay::deployables::DeployableKind::LootCrate).count();
    let spots: usize = ruins.sites.iter().map(|r| r.crates.len()).sum();
    assert_eq!(crates, spots);
    let guards = c.entity_kinds.values().filter(|k| matches!(k, EntityKind::Animal { species: corrosion_gameplay::ai::Species::Scavenger })).count();
    assert!(guards >= 1, "guards of the far ruin are replicated");
    eprintln!("4 km world: {} ruins, {spots} crates, joined and crossed in {:.1}s", ruins.sites.len(), started.elapsed().as_secs_f32());
    drop(server);
    let _ = std::fs::remove_dir_all(save);
}

/// Village traders sell for scrap, refuse distant customers and cannot be hurt.
#[test]
fn village_traders_trade_for_scrap() {
    let reg = ItemRegistry::builtin();
    let save = temp_save("trade");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let village = wg.ruins().sites.iter().find(|r| r.trader.is_some()).expect("a village").clone();
    let post = village.trader.unwrap();
    let mut c = TestClient::connect(server.addr, "Customer", [0x7A; 16]);
    c.wait_for_welcome();
    c.send(&ClientMessage::Chat(format!("/tp {} {}", post.x + 1.5, post.z)));
    c.send(&ClientMessage::Chat("/give scrap 50".into()));
    c.pump(Duration::from_secs(3));
    // The trader of this village: the one nearest its post.
    let trader = c
        .animals
        .iter()
        .filter(|(_, (s, _))| *s == corrosion_gameplay::ai::Species::Trader)
        .min_by(|a, b| a.1.1.distance(post).total_cmp(&b.1.1.distance(post)))
        .map(|(id, _)| NetId(*id))
        .expect("the trader is replicated");
    // Stand right next to where the trader is now (they potter about their post).
    let at = c.animals.get(&trader.0).map(|a| a.1).unwrap_or(post);
    c.send(&ClientMessage::Chat(format!("/tp {} {}", at.x + 1.2, at.z)));
    c.pump(Duration::from_secs(1));
    let offer = corrosion_gameplay::trade::OFFERS.iter().position(|o| o.get.0 == "bandage").unwrap() as u8;
    c.send(&ClientMessage::Trade { trader, offer });
    c.pump(Duration::from_millis(500));
    assert_eq!(c.count(&reg, "bandage"), 3, "bought bandages; notices {:?}", c.notices);
    assert_eq!(c.count(&reg, "scrap"), 40);
    // Hitting the trader does nothing.
    let eye = c.position + Vec3::Y * 1.65;
    let to = (post + Vec3::Y * 1.2 - eye).normalize();
    for _ in 0..3 {
        c.send(&ClientMessage::Primary { origin: eye, dir: to });
        c.pump(Duration::from_millis(400));
    }
    assert!(c.entity_kinds.contains_key(&trader.0), "the trader is still there");
    // Too far away: refused.
    c.send(&ClientMessage::Chat(format!("/tp {} {}", post.x + 40.0, post.z + 40.0)));
    c.pump(Duration::from_secs(1));
    c.send(&ClientMessage::Trade { trader, offer });
    c.pump(Duration::from_millis(500));
    assert_eq!(c.count(&reg, "bandage"), 3);
    assert!(c.notices.iter().any(|n| n.contains("Walk up to a trader")));
    drop(server);
    let _ = std::fs::remove_dir_all(save);
}

/// A rain barrel left out in a storm fills up, and drinking from it quenches thirst.
#[test]
fn rain_barrels_fill_in_the_rain_and_quench_thirst() {
    let reg = ItemRegistry::builtin();
    let save = temp_save("barrel");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");
    let mut a = TestClient::connect(server.addr, "Collector", [0xBA; 16]);
    a.wait_for_welcome();
    equip(&mut a, &reg, "rain_barrel", 2);
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let mut barrel = None;
    for k in 0..16 {
        let ang = k as f32 * 0.4;
        let p = a.position + Vec3::new(ang.cos(), 0.0, ang.sin()) * 2.5;
        a.send(&ClientMessage::Deploy { aim: Vec3::new(p.x, wg.ground_height(p.x, p.z), p.z), yaw: 0.0 });
        a.pump(Duration::from_millis(250));
        barrel = a.deployables.values().find(|d| d.kind == corrosion_gameplay::deployables::DeployableKind::RainBarrel).cloned();
        if barrel.is_some() {
            break;
        }
    }
    let barrel = barrel.unwrap_or_else(|| panic!("no barrel placed: {:?}", a.notices));
    assert_eq!(barrel.fuel_left, 0.0, "barrels start empty");
    // Empty: drinking does nothing but tell you why.
    a.send(&ClientMessage::UseDeployable { id: barrel.id });
    a.pump(Duration::from_millis(300));
    assert!(a.notices.iter().any(|n| n.contains("empty")));
    a.send(&ClientMessage::Chat("/weather storm".into()));
    let deadline = Instant::now() + Duration::from_secs(40);
    while a.deployables[&barrel.id.0].fuel_left < 5.0 && Instant::now() < deadline {
        a.pump(Duration::from_millis(500));
    }
    let stored = a.deployables[&barrel.id.0].fuel_left;
    assert!(stored >= 5.0, "barrel only gathered {stored} L");
    let thirsty = a.water;
    a.send(&ClientMessage::UseDeployable { id: barrel.id });
    a.pump(Duration::from_millis(500));
    assert!(a.water > thirsty + 4.0, "drinking raised water from {thirsty} to {}", a.water);
    assert!(a.deployables[&barrel.id.0].fuel_left < stored, "the barrel lost what was drunk");
    drop(server);
    let _ = std::fs::remove_dir_all(save);
}

#[test]
fn tool_cupboard_authorises_friends_on_a_base() {
    use corrosion_gameplay::building::PieceKind;
    use corrosion_gameplay::deployables::DeployableKind;
    let reg = ItemRegistry::builtin();
    let save = temp_save("cupboard");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");

    let mut a = TestClient::connect(server.addr, "Owner", [0xD4; 16]);
    a.wait_for_welcome();
    a.send(&ClientMessage::Chat("/give wood 3000".into()));
    a.send(&ClientMessage::Chat("/give metal_fragments 100".into()));
    equip(&mut a, &reg, "building_plan", 2);
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    for k in 0..16 {
        let ang = k as f32 * 0.4;
        let aim_xz = a.position + Vec3::new(ang.cos(), 0.0, ang.sin()) * 3.5;
        let aim = Vec3::new(aim_xz.x, wg.ground_height(aim_xz.x, aim_xz.z), aim_xz.z);
        a.send(&ClientMessage::Build { kind: PieceKind::Foundation, aim, yaw: 0.0, rotation: 0 });
        a.pump(Duration::from_millis(250));
        if !a.buildings.is_empty() {
            break;
        }
    }
    let b0 = a.buildings.values().next().cloned().unwrap_or_else(|| panic!("no foundation: {:?}", a.notices));
    let world = |l: Vec3| b0.origin + Vec3::new(l.x * b0.yaw.cos() + l.z * b0.yaw.sin(), l.y, -l.x * b0.yaw.sin() + l.z * b0.yaw.cos());

    // Put a cupboard on the foundation; a second one is refused.
    equip(&mut a, &reg, "tool_cupboard", 3);
    let mut cupboard = None;
    for y in [0.2, 0.5, 0.9] {
        a.send(&ClientMessage::Deploy { aim: world(Vec3::new(0.6, y, 0.6)), yaw: 0.0 });
        a.pump(Duration::from_millis(300));
        cupboard = a.deployables.values().find(|d| d.kind == DeployableKind::ToolCupboard).cloned();
        if cupboard.is_some() {
            break;
        }
    }
    let cupboard = cupboard.unwrap_or_else(|| panic!("no cupboard placed: {:?}", a.notices));
    assert!(cupboard.attached_to.is_some(), "cupboard not tied to the building");
    equip(&mut a, &reg, "tool_cupboard", 3);
    a.send(&ClientMessage::Deploy { aim: world(Vec3::new(-0.6, cupboard.position.y - b0.origin.y, -0.6)), yaw: 0.0 });
    a.pump(Duration::from_millis(300));
    assert!(a.notices.iter().any(|n| n.contains("already has a tool cupboard")), "second cupboard allowed: {:?}", a.notices);

    // A friend cannot build until they use the cupboard.
    let mut b = TestClient::connect(server.addr, "Friend", identity_spawning_near(a.position));
    b.wait_for_welcome();
    b.send(&ClientMessage::Chat("/give wood 500".into()));
    equip(&mut b, &reg, "building_plan", 2);
    b.send(&ClientMessage::Chat(format!("/tp {} {}", cupboard.position.x + 1.6, cupboard.position.z + 1.6)));
    b.pump(Duration::from_millis(400));
    let wall = ClientMessage::Build { kind: PieceKind::Wall, aim: world(Vec3::new(1.4, 1.0, 0.0)), yaw: 0.0, rotation: 0 };
    b.send(&wall);
    b.pump(Duration::from_millis(300));
    assert!(b.notices.iter().any(|n| n.contains("not authorised")), "stranger could build: {:?}", b.notices);
    assert_eq!(b.buildings[&b0.id.0].pieces.len(), 1);

    b.send(&ClientMessage::UseDeployable { id: cupboard.id });
    b.pump(Duration::from_millis(300));
    assert!(b.notices.iter().any(|n| n.contains("now authorised")), "authorising failed: {:?}", b.notices);
    b.send(&wall);
    b.pump(Duration::from_millis(400));
    assert_eq!(b.buildings[&b0.id.0].pieces.len(), 2, "authorised friend could not build: {:?}", b.notices);

    // Using it again removes the authorisation.
    b.send(&ClientMessage::UseDeployable { id: cupboard.id });
    b.pump(Duration::from_millis(300));
    assert!(b.notices.iter().any(|n| n.contains("no longer authorised")), "deauthorising failed: {:?}", b.notices);
    b.notices.clear();
    b.send(&ClientMessage::Build { kind: PieceKind::Doorway, aim: world(Vec3::new(-1.4, 1.0, 0.0)), yaw: 0.0, rotation: 0 });
    b.pump(Duration::from_millis(300));
    assert!(b.notices.iter().any(|n| n.contains("not authorised")), "deauthorised friend could still build: {:?}", b.notices);
    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn explosive_charges_breach_stone_but_not_through_walls() {
    use corrosion_gameplay::building::{PieceKind, Tier};
    let reg = ItemRegistry::builtin();
    let save = temp_save("explosives");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");

    let mut a = TestClient::connect(server.addr, "Raider", [0xE5; 16]);
    a.wait_for_welcome();
    a.send(&ClientMessage::Chat("/give wood 3000".into()));
    a.send(&ClientMessage::Chat("/give stone 3000".into()));
    equip(&mut a, &reg, "building_plan", 2);
    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    for k in 0..16 {
        let ang = k as f32 * 0.4;
        let aim_xz = a.position + Vec3::new(ang.cos(), 0.0, ang.sin()) * 3.5;
        let aim = Vec3::new(aim_xz.x, wg.ground_height(aim_xz.x, aim_xz.z), aim_xz.z);
        a.send(&ClientMessage::Build { kind: PieceKind::Foundation, aim, yaw: 0.0, rotation: 0 });
        a.pump(Duration::from_millis(250));
        if !a.buildings.is_empty() {
            break;
        }
    }
    let b0 = a.buildings.values().next().cloned().unwrap_or_else(|| panic!("no foundation: {:?}", a.notices));
    let world = |l: Vec3| b0.origin + Vec3::new(l.x * b0.yaw.cos() + l.z * b0.yaw.sin(), l.y, -l.x * b0.yaw.sin() + l.z * b0.yaw.cos());
    a.send(&ClientMessage::Build { kind: PieceKind::Wall, aim: world(Vec3::new(1.4, 1.0, 0.0)), yaw: 0.0, rotation: 0 });
    a.pump(Duration::from_millis(400));
    let wall = a.buildings[&b0.id.0].pieces.iter().find(|p| p.kind == PieceKind::Wall).map(|p| p.id).unwrap_or_else(|| panic!("no wall: {:?}", a.notices));
    // A second room beyond the wall: within blast range, but shielded by the wall.
    let side = world(Vec3::new(2.2, 0.0, 3.2));
    a.send(&ClientMessage::Chat(format!("/tp {} {}", side.x, side.z)));
    a.pump(Duration::from_millis(400));
    a.send(&ClientMessage::Build { kind: PieceKind::Foundation, aim: world(Vec3::new(3.0, 0.0, 0.0)), yaw: 0.0, rotation: 0 });
    a.pump(Duration::from_millis(300));
    a.send(&ClientMessage::Build { kind: PieceKind::Wall, aim: world(Vec3::new(4.4, 1.0, 0.0)), yaw: 0.0, rotation: 0 });
    a.pump(Duration::from_millis(400));
    let pieces = a.buildings[&b0.id.0].pieces.clone();
    assert_eq!(pieces.len(), 4, "two foundations and two walls expected: {:?}", a.notices);
    let far_wall = pieces.iter().find(|p| p.kind == PieceKind::Wall && p.id != wall).map(|p| p.id).unwrap();
    equip(&mut a, &reg, "hammer", 3);
    for p in &pieces {
        a.send(&ClientMessage::Upgrade { piece: p.id, tier: Tier::Stone });
    }
    a.pump(Duration::from_millis(400));
    assert!(a.buildings[&b0.id.0].pieces.iter().all(|p| p.tier == Tier::Stone), "upgrade failed: {:?}", a.notices);

    // Raider outside one side of the wall, a bystander right behind the other side.
    let at = |c: &mut TestClient, l: Vec3| {
        let p = world(l);
        c.send(&ClientMessage::Chat(format!("/tp {} {}", p.x, p.z)));
        c.pump(Duration::from_millis(400));
    };
    at(&mut a, Vec3::new(-3.8, 0.0, 0.0));
    let mut b = TestClient::connect(server.addr, "Bystander", identity_spawning_near(a.position));
    b.wait_for_welcome();
    b.send(&ClientMessage::Chat("/tp 0 0".into()));
    b.pump(Duration::from_millis(200));
    at(&mut b, Vec3::new(6.2, 0.0, 0.0));
    a.send(&ClientMessage::Chat("/give explosive_charge 3".into()));
    equip(&mut a, &reg, "explosive_charge", 4);

    let throw = |a: &mut TestClient, target: Vec3| {
        let eye = a.position + Vec3::Y * 1.6;
        // Aim a little high: the charge drops on its way.
        let dir = (target + Vec3::Y * 0.12 * eye.distance(target) - eye).normalize();
        a.send(&ClientMessage::Primary { origin: eye, dir });
        a.pump(Duration::from_millis(1200));
    };
    let wall_health = |c: &TestClient| c.buildings.get(&b0.id.0).and_then(|b| b.pieces.iter().find(|p| p.id == wall)).map(|p| p.health);
    let start_health = wall_health(&a).unwrap();
    throw(&mut a, world(Vec3::new(1.3, 1.6, 0.0)));
    a.pump(Duration::from_millis(4600));
    b.pump(Duration::from_millis(100));
    let after_one = wall_health(&a);
    assert!(after_one.is_some_and(|h| h < start_health * 0.75), "one charge: wall {after_one:?} of {start_health}; notices {:?}", a.notices);
    assert_eq!(b.damage_taken, 0.0, "the blast went through the stone wall");
    let behind: Vec<f32> = a.buildings[&b0.id.0].pieces.iter().filter(|p| p.id != wall && p.id != pieces[0].id).map(|p| p.health).collect();
    let far = a.buildings[&b0.id.0].pieces.iter().find(|p| p.id == far_wall).map(|p| p.health);
    assert_eq!(far, Some(Tier::Stone.max_health()), "the wall behind the wall was damaged (others behind: {behind:?})");
    assert_eq!(a.damage_taken, 0.0, "raider 5 m away was hurt");

    for _ in 0..2 {
        throw(&mut a, world(Vec3::new(1.3, 1.6, 0.0)));
        a.pump(Duration::from_millis(4600));
    }
    assert_eq!(wall_health(&a), None, "three charges did not destroy the stone wall");

    // In the open, a charge hurts people nearby.
    let ground = world(Vec3::new(-7.0, 0.0, 0.0));
    let ground = Vec3::new(ground.x, wg.ground_height(ground.x, ground.z), ground.z);
    b.send(&ClientMessage::Chat(format!("/tp {} {}", ground.x + 1.5, ground.z + 1.5)));
    b.pump(Duration::from_millis(400));
    throw(&mut a, ground);
    a.pump(Duration::from_millis(4600));
    b.pump(Duration::from_millis(200));
    assert!(b.damage_taken > 20.0, "bystander next to an open-air blast took {} damage", b.damage_taken);
    assert_eq!(a.count(&reg, "explosive_charge"), 0, "charges were not used up");
    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn tree_weakpoint_doubles_gather_damage_and_syncs_late_joiners() {
    use corrosion_gameplay::gathering::NodeTable;
    use corrosion_world::objects::{WEAKPOINT_COUNT, default_weakpoint_index};

    let reg = ItemRegistry::builtin();
    let save = temp_save("weakpoint");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let server = EmbeddedServer::start(cfg).expect("server starts");
    let mut a = TestClient::connect(server.addr, "Miner", [0xC8; 16]);
    a.wait_for_welcome();
    let (tree, _) = find_tree(a.position);
    let node_table = NodeTable::builtin(&reg);
    let def = node_table.get(tree.kind).expect("tree has a node definition");
    let max_health = def.health * tree.scale;
    let starting_index = default_weakpoint_index(tree.id);
    let hidden_spot = tree.weakpoint(starting_index).expect("tree has a weakpoint");
    let radius = match tree.collider().unwrap() {
        corrosion_world::collision::Shape::Cylinder { radius, .. } => radius,
        _ => panic!("tree collider should be cylindrical"),
    };
    assert!(!a.weakpoints.contains_key(&tree.id), "an untouched node must not show a marker");
    equip(&mut a, &reg, "stone_hatchet", 2);

    let wg = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let hit_spot = |player: &mut TestClient, spot: corrosion_world::objects::ObjectWeakpoint| {
        let mut stand = tree.position + spot.normal * (radius + 0.9);
        stand.y = wg.ground_height(stand.x, stand.z);
        player.send(&ClientMessage::Chat(format!("/tp {} {}", stand.x, stand.z)));
        player.pump(Duration::from_millis(400));
        let origin = player.position + Vec3::Y * 1.65;
        let dir = (spot.position - origin).normalize();
        (origin, dir)
    };

    // The first strike starts mining but cannot be critical before an X is shown.
    let (eye, dir) = hit_spot(&mut a, hidden_spot);
    a.send(&ClientMessage::Primary { origin: eye, dir });
    a.pump(Duration::from_millis(350));
    assert_eq!(a.node_hits.len(), 1, "weakpoint strike did not gather: {:?}", a.notices);
    let first_fraction = a.node_hits[0].2;
    let next_index = (starting_index + 1) % WEAKPOINT_COUNT;
    assert_eq!(a.weakpoints.get(&tree.id), Some(&next_index), "the target marker did not advance");

    let mut b = TestClient::connect(server.addr, "Latecomer", identity_spawning_near(a.position));
    b.wait_for_welcome();
    assert_eq!(b.weakpoints.get(&tree.id), Some(&next_index), "late joiner missed the saved weakpoint state");

    // Hit the now-visible X for twice the normal damage.
    a.pump(Duration::from_millis(900));
    let active_spot = tree.weakpoint(next_index).unwrap();
    let (critical_eye, critical_dir) = hit_spot(&mut a, active_spot);
    a.send(&ClientMessage::Primary { origin: critical_eye, dir: critical_dir });
    a.pump(Duration::from_millis(350));
    assert_eq!(a.node_hits.len(), 2, "follow-up strike did not gather: {:?}", a.notices);
    assert_eq!(a.node_hits[1].0, tree.id, "the weakpoint ray hit a different object");
    let active_hit_distance = tree.collider().unwrap().closest_point(a.node_hits[1].1).distance(active_spot.position);
    assert!(active_hit_distance <= corrosion_gameplay::gathering::WEAKPOINT_HIT_RADIUS, "ray hit was {active_hit_distance:.3} m from active marker");
    let next_marker = (next_index + 1) % WEAKPOINT_COUNT;
    assert_eq!(a.weakpoints.get(&tree.id), Some(&next_marker));

    // Hit the previous marker again; it is now an ordinary strike.
    a.pump(Duration::from_millis(900));
    let (ordinary_eye, ordinary_dir) = hit_spot(&mut a, active_spot);
    a.send(&ClientMessage::Primary { origin: ordinary_eye, dir: ordinary_dir });
    a.pump(Duration::from_millis(350));
    assert_eq!(a.node_hits.len(), 3, "ordinary follow-up strike did not gather: {:?}", a.notices);
    let weakpoint_damage = (first_fraction - a.node_hits[1].2) * max_health;
    let ordinary_damage = (a.node_hits[1].2 - a.node_hits[2].2) * max_health;
    assert!(weakpoint_damage > ordinary_damage * 1.8, "weakpoint damage {weakpoint_damage} vs ordinary {ordinary_damage}");

    drop(b);
    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn master_server_lists_only_verified_servers() {
    use corrosion_network::master::{fetch_list, heartbeat};
    use corrosion_network::query::query_blocking;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let mut master = corrosion_server::master::Master::bind("127.0.0.1:0".parse().unwrap()).expect("master binds");
    let master_addr = master.local_addr();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = std::thread::spawn(move || master.run(&flag));

    // A heartbeat for a port where no server answers is never listed.
    let liar = UdpSocket::bind("127.0.0.1:0").unwrap();
    liar.send_to(&heartbeat(9), master_addr).unwrap();

    let save = temp_save("master");
    let mut cfg = config(save.clone());
    cfg.name = "Listed Server".into();
    cfg.master_servers = vec![master_addr.to_string()];
    let server = EmbeddedServer::start(cfg).expect("server starts");

    // The first heartbeat goes out about a second after start.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut listed = Vec::new();
    while Instant::now() < deadline {
        listed = fetch_list(master_addr, Duration::from_secs(1)).unwrap_or_default();
        if !listed.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(listed, vec![server.addr], "master list");
    let (info, _) = query_blocking(listed[0], Duration::from_secs(2)).expect("listed server answers");
    assert_eq!(info.name, "Listed Server");
    assert_eq!(info.port, server.addr.port());

    stop.store(true, Ordering::Relaxed);
    thread.join().unwrap();
    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}

#[test]
fn planter_planting_and_crop_state_survive_server_restart() {
    use corrosion_gameplay::deployables::{CropKind, DeployableKind};

    let reg = ItemRegistry::builtin();
    let save = temp_save("planter");
    let mut cfg = config(save.clone());
    cfg.allow_cheats = true;
    let mut server = EmbeddedServer::start(cfg.clone()).expect("server starts");
    let identity = [0xB7; 16];
    let mut player = TestClient::connect(server.addr, "Gardener", identity);
    player.wait_for_welcome();
    equip(&mut player, &reg, "planter_box", 3);

    let world = WorldGen::new(WorldSettings { seed: 1337, size: 2048.0 });
    let mut planter = None;
    for k in 0..24 {
        let angle = k as f32 * 0.4;
        let point = player.position + Vec3::new(angle.cos(), 0.0, angle.sin()) * 2.5;
        player.send(&ClientMessage::Deploy {
            aim: Vec3::new(point.x, world.ground_height(point.x, point.z), point.z),
            yaw: 0.0,
        });
        player.pump(Duration::from_millis(250));
        planter = player.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox).cloned();
        if planter.is_some() {
            break;
        }
    }
    let planter = planter.unwrap_or_else(|| panic!("no planter placed: {:?}", player.notices));

    // Holding no seed must not create a crop.
    player.send(&ClientMessage::UseDeployable { id: planter.id });
    player.pump(Duration::from_millis(250));
    assert!(player.deployables[&planter.id.0].crop.is_none());
    assert!(player.notices.iter().any(|n| n.contains("plantable seeds/spores")));

    equip(&mut player, &reg, "berry_seed", 4);
    player.send(&ClientMessage::UseDeployable { id: planter.id });
    player.pump(Duration::from_millis(300));
    let planted = player.deployables[&planter.id.0].crop.expect("seed should plant");
    assert_eq!(planted.kind, CropKind::RedBerry);
    assert_eq!(player.count(&reg, "berry_seed"), 0, "planting should consume exactly one seed");

    equip(&mut player, &reg, "planter_box", 3);
    let mut mushroom_planter = None;
    for k in 0..24 {
        let angle = k as f32 * 0.4;
        let point = player.position + Vec3::new(angle.cos(), 0.0, angle.sin()) * 2.5;
        player.send(&ClientMessage::Deploy {
            aim: Vec3::new(point.x, world.ground_height(point.x, point.z), point.z),
            yaw: 0.0,
        });
        player.pump(Duration::from_millis(250));
        mushroom_planter = player.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox && d.id != planter.id).cloned();
        if mushroom_planter.is_some() {
            break;
        }
    }
    let mushroom_planter = mushroom_planter.unwrap_or_else(|| panic!("no second planter placed: {:?}", player.notices));
    equip(&mut player, &reg, "mushroom_spore", 4);
    player.send(&ClientMessage::UseDeployable { id: mushroom_planter.id });
    player.pump(Duration::from_millis(300));
    let mushroom_crop = player.deployables[&mushroom_planter.id.0].crop.expect("mushroom spores should plant");
    assert_eq!(mushroom_crop.kind, CropKind::Mushroom);
    assert_eq!(player.count(&reg, "mushroom_spore"), 0, "planting should consume the spores");

    equip(&mut player, &reg, "planter_box", 3);
    let mut hemp_planter = None;
    for k in 0..24 {
        let angle = k as f32 * 0.4;
        let point = player.position + Vec3::new(angle.cos(), 0.0, angle.sin()) * 2.5;
        player.send(&ClientMessage::Deploy {
            aim: Vec3::new(point.x, world.ground_height(point.x, point.z), point.z),
            yaw: 0.0,
        });
        player.pump(Duration::from_millis(250));
        hemp_planter = player.deployables.values().find(|d| d.kind == DeployableKind::PlanterBox && d.id != planter.id && d.id != mushroom_planter.id).cloned();
        if hemp_planter.is_some() {
            break;
        }
    }
    let hemp_planter = hemp_planter.unwrap_or_else(|| panic!("no third planter placed: {:?}", player.notices));
    equip(&mut player, &reg, "hemp_seed", 3);
    player.send(&ClientMessage::UseDeployable { id: hemp_planter.id });
    player.pump(Duration::from_millis(300));
    let hemp_crop = player.deployables[&hemp_planter.id.0].crop.expect("hemp seeds should plant");
    assert_eq!(hemp_crop.kind, CropKind::Hemp);
    assert_eq!(player.count(&reg, "hemp_seed"), 0, "planting should consume the seeds");

    player.transport.disconnect();
    drop(player);
    std::thread::sleep(Duration::from_millis(150));
    server.stop();

    let server = EmbeddedServer::start(cfg).expect("server restarts");
    let mut returning = TestClient::connect(server.addr, "Gardener", identity);
    returning.wait_for_welcome();
    returning.pump(Duration::from_millis(250));
    let saved = returning.deployables.get(&planter.id.0).and_then(|d| d.crop).expect("crop should survive restart");
    assert_eq!(saved.kind, CropKind::RedBerry);
    let saved_mushroom = returning.deployables.get(&mushroom_planter.id.0).and_then(|d| d.crop).expect("mushroom crop should survive restart");
    assert_eq!(saved_mushroom.kind, CropKind::Mushroom);
    let saved_hemp = returning.deployables.get(&hemp_planter.id.0).and_then(|d| d.crop).expect("hemp crop should survive restart");
    assert_eq!(saved_hemp.kind, CropKind::Hemp);
    drop(server);
    let _ = std::fs::remove_dir_all(&save);
}
