//! Client mirror of buildings and deployables: state, collision index,
//! rendering, door animation and fire lights.

use std::collections::{HashMap, HashSet};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use corrosion_gameplay::building::{Axis, BuildingId, Buildings, PieceKind, Slot, Tier};
use corrosion_gameplay::deployables::{CropKind, Deployable, DeployableId, DeployableKind};
use corrosion_gameplay::structures::StructureIndex;
use corrosion_items::Inventory;
use corrosion_network::ServerMessage;

use crate::net::{NetMessage, Session};
use crate::objects::{ObjectMaterial, to_mesh};
use crate::structure_models::{crop_mesh, deployable_mesh, piece_mesh};
use crate::{AppState, InGameMenu};

pub struct StructuresPlugin;

impl Plugin for StructuresPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ClientStructures>()
            .add_systems(Startup, build_meshes)
            .add_systems(OnEnter(AppState::Connecting), reset)
            .add_systems(Update, apply_messages.run_if(resource_exists::<Session>))
            .add_systems(Update, (sync_views, animate_doors, container_menu).run_if(in_state(AppState::InGame)));
    }
}

/// Everything the server told us about structures.
#[derive(Resource, Default)]
pub struct ClientStructures {
    pub buildings: Buildings,
    pub deployables: HashMap<DeployableId, Deployable>,
    pub index: StructureIndex,
    pub authorised: HashSet<BuildingId>,
    pub bags: Vec<(DeployableId, Vec3)>,
    pub open_container: Option<(DeployableId, Inventory)>,
    dirty_buildings: HashSet<BuildingId>,
    dirty_deployables: HashSet<DeployableId>,
    building_entities: HashMap<BuildingId, Vec<Entity>>,
    deployable_entities: HashMap<DeployableId, Entity>,
    full_refresh: bool,
}

impl ClientStructures {
    pub fn is_mine(&self, id: BuildingId) -> bool {
        self.authorised.contains(&id)
    }
}

#[derive(Resource)]
pub struct StructureMeshes {
    pub pieces: HashMap<(PieceKind, Tier), Handle<Mesh>>,
    pub deployables: HashMap<DeployableKind, Handle<Mesh>>,
    crops: HashMap<(CropKind, u8), Handle<Mesh>>,
    flame: Handle<Mesh>,
    flame_material: Handle<StandardMaterial>,
}

#[derive(Component)]
struct DoorHinge {
    id: DeployableId,
    angle: f32,
}

#[derive(Component)]
struct FireEffect(DeployableId);

fn build_meshes(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mut pieces = HashMap::new();
    for kind in PieceKind::ALL {
        for tier in Tier::ALL {
            pieces.insert((kind, tier), meshes.add(to_mesh(piece_mesh(kind, tier))));
        }
    }
    let deployables = DeployableKind::ALL.iter().map(|k| (*k, meshes.add(to_mesh(deployable_mesh(*k))))).collect();
    let mut crops = HashMap::new();
    for kind in CropKind::ALL {
        for stage in 0..=3 {
            crops.insert((kind, stage), meshes.add(to_mesh(crop_mesh(kind, stage))));
        }
    }
    commands.insert_resource(StructureMeshes {
        pieces,
        deployables,
        crops,
        flame: meshes.add(Cone { radius: 0.22, height: 0.6 }),
        flame_material: materials.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.55, 0.15),
            emissive: LinearRgba::rgb(14.0, 5.0, 0.8),
            unlit: true,
            ..default()
        }),
    });
}

fn reset(mut commands: Commands) {
    commands.insert_resource(ClientStructures::default());
}

