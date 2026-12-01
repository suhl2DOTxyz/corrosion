//! Connections, message intake and send helpers.

use bevy::prelude::*;
use bevy_renet::RenetServer;
use bevy_renet::RenetServerEvent;
use bevy_renet::netcode::NetcodeServerTransport;
use bevy_renet::renet::{ClientId, ServerEvent};
use corrosion_gameplay::survival::Vitals;
use corrosion_items::{ItemStack, PlayerInventory};
use corrosion_network::{Channel, ClientMessage, ConnectRequest, PROTOCOL_VERSION, ServerMessage, Welcome, decode, encode};
use corrosion_shared::Vec3;

use crate::persistence::{PlayerRecord, identity_hex};
use crate::state::*;

/// Maximum messages accepted from one client per tick; the rest are dropped.
const MAX_MESSAGES_PER_TICK: u32 = 96;

pub fn send(server: &mut RenetServer, client: ClientId, channel: Channel, msg: &ServerMessage) {
    server.send_message(client, channel, encode(msg));
}

pub fn broadcast(server: &mut RenetServer, channel: Channel, msg: &ServerMessage) {
    server.broadcast_message(channel, encode(msg));
}

pub fn on_server_event(event: On<RenetServerEvent>, mut pending: ResMut<PendingConnections>) {
    pending.0.push(match &event.0 {
        ServerEvent::ClientConnected { client_id } => ConnectionEvent::Connected(*client_id),
        ServerEvent::ClientDisconnected { client_id, reason } => ConnectionEvent::Disconnected(*client_id, format!("{reason:?}")),
    });
}

/// A fresh character for a new (or respawning) player.
pub fn new_character(state: &ServerState, name: &str, spawn_seed: u64) -> PlayerRecord {
    let data = &state.data;
    let mut inventory = PlayerInventory::default();
    for (item, count) in [("hand_rock", 1u16), ("torch", 1)] {
        if let Some(id) = data.items.id(item) {
            inventory.hotbar.add(&data.items, ItemStack::new(id, count));
        }
    }
    let spawn = state.generator.find_spawn_point(spawn_seed);
    let center = state.generator.size() * 0.5;
    let yaw = (-(center - spawn.x)).atan2(-(center - spawn.z));
    PlayerRecord {
        name: name.to_string(),
        position: spawn + Vec3::Y * 0.2,
        yaw,
        vitals: Vitals::spawn(),
        inventory,
        active_slot: 0,
        known_recipes: data.recipes.default_known().into_iter().collect(),
        crafting: Default::default(),
        dead: false,
        play_time: 0.0,
    }
}

