//! Local-only operator console for a dedicated server.
//!
//! Commands arrive on stdin and are executed by the server's ECS thread. This
//! deliberately avoids trusting client-supplied names or identities for admin
//! privileges while the network transport uses unsecure authentication.

use std::io::{self, BufRead};
use std::sync::{Mutex, mpsc};
use std::thread::JoinHandle;

use bevy::prelude::*;
use bevy_renet::RenetServer;
use bevy_renet::renet::ClientId;
use corrosion_network::{Channel, ServerMessage};

use crate::net::{broadcast, send};
use crate::state::{Body, Dead, PlayerCrafting, PlayerInv, PlayerVitals, ServerPlayer, ServerState, ShutdownSignal};

#[derive(Debug, PartialEq, Eq)]
enum OperatorCommand {
    Help,
    Status,
    Players,
    Save,
    Kick(String),
    Announce(String),
    Shutdown,
}

#[derive(Resource)]
pub struct OperatorConsole(Mutex<mpsc::Receiver<OperatorCommand>>);

pub fn start_console() -> Result<(OperatorConsole, JoinHandle<()>), String> {
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::Builder::new()
        .name("corrosion-operator-console".into())
        .spawn(move || {
            println!("Operator console ready; type 'help' for commands.");
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                match parse_command(&line) {
                    Ok(Some(command)) => {
                        if tx.send(command).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("console: {e}"),
                }
            }
        })
        .map_err(|e| format!("cannot start operator console: {e}"))?;
    Ok((OperatorConsole(Mutex::new(rx)), reader))
}

fn parse_command(line: &str) -> Result<Option<OperatorCommand>, String> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    let mut parts = line.splitn(2, char::is_whitespace);
    let name = parts.next().unwrap_or("").to_ascii_lowercase();
    let args = parts.next().unwrap_or("").trim();
    let command = match name.as_str() {
        "help" | "?" => OperatorCommand::Help,
        "status" => OperatorCommand::Status,
        "players" => OperatorCommand::Players,
        "save" => OperatorCommand::Save,
        "kick" => {
            let id = args.split_whitespace().next().filter(|s| !s.is_empty()).ok_or("usage: kick <client-id>")?;
            OperatorCommand::Kick(id.to_string())
        }
        "announce" | "say" => {
            let text: String = args.chars().filter(|c| !c.is_control()).take(200).collect();
            if text.trim().is_empty() {
                return Err("usage: announce <message>".into());
            }
            OperatorCommand::Announce(text)
        }
        "shutdown" | "quit" => OperatorCommand::Shutdown,
        _ => return Err("commands: help, status, players, save, kick <client-id>, announce <message>, shutdown".into()),
    };
    Ok(Some(command))
}

#[allow(clippy::too_many_arguments)]
pub fn process_console(
    console: Res<OperatorConsole>,
    state: Res<ServerState>,
    mut pending_kicks: Local<Vec<(ClientId, f64)>>,
    players: Query<(&ServerPlayer, &Body, &PlayerVitals, &PlayerInv, &PlayerCrafting, Has<Dead>)>,
    dropped: Query<&crate::state::DroppedItem>,
    mut server: ResMut<RenetServer>,
    signal: Res<ShutdownSignal>,
) {
    let now = state.clock;
    pending_kicks.retain(|(client_id, due)| {
        if *due <= now {
            server.disconnect(*client_id);
            false
        } else {
            true
        }
    });
    let commands = match console.0.lock() {
        Ok(rx) => rx.try_iter().collect::<Vec<_>>(),
        Err(_) => {
            error!("Operator console command queue is unavailable");
            return;
        }
    };
    for command in commands {
        match command {
            OperatorCommand::Help => info!("Operator commands: status, players, save, kick <client-id>, announce <message>, shutdown"),
            OperatorCommand::Status => {
                info!(
                    "Server '{}' | {}/{} players | seed {} | world {:.0} m | day {:.1}/24 | world age {:.0}s",
                    state.config.name,
                    players.iter().count(),
                    state.config.max_players,
                    state.config.world_seed,
                    state.generator.size(),
                    state.time_of_day,
                    state.clock,
                );
            }
            OperatorCommand::Players => {
                let mut online: Vec<String> = players
                    .iter()
                    .map(|(p, body, _, _, _, dead)| {
                        format!("{} (id {}, {:.0},{:.0},{:.0}){}", p.name, p.client_id, body.position.x, body.position.y, body.position.z, if dead { " [dead]" } else { "" })
                    })
                    .collect();
                online.sort();
                if online.is_empty() {
                    info!("No players online");
                } else {
                    info!("Online players: {}", online.join("; "));
                }
            }
            OperatorCommand::Save => crate::world::save_now(&state, &players, &dropped),
            OperatorCommand::Kick(id) => {
                let Some((player, ..)) = players.iter().find(|(p, ..)| p.client_id.to_string() == id) else {
                    info!("No connected client with id {id}");
                    continue;
                };
                let client_id = player.client_id;
                if pending_kicks.iter().any(|(id, _)| *id == client_id) {
                    info!("Client {id} is already queued for disconnection");
                    continue;
                }
                send(&mut server, client_id, Channel::Reliable, &ServerMessage::Notice("Removed by server operator".into()));
                pending_kicks.push((client_id, now + 0.25));
                info!("Queued client {id} ({}) for disconnection", player.name);
            }
            OperatorCommand::Announce(text) => {
                broadcast(&mut server, Channel::Reliable, &ServerMessage::Chat { from: "SERVER".into(), text });
            }
            OperatorCommand::Shutdown => {
                info!("Operator requested graceful shutdown");
                signal.0.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_operator_commands() {
        assert_eq!(parse_command("  \t ").unwrap(), None);
        assert_eq!(parse_command("HELP").unwrap(), Some(OperatorCommand::Help));
        assert_eq!(parse_command("kick 12345").unwrap(), Some(OperatorCommand::Kick("12345".into())));
        assert_eq!(parse_command("announce Server restart in five minutes").unwrap(), Some(OperatorCommand::Announce("Server restart in five minutes".into())));
        assert_eq!(parse_command("quit").unwrap(), Some(OperatorCommand::Shutdown));
        assert!(parse_command("kick").is_err());
        assert!(parse_command("announce \u{1b}").is_err());
        assert!(parse_command("drop-database").is_err());
    }
}