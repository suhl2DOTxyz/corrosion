//! Player actions: hotbar selection, swinging tools, interacting, dropping,
//! and the "what am I looking at" prompt.

use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy_renet::RenetClient;
use corrosion_gameplay::gathering::{BARE_HANDS, GatherMethod, NodeTable};
use corrosion_items::{ContainerId, SlotRef};
use corrosion_network::{ClientMessage, InventoryAction};
use corrosion_shared::{Vec3 as SVec3, WATER_LEVEL};
use corrosion_world::collision::{Shape, ray_shape};
use corrosion_world::store::HitTarget;

use crate::game_state::LocalState;
use crate::keys::{Action, Keybinds};
use crate::net::{Data, send};
use crate::player::PlayerCamera;
use crate::remote::{DroppedItemView, RemoteEntity};
use crate::world::{GameWorld, RemovedObjects};
use crate::{AppState, InGameMenu};

pub struct InteractionPlugin;

impl Plugin for InteractionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LookTarget>()
            .init_resource::<SwingState>()
            .add_systems(Startup, build_node_table)
            .add_systems(
                Update,
                (hotbar_select, primary_action, interact_and_drop)
                    .run_if(in_state(InGameMenu::None))
                    .run_if(in_state(AppState::InGame)),
            )
            .add_systems(Update, update_look_target.run_if(in_state(AppState::InGame)));
    }
}

#[derive(Resource)]
pub struct Nodes(pub NodeTable);

fn build_node_table(mut commands: Commands, data: Res<Data>) {
    commands.insert_resource(Nodes(NodeTable::builtin(&data.0.items)));
}

/// What the crosshair is on, for the HUD prompt.
#[derive(Resource, Default, Clone, Debug)]
pub struct LookTarget {
    pub prompt: Option<String>,
    /// Name of a resource node the player can hit with tools.
    pub node: Option<String>,
    /// Door or container under the crosshair.
    pub deployable: Option<corrosion_gameplay::deployables::DeployableId>,
    /// Trader under the crosshair.
    pub trader: Option<corrosion_network::NetId>,
}

/// Local swing animation and cooldown.
#[derive(Resource, Default)]
pub struct SwingState {
    pub cooldown: f32,
    /// 0..1 progress of the current swing animation (1 = idle).
    pub anim: f32,
    pub swing_time: f32,
}

fn hotbar_select(
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    mut local: ResMut<LocalState>,
    client: Option<ResMut<RenetClient>>,
) {
    let mut slot = None;
    for (i, k) in [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6]
        .iter()
        .enumerate()
    {
        if keys.just_pressed(*k) {
            slot = Some(i as u8);
        }
    }
    if scroll.delta.y.abs() > 0.0 {
        let dir = if scroll.delta.y > 0.0 { -1 } else { 1 };
        slot = Some(((local.active_slot as i32 + dir).rem_euclid(6)) as u8);
    }
    if let Some(s) = slot
        && s != local.active_slot
    {
        local.active_slot = s;
        if let Some(mut c) = client {
            send(&mut c, &ClientMessage::SelectSlot(s));
        }
    }
}

fn camera_ray(cam: &Query<&GlobalTransform, With<PlayerCamera>>) -> Option<(Vec3, Vec3)> {
    let tf = cam.single().ok()?;
    Some((tf.translation(), tf.forward().as_vec3()))
}

fn primary_action(
    time: Res<Time>,
    mode: Res<crate::building_tool::ToolMode>,
    mouse: Res<ButtonInput<MouseButton>>,
    local: Res<LocalState>,
    data: Res<Data>,
    mut swing: ResMut<SwingState>,
    client: Option<ResMut<RenetClient>>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
) {
    let dt = time.delta_secs();
    swing.cooldown = (swing.cooldown - dt).max(0.0);
    if swing.anim < 1.0 {
        swing.anim = (swing.anim + dt / swing.swing_time.max(0.2)).min(1.0);
    }
    if local.dead.is_some() || !mouse.pressed(MouseButton::Left) || swing.cooldown > 0.0 || !mode.allows_swing() {
        return;
    }
    let def = local.active_item().map(|s| data.0.items.get(s.item));
    let interval = match (def.and_then(|d| d.ranged.as_ref()), def.and_then(|d| d.throwable.as_ref())) {
        (Some(r), _) => r.fire_time,
        (None, Some(_)) => 1.0,
        _ => def.and_then(|d| d.melee.clone()).unwrap_or(BARE_HANDS).swing_time,
    };
    let Some((origin, dir)) = camera_ray(&cam) else { return };
    swing.cooldown = interval;
    swing.swing_time = interval.min(0.9);
    swing.anim = 0.0;
    if let Some(mut c) = client {
        send(&mut c, &ClientMessage::Primary { origin, dir });
    }
}