/// Handles queued connect/disconnect events.
pub fn process_connections(
    mut commands: Commands,
    mut pending: ResMut<PendingConnections>,
    mut server: ResMut<RenetServer>,
    transport: Res<NetcodeServerTransport>,
    mut state: ResMut<ServerState>,
    players: Query<(&ServerPlayer, &Body, &PlayerVitals, &PlayerInv, &PlayerCrafting, Has<Dead>)>,
) {
    for event in std::mem::take(&mut pending.0) {
        match event {
            ConnectionEvent::Connected(client_id) => {
                let request = transport.user_data(client_id).and_then(|d| ConnectRequest::from_user_data(&d));
                let Some(req) = request else {
                    warn!("Client {client_id} sent no valid connect request; disconnecting");
                    server.disconnect(client_id);
                    continue;
                };
                if req.protocol_version != PROTOCOL_VERSION {
                    send(
                        &mut server,
                        client_id,
                        Channel::Reliable,
                        &ServerMessage::Notice(format!(
                            "Version mismatch: server protocol {PROTOCOL_VERSION}, client {}",
                            req.protocol_version
                        )),
                    );
                    server.disconnect(client_id);
                    continue;
                }
                let identity = identity_hex(&req.identity);
                if players.iter().any(|p| p.0.identity == identity) {
                    warn!("Identity already online; rejecting duplicate login for '{}'", req.name);
                    server.disconnect(client_id);
                    continue;
                }
                let name = sanitize_name(&req.name);
                let record = match state.offline_players.remove(&identity) {
                    Some(mut r) => {
                        r.name = name.clone();
                        r
                    }
                    None => {
                        let seed = u64::from_le_bytes(req.identity[..8].try_into().unwrap_or([0; 8]));
                        info!("New player '{name}'");
                        new_character(&state, &name, seed)
                    }
                };
                let identity_for_msgs = identity.clone();
                let entity = spawn_player(&mut commands, &mut state, client_id, identity, record.clone());
                state.clients.insert(client_id, entity);
                info!("'{name}' connected as client {client_id} ({} online)", state.clients.len());

                let welcome = ServerMessage::Welcome(Welcome {
                    your_id: corrosion_network::NetId(0),
                    server_name: state.config.name.clone(),
                    motd: state.config.motd.clone(),
                    world: state.world_settings(),
                    tick_rate: state.config.tick_rate,
                    data_checksum: state.data.checksum(),
                    day_length_secs: state.config.day_length_secs,
                });
                send(&mut server, client_id, Channel::Reliable, &welcome);
                let removed = state.nodes.depleted.keys().copied().collect();
                let node_weakpoints = state.nodes.weakpoints.iter().map(|(id, index)| (*id, *index)).collect();
                send(
                    &mut server,
                    client_id,
                    Channel::Bulk,
                    &ServerMessage::WorldState { removed_objects: removed, node_weakpoints, time_of_day: state.time_of_day, weather: state.weather },
                );
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::Teleport { position: record.position, velocity: Vec3::ZERO });
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::Inventory(record.inventory.clone()));
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::ActiveSlot(record.active_slot));
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::Vitals(record.vitals.clone()));
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::KnownRecipes(record.known_recipes.clone()));
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::Crafting(record.crafting.jobs.iter().cloned().collect()));
                send(&mut server, client_id, Channel::Bulk, &ServerMessage::Buildings(state.buildings.buildings.clone()));
                let deployables = state.deployables.values().map(crate::structures::public_view).collect();
                send(&mut server, client_id, Channel::Bulk, &ServerMessage::Deployables(deployables));
                let own: Vec<_> = state.buildings.buildings.iter().filter(|b| b.is_owner(&identity_for_msgs)).map(|b| b.id).collect();
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::Authorised(own));
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::SleepingBags(crate::structures::sleeping_bags(&state, &identity_for_msgs)));
                if record.dead {
                    send(&mut server, client_id, Channel::Reliable, &ServerMessage::Died { cause: "You died while away".into() });
                }
                let joined = ServerMessage::Chat { from: String::new(), text: format!("{name} joined") };
                broadcast(&mut server, Channel::Reliable, &joined);
            }
            ConnectionEvent::Disconnected(client_id, reason) => {
                let Some(entity) = state.clients.remove(&client_id) else { continue };
                if let Ok((p, body, vitals, inv, crafting, dead)) = players.get(entity) {
                    let record = PlayerRecord {
                        name: p.name.clone(),
                        position: body.position,
                        yaw: body.yaw,
                        vitals: vitals.0.clone(),
                        inventory: inv.inv.clone(),
                        active_slot: inv.active,
                        known_recipes: crafting.known.iter().copied().collect(),
                        crafting: crafting.queue.clone(),
                        dead,
                        play_time: p.play_time_before + (state.clock - p.session_start),
                    };
                    info!("'{}' disconnected ({reason})", p.name);
                    let left = ServerMessage::Chat { from: String::new(), text: format!("{} left", p.name) };
                    state.offline_players.insert(p.identity.clone(), record);
                    broadcast(&mut server, Channel::Reliable, &left);
                }
                commands.entity(entity).despawn();
            }
        }
    }
}

fn sanitize_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).take(corrosion_network::MAX_NAME_LEN).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { "Survivor".into() } else { trimmed.to_string() }
}

pub fn spawn_player(commands: &mut Commands, state: &mut ServerState, client_id: ClientId, identity: String, r: PlayerRecord) -> Entity {
    let net_id = state.alloc_net_id();
    let now = state.clock;
    let mut e = commands.spawn((
        ServerPlayer { client_id, net_id, name: r.name.clone(), identity, session_start: now, play_time_before: r.play_time },
        Body::at(r.position, r.yaw, now),
        PlayerVitals(r.vitals, None),
        PlayerInv { inv: r.inventory, active: r.active_slot.min(5) },
        PlayerCrafting { queue: r.crafting, known: r.known_recipes.into_iter().collect() },
        SyncState::default(),
        Cooldowns::default(),
    ));
    if r.dead {
        e.insert(Dead);
    }
    e.id()
}

/// Drains and decodes client messages.
pub fn receive_messages(
    mut server: ResMut<RenetServer>,
    state: Res<ServerState>,
    mut cooldowns: Query<&mut Cooldowns>,
    mut out: MessageWriter<Incoming>,
) {
    for (&client, &entity) in state.clients.iter() {
        let Ok(mut cd) = cooldowns.get_mut(entity) else { continue };
        cd.messages_this_tick = 0;
        for channel in [Channel::Reliable, Channel::Unreliable] {
            while let Some(bytes) = server.receive_message(client, channel) {
                cd.messages_this_tick += 1;
                if cd.messages_this_tick > MAX_MESSAGES_PER_TICK {
                    continue;
                }
                match decode::<ClientMessage>(&bytes) {
                    Ok(msg) => {
                        out.write(Incoming { client, entity, msg });
                    }
                    Err(e) => warn!("Malformed message from client {client}: {e}"),
                }
            }
        }
        if cd.messages_this_tick > MAX_MESSAGES_PER_TICK * 4 {
            warn!("Client {client} is flooding ({} msgs/tick); disconnecting", cd.messages_this_tick);
            server.disconnect(client);
        }
    }
}
