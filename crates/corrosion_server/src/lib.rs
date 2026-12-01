//! The CORROSION authoritative game server.
//!
//! Runs headless on Bevy's ECS (no renderer). It can run as a dedicated
//! server process (`corrosion-server`) or embedded in the game client on a
//! background thread for single player; both use the same code and the same
//! UDP protocol.

pub mod animals;
pub mod combat;
pub mod config;
pub mod net;
pub mod master;
pub mod operator;
pub mod persistence;
pub mod players;
pub mod query;
pub mod ruin_sites;
pub mod state;
pub mod structures;
pub mod trade;
pub mod world;

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use bevy_renet::netcode::{NetcodeServerPlugin, NetcodeServerTransport, ServerAuthentication, ServerConfig as NetcodeConfig};
use bevy_renet::{RenetReceive, RenetSend, RenetServer, RenetServerPlugin};
use corrosion_items::GameData;
use corrosion_network::{PROTOCOL_ID, connection_config};

pub use config::ServerConfig;
use state::*;

/// Server systems (gameplay, replication, persistence).
pub struct ServerPlugin;

impl Plugin for ServerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingConnections>()
            .add_message::<Incoming>()
            .add_observer(net::on_server_event)
            .add_systems(Startup, world::spawn_saved_drops)
            .add_systems(PreUpdate, (net::process_connections, net::receive_messages).chain().after(RenetReceive))
            .add_systems(
                Update,
                (
                    world::tick_world,
                    players::handle_moves,
                    players::handle_actions,
                    combat::handle_combat,
                    structures::handle_structures,
                    structures::tick_deployables,
                    animals::manage_population,
                    animals::tick_animals,
                    players::tick_crafting,
                    players::tick_vitals,
                    world::autosave,
                    world::handle_shutdown,
                )
                    .chain(),
            )
            .add_systems(PostUpdate, (players::sync_players, world::replicate).chain().before(RenetSend))
            .add_systems(Update, query::answer_queries)
            .add_systems(Update, trade::handle_trades.after(players::handle_actions))
            .add_systems(
                Update,
                operator::process_console
                    .after(world::autosave)
                    .before(world::handle_shutdown)
                    .run_if(resource_exists::<operator::OperatorConsole>),
            )
            .init_resource::<ruin_sites::RuinSites>()
            .add_systems(Update, ruin_sites::manage_ruins.after(animals::tick_animals));
    }
}

/// Loads (or creates) the world described by `config`.
pub fn load_state(config: ServerConfig) -> Result<ServerState, String> {
    let data = GameData::load(config.data_dir.as_deref()).map_err(|e| format!("game data: {e}"))?;
    let mut state = ServerState::new(config, data);
    match persistence::read_save(&state.config.save_dir) {
        Ok(Some(save)) => {
            if save.world != state.world_settings() {
                warn!(
                    "Save was created with seed {} size {}; using the saved world instead of the configured one",
                    save.world.seed, save.world.size
                );
                let mut cfg = state.config.clone();
                cfg.world_seed = save.world.seed;
                cfg.world_size = save.world.size;
                let data = (*state.data).clone();
                state = ServerState::new(cfg, data);
            }
            state.clock = save.world_time;
            state.last_save = save.world_time;
            state.time_of_day = save.time_of_day;
            if save.worldgen == corrosion_world::WORLDGEN_VERSION {
                state.nodes = save.nodes;
            } else {
                // Object ids from an older generator may now name different trees and
                // rocks; forget their depletion instead of removing the wrong ones.
                warn!(
                    "World saved with world generator v{} (now v{}): natural resources are reset; buildings and players are kept",
                    save.worldgen,
                    corrosion_world::WORLDGEN_VERSION
                );
            }
            state.offline_players = save.players;
            state.saved_drops = save.dropped_items;
            state.buildings = save.buildings;
            for b in &mut state.buildings.buildings {
                b.update_stability();
            }
            for b in &state.buildings.buildings {
                state.structures.set_building(b);
            }
            state.next_deployable = save.next_deployable.max(save.deployables.iter().map(|d| d.id.0).max().unwrap_or(0));
            for d in save.deployables {
                state.structures.set_deployable(&d);
                state.deployables.insert(d.id, d);
            }
            info!(
                "Loaded world from {} (age {:.0}s, {} known players, {} building pieces, {} deployables)",
                state.config.save_dir.display(),
                state.clock,
                state.offline_players.len(),
                state.buildings.piece_count(),
                state.deployables.len()
            );
        }
        Ok(None) => info!("Creating new world: seed {} size {}", state.config.world_seed, state.config.world_size),
        Err(e) => return Err(format!("cannot load save: {e}")),
    }
    Ok(state)
}

/// Builds the server app around an already-bound UDP socket.
pub fn build_app(state: ServerState, socket: UdpSocket, query: Option<UdpSocket>, shutdown: ShutdownSignal, with_logging: bool) -> Result<App, String> {
    let tick = Duration::from_secs_f64(1.0 / state.config.tick_rate as f64);
    let public_addr = socket.local_addr().map_err(|e| e.to_string())?;
    let current_time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|e| e.to_string())?;
    let netcode = NetcodeConfig {
        current_time,
        max_clients: state.config.max_players,
        protocol_id: PROTOCOL_ID,
        public_addresses: vec![public_addr],
        authentication: ServerAuthentication::Unsecure,
    };
    let transport = NetcodeServerTransport::new(netcode, socket).map_err(|e| e.to_string())?;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(tick)));
    if with_logging {
        app.add_plugins(bevy::log::LogPlugin { filter: "info,corrosion_server=info".into(), ..default() });
    }
    app.add_plugins((RenetServerPlugin, NetcodeServerPlugin))
        .insert_resource(RenetServer::new(connection_config()))
        .insert_resource(transport)
        .insert_resource(state)
        .insert_resource(shutdown)
        .add_plugins(ServerPlugin);
    if let Some(q) = query {
        app.insert_resource(query::QuerySocket::new(q));
    }
    Ok(app)
}

