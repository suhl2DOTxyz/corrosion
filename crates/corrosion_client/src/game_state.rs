//! The client's mirror of server-authoritative player state, updated from
//! network messages.

use std::collections::{HashSet, VecDeque};

use bevy::prelude::*;
use corrosion_gameplay::survival::Vitals;
use corrosion_items::{CraftJob, ItemStack, PlayerInventory, RecipeId};
use corrosion_network::ServerMessage;

use crate::environment::TimeOfDay;
use crate::net::{NetMessage, Session};
use crate::player::{LocalPlayer, Motor, PlayerCamera};
use crate::world::{NodeWeakpoints, RemovedObjects};
use crate::{AppState, InGameMenu};

pub struct GameStatePlugin;

impl Plugin for GameStatePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LocalState>()
            .add_systems(OnEnter(AppState::Connecting), reset)
            .add_systems(Update, apply_messages.run_if(resource_exists::<Session>))
            .add_systems(Update, (expire_feed, death_menu).run_if(in_state(AppState::InGame)));
    }
}

/// A short-lived HUD message.
#[derive(Clone, Debug)]
pub struct FeedEntry {
    pub text: String,
    pub age: f32,
    pub good: bool,
}

/// Everything the server told us about our own character.
#[derive(Resource, Default)]
pub struct LocalState {
    pub inventory: PlayerInventory,
    pub active_slot: u8,
    pub vitals: Vitals,
    pub crafting: Vec<CraftJob>,
    /// Seconds into the front crafting job, advanced locally between updates.
    pub craft_progress: f32,
    pub known: HashSet<RecipeId>,
    pub dead: Option<String>,
    /// Pickup notifications ("+50 Wood").
    pub gains: VecDeque<FeedEntry>,
    /// Notices and chat.
    pub feed: VecDeque<FeedEntry>,
    /// Last gathering hit: node health fraction and when it happened.
    pub last_hit: Option<(f32, f64)>,
}

impl LocalState {
    pub fn active_item(&self) -> Option<&ItemStack> {
        self.inventory.hotbar.get(self.active_slot as usize)
    }

    pub fn push_feed(&mut self, text: String, good: bool) {
        self.feed.push_back(FeedEntry { text, age: 0.0, good });
        while self.feed.len() > 6 {
            self.feed.pop_front();
        }
    }
}

fn reset(mut commands: Commands) {
    commands.insert_resource(LocalState::default());
    commands.insert_resource(RemovedObjects::default());
    commands.insert_resource(NodeWeakpoints::default());
}

fn apply_messages(
    mut messages: MessageReader<NetMessage>,
    mut local: ResMut<LocalState>,
    removed: Option<ResMut<RemovedObjects>>,
    weakpoints: Option<ResMut<NodeWeakpoints>>,
    mut tod: ResMut<TimeOfDay>,
    data: Res<crate::net::Data>,
    time: Res<Time>,
    mut player: Query<&mut Motor, With<LocalPlayer>>,
    mut camera: Query<&mut PlayerCamera>,
) {
    let Some(mut removed) = removed else { return };
    let Some(mut weakpoints) = weakpoints else { return };
    for NetMessage(m) in messages.read() {
        match m {
            ServerMessage::Welcome(w) => {
                tod.day_length_secs = w.day_length_secs;
                if !w.motd.is_empty() {
                    local.push_feed(w.motd.clone(), true);
                }
            }
            ServerMessage::WorldState { removed_objects, node_weakpoints, time_of_day, .. } => {
                removed.clear();
                for id in removed_objects {
                    removed.set_removed(*id, true);
                }
                weakpoints.0.clear();
                weakpoints.0.extend(node_weakpoints.iter().copied());
                tod.hours = *time_of_day;
            }
            ServerMessage::ObjectsRemoved(ids) => {
                for id in ids {
                    removed.set_removed(*id, true);
                    weakpoints.0.remove(id);
                }
            }
            ServerMessage::ObjectsRestored(ids) => {
                for id in ids {
                    removed.set_removed(*id, false);
                }
            }
            ServerMessage::Inventory(inv) => local.inventory = inv.clone(),
            ServerMessage::ActiveSlot(s) => local.active_slot = *s,
            ServerMessage::Vitals(v) => local.vitals = v.clone(),
            ServerMessage::Crafting(jobs) => {
                let front_changed = local.crafting.first().map(|j| (j.job, j.remaining)) != jobs.first().map(|j| (j.job, j.remaining));
                if front_changed {
                    local.craft_progress = jobs.first().map_or(0.0, |j| j.progress);
                }
                local.crafting = jobs.clone();
            }
            ServerMessage::KnownRecipes(r) => local.known = r.iter().copied().collect(),
            ServerMessage::ItemsGained(items) => {
                for s in items {
                    let name = &data.0.items.get(s.item).name;
                    local.gains.push_back(FeedEntry { text: format!("+{} {name}", s.count), age: 0.0, good: true });
                }
                while local.gains.len() > 5 {
                    local.gains.pop_front();
                }
            }
            ServerMessage::NodeHit { health_fraction, .. } => {
                local.last_hit = Some((*health_fraction, time.elapsed_secs_f64()));
            }
            ServerMessage::NodeWeakpoint { id, index } => {
                weakpoints.0.insert(*id, *index);
            }
            ServerMessage::Notice(text) => {
                info!("Server notice: {text}");
                local.push_feed(text.clone(), false);
            }
            ServerMessage::Chat { from, text } => {
                let line = if from.is_empty() { text.clone() } else { format!("{from}: {text}") };
                local.push_feed(line, true);
            }
            ServerMessage::Died { cause } => local.dead = Some(cause.clone()),
            ServerMessage::Respawned { .. } => local.dead = None,
            ServerMessage::Teleport { position, velocity } => {
                if let Ok(mut motor) = player.single_mut() {
                    motor.state.position = *position;
                    motor.state.velocity = *velocity;
                    motor.state.fall_speed = 0.0;
                    if let Ok(mut cam) = camera.single_mut() {
                        cam.reset_smoothing();
                    }
                }
            }
            ServerMessage::Snapshot { time_of_day, .. } => {
                // Follow the server clock, avoiding visible jumps for tiny drift.
                let diff = (time_of_day - tod.hours + 12.0).rem_euclid(24.0) - 12.0;
                if diff.abs() > 0.05 {
                    tod.hours = *time_of_day;
                }
            }
            _ => {}
        }
    }
    // Advance local crafting progress for a smooth progress bar.
    if !local.crafting.is_empty() {
        local.craft_progress += time.delta_secs();
    }
}

fn expire_feed(time: Res<Time>, mut local: ResMut<LocalState>) {
    let dt = time.delta_secs();
    let local = &mut *local;
    for e in local.gains.iter_mut().chain(local.feed.iter_mut()) {
        e.age += dt;
    }
    while local.gains.front().is_some_and(|e| e.age > 3.5) {
        local.gains.pop_front();
    }
    while local.feed.front().is_some_and(|e| e.age > 8.0) {
        local.feed.pop_front();
    }
}

/// Opens the death screen when we die and closes it after respawning.
fn death_menu(local: Res<LocalState>, state: Res<State<InGameMenu>>, mut next: ResMut<NextState<InGameMenu>>) {
    match (&local.dead, state.get()) {
        (Some(_), s) if *s != InGameMenu::Dead => next.set(InGameMenu::Dead),
        (None, InGameMenu::Dead) => next.set(InGameMenu::None),
        _ => {}
    }
}