fn apply_messages(mut messages: MessageReader<NetMessage>, mut s: ResMut<ClientStructures>, mut next_menu: Option<ResMut<NextState<InGameMenu>>>) {
    let s = &mut *s;
    for NetMessage(m) in messages.read() {
        match m {
            ServerMessage::Buildings(list) => {
                s.buildings.buildings = list.clone();
                for b in &mut s.buildings.buildings {
                    b.update_stability();
                }
                s.index = StructureIndex::default();
                for b in &s.buildings.buildings {
                    s.index.set_building(b);
                    s.dirty_buildings.insert(b.id);
                }
                for d in s.deployables.values() {
                    s.index.set_deployable(d);
                }
                s.full_refresh = true;
            }
            ServerMessage::BuildingUpdated(b) => {
                let mut b = b.clone();
                b.update_stability();
                s.index.set_building(&b);
                s.dirty_buildings.insert(b.id);
                match s.buildings.buildings.iter_mut().find(|x| x.id == b.id) {
                    Some(existing) => *existing = b,
                    None => s.buildings.buildings.push(b),
                }
            }
            ServerMessage::BuildingRemoved(id) => {
                s.buildings.buildings.retain(|b| b.id != *id);
                s.index.remove_building(*id);
                s.dirty_buildings.insert(*id);
            }
            ServerMessage::Deployables(list) => {
                for id in s.deployables.keys() {
                    s.index.remove_deployable(*id);
                }
                s.deployables = list.iter().map(|d| (d.id, d.clone())).collect();
                for d in list {
                    s.index.set_deployable(d);
                    s.dirty_deployables.insert(d.id);
                }
                s.full_refresh = true;
            }
            ServerMessage::DeployableUpdated(d) => {
                s.index.set_deployable(d);
                s.dirty_deployables.insert(d.id);
                s.deployables.insert(d.id, d.clone());
            }
            ServerMessage::DeployableRemoved(id) => {
                s.deployables.remove(id);
                s.index.remove_deployable(*id);
                s.dirty_deployables.insert(*id);
            }
            ServerMessage::ContainerOpened { id, inventory } => {
                let newly = s.open_container.as_ref().is_none_or(|(o, _)| o != id);
                s.open_container = Some((*id, inventory.clone()));
                if newly && let Some(next) = next_menu.as_mut() {
                    next.set(InGameMenu::Container);
                }
            }
            ServerMessage::ContainerClosed => {
                s.open_container = None;
            }
            ServerMessage::Authorised(ids) => s.authorised = ids.iter().copied().collect(),
            ServerMessage::SleepingBags(bags) => s.bags = bags.clone(),
            _ => {}
        }
    }
}

/// World transform of a piece.
pub fn piece_transform(b: &corrosion_gameplay::building::Building, slot: Slot, rotation: u8, kind: PieceKind) -> Transform {
    let pos = b.to_world(slot.local_base());
    let extra = match (kind, slot) {
        (_, Slot::Edge { axis: Axis::X, .. }) => std::f32::consts::FRAC_PI_2,
        (PieceKind::Stairs, _) => rotation as f32 * std::f32::consts::FRAC_PI_2,
        _ => 0.0,
    };
    Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(b.yaw + extra))
}