fn interact_and_drop(
    mut partner: ResMut<crate::trade_ui::TradePartner>,
    mut next_menu: ResMut<NextState<InGameMenu>>,
    keys: Res<ButtonInput<KeyCode>>,
    binds: Res<Keybinds>,
    local: Res<LocalState>,
    target: Res<LookTarget>,
    client: Option<ResMut<RenetClient>>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
) {
    let Some(mut client) = client else { return };
    if local.dead.is_some() {
        return;
    }
    if binds.just_pressed(Action::Interact, &keys)
        && let Some((origin, dir)) = camera_ray(&cam)
    {
        match (target.trader, target.deployable) {
            (Some(trader), _) => {
                partner.0 = Some(trader);
                next_menu.set(InGameMenu::Trade);
            }
            (None, Some(id)) => send(&mut client, &ClientMessage::UseDeployable { id }),
            (None, None) => send(&mut client, &ClientMessage::Interact { origin, dir }),
        }
    }
    if binds.just_pressed(Action::Drop, &keys)
        && let Some(stack) = local.active_item()
    {
        let slot = SlotRef::new(ContainerId::Hotbar, local.active_slot as usize);
        send(&mut client, &ClientMessage::Inventory(InventoryAction::Drop { slot, amount: stack.count }));
    }
}