/// Runs a dedicated server until shutdown. Blocks the calling thread.
pub fn run_dedicated(config: ServerConfig, shutdown: ShutdownSignal) -> Result<(), String> {
    let addr = SocketAddr::new(config.bind_address, config.port);
    let socket = UdpSocket::bind(addr).map_err(|e| format!("cannot bind {addr}: {e}"))?;
    let query = query::QuerySocket::bind(config.bind_address, config.port);
    let state = load_state(config)?;
    let mut app = build_app(state, socket, query, shutdown, true)?;
    let (_console, _reader) = operator::start_console()?;
    app.insert_resource(_console);
    info!("CORROSION server listening on udp://{addr}");
    app.run();
    Ok(())
}

/// A server running on a background thread inside the game client.
pub struct EmbeddedServer {
    pub addr: SocketAddr,
    shutdown: ShutdownSignal,
    thread: Option<JoinHandle<()>>,
}

impl EmbeddedServer {
    /// Loads the world and starts serving on `127.0.0.1` with an OS-assigned port
    /// (private single player).
    pub fn start(config: ServerConfig) -> Result<Self, String> {
        let socket = UdpSocket::bind("127.0.0.1:0").map_err(|e| format!("cannot bind loopback socket: {e}"))?;
        // Queries stay on loopback too: a private world is not listed on the LAN.
        let port = socket.local_addr().map_err(|e| e.to_string())?.port();
        let query = UdpSocket::bind(("127.0.0.1", port.wrapping_add(1))).and_then(|s| s.set_nonblocking(true).map(|()| s)).ok();
        Self::start_on(config, socket, query)
    }

    /// Hosts the world on all interfaces at `config.port`, so friends can join
    /// (directly, via port forwarding, or through a playit.gg UDP tunnel).
    /// `addr` is still a loopback address for the host's own client.
    pub fn start_hosted(config: ServerConfig) -> Result<Self, String> {
        let port = config.port;
        let socket = UdpSocket::bind(("0.0.0.0", port)).map_err(|e| format!("cannot listen on UDP port {port}: {e}"))?;
        let query = query::QuerySocket::bind(std::net::IpAddr::from([0, 0, 0, 0]), port);
        let mut s = Self::start_on(config, socket, query)?;
        s.addr = SocketAddr::from(([127, 0, 0, 1], port));
        Ok(s)
    }

    fn start_on(mut config: ServerConfig, socket: UdpSocket, query: Option<UdpSocket>) -> Result<Self, String> {
        let addr = socket.local_addr().map_err(|e| e.to_string())?;
        // Report the port actually bound (browser entries and master heartbeats use it).
        config.port = addr.port();
        let state = load_state(config)?;
        let shutdown = ShutdownSignal(Arc::new(AtomicBool::new(false)));
        let signal = shutdown.clone();
        // `App` is not `Send`, so it is built on the server thread itself.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let thread = std::thread::Builder::new()
            .name("corrosion-server".into())
            .spawn(move || match build_app(state, socket, query, signal, false) {
                Ok(mut app) => {
                    let _ = ready_tx.send(Ok(()));
                    app.run();
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { addr, shutdown, thread: Some(thread) })
    }

    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Requests a graceful shutdown (save + exit) and waits for it.
    pub fn stop(&mut self) {
        self.shutdown.0.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while !t.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if t.is_finished() {
                let _ = t.join();
            } else {
                eprintln!("embedded server did not stop within 10 s");
            }
        }
    }
}

impl Drop for EmbeddedServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod worldgen_tests {
    use super::*;
    use corrosion_world::objects::ObjectId;

    #[test]
    fn saves_from_an_older_world_generator_forget_depleted_nodes() {
        let dir = std::env::temp_dir().join(format!("corrosion-worldgen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = ServerConfig { save_dir: dir.clone(), autosave_secs: 0, ..Default::default() };
        let mut state = load_state(config.clone()).unwrap();
        let id = ObjectId::new(corrosion_shared::ChunkCoord::new(5, 5), 3);
        state.nodes.depleted.insert(id, 1e9);
        state.time_of_day = 7.0;
        let mut save = persistence::SaveData {
            version: persistence::SAVE_VERSION,
            world: state.world_settings(),
            world_time: 5.0,
            time_of_day: state.time_of_day,
            nodes: state.nodes.clone(),
            players: Default::default(),
            buildings: Default::default(),
            deployables: Vec::new(),
            next_deployable: 0,
            worldgen: corrosion_world::WORLDGEN_VERSION,
            dropped_items: Vec::new(),
        };
        assert_eq!(save.worldgen, corrosion_world::WORLDGEN_VERSION);
        persistence::write_save(&dir, &save).unwrap();
        // Same generator: depletion survives.
        assert!(load_state(config.clone()).unwrap().nodes.depleted.contains_key(&id));
        // Older generator: depletion is dropped, the rest is kept.
        save.worldgen = 1;
        persistence::write_save(&dir, &save).unwrap();
        let loaded = load_state(config).unwrap();
        assert!(loaded.nodes.depleted.is_empty());
        assert_eq!(loaded.time_of_day, 7.0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saves_without_a_worldgen_field_are_version_one() {
        let v1 = "(version: 2, world: (seed: 9, size: 2048.0), world_time: 10.0, time_of_day: 12.0, nodes: (damaged: {}, depleted: {}), players: {})";
        let data: persistence::SaveData = ron::from_str(v1).unwrap();
        assert_eq!(data.worldgen, 1);
    }
}
