//! Trading with village traders.

use bevy::prelude::*;
use bevy_renet::RenetServer;
use corrosion_gameplay::ai::Species;
use corrosion_gameplay::trade::{OFFERS, execute};
use corrosion_network::{Channel, ClientMessage, ServerMessage};

use crate::animals::Animal;
use crate::net::send;
use crate::state::*;

/// Players must stand this close to a trader.
pub const TRADE_RANGE: f32 = 5.0;

pub fn handle_trades(
    mut commands: Commands,
    mut incoming: MessageReader<Incoming>,
    mut state: ResMut<ServerState>,
    mut server: ResMut<RenetServer>,
    animals: Query<&Animal>,
    mut players: Query<(&ServerPlayer, &Body, &mut PlayerInv, &mut SyncState), Without<Dead>>,
) {
    for msg in incoming.read() {
        let ClientMessage::Trade { trader, offer } = &msg.msg else { continue };
        let Ok((player, body, mut inv, mut sync)) = players.get_mut(msg.entity) else { continue };
        let near = animals.iter().any(|a| a.net_id == *trader && a.species == Species::Trader && a.position.distance(body.position) <= TRADE_RANGE);
        let result = match OFFERS.get(*offer as usize) {
            _ if !near => Err("Walk up to a trader first".to_string()),
            None => Err("Unknown offer".to_string()),
            Some(o) => execute(o, &mut inv.inv, &state.data.items),
        };
        match result {
            Ok(stack) => {
                let name = state.data.items.get(stack.item).name.clone();
                let pos = body.position;
                crate::players::give(&mut commands, &mut state, &mut inv, &mut sync, pos, stack);
                send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice(format!("Traded for {} {name}", stack.count)));
            }
            Err(e) => send(&mut server, player.client_id, Channel::Reliable, &ServerMessage::Notice(e)),
        }
    }
}