/// Local ray cast every frame to show what can be done with the target.
fn update_look_target(
    world: Option<Res<GameWorld>>,
    removed: Res<RemovedObjects>,
    nodes: Option<Res<Nodes>>,
    data: Res<Data>,
    local: Res<LocalState>,
    binds: Res<Keybinds>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    items: Query<(&RemoteEntity, &DroppedItemView)>,
    animals: Query<(&RemoteEntity, &crate::remote::AnimalView)>,
    structures: Res<crate::structures::ClientStructures>,
    tool: Res<crate::building_tool::BuildTool>,
    mode: Res<crate::building_tool::ToolMode>,
    mut target: ResMut<LookTarget>,
) {
    target.prompt = None;
    target.node = None;
    target.deployable = None;
    target.trader = None;
    let (Some(world), Some(nodes)) = (world, nodes) else { return };
    let Some((origin, dir)) = camera_ray(&cam) else { return };
    let key = crate::keys::key_name(binds.key(Action::Interact));
    let range = 2.6;

    let mut best_item: Option<(f32, String)> = None;
    for (remote, view) in &items {
        let sphere = Shape::Sphere { center: remote.position + SVec3::Y * 0.1, radius: 0.45 };
        if let Some(h) = ray_shape(origin, dir, range, &sphere)
            && best_item.as_ref().is_none_or(|b| h.distance < b.0)
        {
            let name = &data.0.items.get(view.item).name;
            best_item = Some((h.distance, format!("[{key}] Pick up {name} x{}", view.count)));
        }
    }
    // Building tools show their own status.
    match *mode {
        crate::building_tool::ToolMode::Build => {
            target.prompt = Some(match &tool.message {
                Some(m) => m.clone(),
                None => format!("{}  ·  LMB place  ·  RMB choose piece  ·  R rotate", tool.kind.label()),
            });
            return;
        }
        crate::building_tool::ToolMode::Deploy(k) => {
            target.prompt = Some(tool.message.clone().unwrap_or_else(|| format!("LMB place {}", k.label())));
            return;
        }
        crate::building_tool::ToolMode::Hammer(_) => {
            target.prompt = Some("LMB  ·  upgrade / rotate / demolish".into());
            return;
        }
        crate::building_tool::ToolMode::Swing => {}
    }
    let hit = world.with_collision(&removed, Some(&structures.index), |col| col.raycast(origin, dir, range.max(3.5)));
    let hit_dist = hit.map_or(f32::MAX, |h| h.0.distance);
    // Traders.
    for (remote, view) in &animals {
        if view.species != corrosion_gameplay::ai::Species::Trader {
            continue;
        }
        let body = Shape::Cylinder { base: remote.position, radius: 0.45, height: 1.9 };
        if let Some(h) = ray_shape(origin, dir, 3.5, &body)
            && h.distance <= hit_dist + 0.05
        {
            target.prompt = Some(format!("[{key}] Trade"));
            target.trader = Some(remote.id);
            return;
        }
    }
    // Doors and containers.
    if let Some((h, corrosion_gameplay::structures::StructureHit::Deployable(id))) = structures.index.raycast(origin, dir, 3.0)
        && h.distance <= hit_dist + 0.05
        && let Some(d) = structures.deployables.get(&id)
    {
        let cupboard_of = |d: &corrosion_gameplay::deployables::Deployable| d.attached_to.and_then(|p| structures.buildings.find_piece(p)).map(|(b, _)| b.id);
        let action = if d.kind == corrosion_gameplay::deployables::DeployableKind::PlanterBox {
            match d.crop {
                Some(crop) if crop.ready() => format!("Harvest {}", crop.kind.label()),
                Some(crop) => {
                    let growth = (crop.growth_secs / crop.kind.growth_secs() * 100.0).round();
                    format!("{} crop growing ({growth:.0}%)", crop.kind.label())
                }
                None if local.active_item().and_then(|s| corrosion_gameplay::deployables::CropKind::from_seed_item(&data.0.items.get(s.item).id)).is_some() => {
                    format!("Plant {}", local.active_item().map(|s| data.0.items.get(s.item).name.as_str()).unwrap_or("seeds"))
                }
                None => "Planter box (hold seeds or spores)".to_string(),
            }
        } else if d.kind == corrosion_gameplay::deployables::DeployableKind::ToolCupboard {
            match cupboard_of(d) {
                Some(b) if structures.is_mine(b) => "Deauthorise yourself".to_string(),
                Some(_) => "Authorise (build, upgrade, open doors)".to_string(),
                None => String::new(),
            }
        } else if d.kind == corrosion_gameplay::deployables::DeployableKind::RainBarrel {
            if d.fuel_left >= 1.0 { format!("Drink ({:.0} L)", d.fuel_left) } else { String::new() }
        } else if d.kind.is_door() {
            if d.active { "Close door" } else { "Open door" }.to_string()
        } else if d.container.is_some() || d.kind.container_slots() > 0 {
            format!("Open {}", d.kind.label())
        } else {
            String::new()
        };
        if !action.is_empty() {
            target.prompt = Some(format!("[{key}] {action}"));
            target.deployable = Some(id);
        } else if d.kind == corrosion_gameplay::deployables::DeployableKind::RainBarrel {
            target.prompt = Some("Rain Barrel (empty: leave it out in the rain)".to_string());
        } else {
            target.prompt = Some(d.kind.label().to_string());
        }
        return;
    }
    if let Some((d, prompt)) = best_item
        && d < hit_dist
    {
        target.prompt = Some(prompt);
        return;
    }
    if let Some((h, HitTarget::Object(id))) = hit
        && let Some(o) = world.objects.get(id)
        && let Some(def) = nodes.0.get(o.kind)
    {
        match def.gather {
            GatherMethod::Pickup if h.distance <= range => {
                target.prompt = Some(format!("[{key}] Gather {}", o.kind.display_name()));
            }
            GatherMethod::Hit(_) if h.distance <= 3.0 => target.node = Some(o.kind.display_name().to_string()),
            _ => {}
        }
        return;
    }
    if dir.y < -0.05 && origin.y > WATER_LEVEL {
        let t = (origin.y - WATER_LEVEL) / -dir.y;
        let p = origin + dir * t;
        if t <= range + 0.5 && t < hit_dist + 0.05 && world.generator.ground_height(p.x, p.z) < WATER_LEVEL - 0.15 {
            target.prompt = Some(format!("[{key}] Drink"));
        }
    }
}