fn sync_views(
    mut commands: Commands,
    mut s: ResMut<ClientStructures>,
    meshes: Option<Res<StructureMeshes>>,
    material: Option<Res<ObjectMaterial>>,
    existing: Query<Entity, With<DoorHinge>>,
) {
    let (Some(meshes), Some(material)) = (meshes, material) else { return };
    let _ = existing;
    let s = &mut *s;
    // After a full state message, also drop views of things that no longer exist.
    if std::mem::take(&mut s.full_refresh) {
        let stale_b: Vec<BuildingId> = s.building_entities.keys().copied().filter(|id| s.buildings.get(*id).is_none()).collect();
        s.dirty_buildings.extend(stale_b);
        let stale_d: Vec<DeployableId> = s.deployable_entities.keys().copied().filter(|id| !s.deployables.contains_key(id)).collect();
        s.dirty_deployables.extend(stale_d);
    }
    for id in std::mem::take(&mut s.dirty_buildings) {
        for e in s.building_entities.remove(&id).unwrap_or_default() {
            commands.entity(e).try_despawn();
        }
        let Some(b) = s.buildings.get(id) else { continue };
        let mut ents = Vec::with_capacity(b.pieces.len());
        for p in &b.pieces {
            let Some(mesh) = meshes.pieces.get(&(p.kind, p.tier)) else { continue };
            let e = commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.0.clone()),
                    piece_transform(b, p.slot, p.rotation, p.kind),
                    DespawnOnExit(AppState::InGame),
                ))
                .id();
            ents.push(e);
        }
        s.building_entities.insert(id, ents);
    }
    for id in std::mem::take(&mut s.dirty_deployables) {
        let Some(d) = s.deployables.get(&id) else {
            if let Some(e) = s.deployable_entities.remove(&id) {
                commands.entity(e).try_despawn();
            }
            continue;
        };
        // Doors only change their open state: let the animation handle it.
        if d.kind.is_door() && s.deployable_entities.contains_key(&id) {
            continue;
        }
        if let Some(e) = s.deployable_entities.remove(&id) {
            commands.entity(e).try_despawn();
        }
        let Some(mesh) = meshes.deployables.get(&d.kind) else { continue };
        let e = if d.kind.is_door() {
            // Parent at the hinge; the mesh is offset so it rotates around the hinge.
            let hinge = d.position + Quat::from_rotation_y(d.yaw) * Vec3::new(-0.6, 0.0, 0.0);
            commands
                .spawn((
                    Transform::from_translation(hinge).with_rotation(Quat::from_rotation_y(d.yaw)),
                    Visibility::default(),
                    DoorHinge { id, angle: if d.active { std::f32::consts::FRAC_PI_2 } else { 0.0 } },
                    DespawnOnExit(AppState::InGame),
                ))
                .with_child((Mesh3d(mesh.clone()), MeshMaterial3d(material.0.clone()), Transform::from_xyz(0.6, 0.0, 0.0)))
                .id()
        } else {
            let mut ec = commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.0.clone()),
                Transform::from_translation(d.position).with_rotation(Quat::from_rotation_y(d.yaw)),
                DespawnOnExit(AppState::InGame),
            ));
            if d.active && d.kind.burns() {
                let (flame_y, light_y) = if d.kind == DeployableKind::Campfire { (0.3, 0.8) } else { (0.45, 0.6) };
                let flame_z = if d.kind == DeployableKind::Furnace { -0.5 } else { 0.0 };
                ec.with_children(|p| {
                    p.spawn((
                        Mesh3d(meshes.flame.clone()),
                        MeshMaterial3d(meshes.flame_material.clone()),
                        Transform::from_xyz(0.0, flame_y, flame_z),
                        NotShadowCaster,
                        FireEffect(id),
                    ));
                    p.spawn((
                        PointLight { color: Color::srgb(1.0, 0.62, 0.3), intensity: 60_000.0, range: 14.0, shadow_maps_enabled: false, ..default() },
                        Transform::from_xyz(0.0, light_y, flame_z - 0.3),
                    ));
                });
            }
            if d.kind == DeployableKind::PlanterBox
                && let Some(crop) = d.crop
                && let Some(mesh) = meshes.crops.get(&(crop.kind, crop.stage()))
            {
                ec.with_child((Mesh3d(mesh.clone()), MeshMaterial3d(material.0.clone()), Transform::from_xyz(0.0, 0.36, 0.0)));
            }
            ec.id()
        };
        s.deployable_entities.insert(id, e);
    }
}

fn animate_doors(
    time: Res<Time>,
    s: Res<ClientStructures>,
    mut doors: Query<(&mut DoorHinge, &mut Transform), Without<FireEffect>>,
    mut flames: Query<(&FireEffect, &mut Transform), Without<DoorHinge>>,
) {
    let dt = time.delta_secs();
    for (mut hinge, mut tf) in &mut doors {
        let Some(d) = s.deployables.get(&hinge.id) else { continue };
        let target = if d.active { std::f32::consts::FRAC_PI_2 } else { 0.0 };
        hinge.angle += (target - hinge.angle) * (dt * 8.0).min(1.0);
        tf.rotation = Quat::from_rotation_y(d.yaw + hinge.angle);
    }
    let t = time.elapsed_secs();
    for (f, mut tf) in &mut flames {
        let flicker = 1.0 + (t * 13.0 + f.0.0 as f32).sin() * 0.08 + (t * 7.3).sin() * 0.05;
        tf.scale = Vec3::new(1.0, flicker, 1.0);
    }
}

/// Opens/closes the container menu state together with the server's view.
fn container_menu(s: Res<ClientStructures>, state: Res<State<InGameMenu>>, mut next: ResMut<NextState<InGameMenu>>) {
    if *state.get() == InGameMenu::Container && s.open_container.is_none() {
        next.set(InGameMenu::None);
    }
}
