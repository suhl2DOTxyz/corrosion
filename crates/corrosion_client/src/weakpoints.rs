//! Small, server-synchronised X markers on tree trunks and mineable rocks.

use std::collections::HashMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use corrosion_world::objects::{ObjectClass, ObjectId, ObjectWeakpoint, WEAKPOINT_COUNT};

use crate::player::{LocalPlayer, Motor};
use crate::world::{GameWorld, NodeWeakpoints, RemovedObjects};
use crate::AppState;

const WEAKPOINT_RANGE: f32 = 38.0;
const WEAKPOINT_RESCAN_SECS: f32 = 0.12;
const WEAKPOINT_MOVE_DISTANCE: f32 = 4.0;

pub struct WeakpointsPlugin;

impl Plugin for WeakpointsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MarkerEntities>()
            .add_systems(Startup, create_marker_assets)
            .add_systems(OnEnter(AppState::Connecting), clear_markers)
            .add_systems(Update, update_markers.run_if(in_state(AppState::InGame)));
    }
}

#[derive(Resource, Default)]
struct MarkerEntities(HashMap<ObjectId, Entity>);

#[derive(Resource)]
struct MarkerAssets {
    tree_bar: Handle<Mesh>,
    glint_bar: Handle<Mesh>,
    tree_material: Handle<StandardMaterial>,
    glint_material: Handle<StandardMaterial>,
}

#[derive(Component)]
pub struct WeakpointMarker {
    pub id: ObjectId,
    pub index: u8,
    pub class: ObjectClass,
}

fn should_rescan(center: Vec3, last_center: Option<Vec3>, elapsed: f32, forced: bool) -> bool {
    forced
        || last_center.is_none_or(|last| last.distance_squared(center) >= WEAKPOINT_MOVE_DISTANCE * WEAKPOINT_MOVE_DISTANCE)
        || elapsed >= WEAKPOINT_RESCAN_SECS
}

fn create_marker_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(MarkerAssets {
        tree_bar: meshes.add(Cuboid::new(0.26, 0.035, 0.02)),
        glint_bar: meshes.add(Cuboid::new(0.14, 0.022, 0.02)),
        tree_material: materials.add(StandardMaterial {
            base_color: Color::srgb(0.9, 0.025, 0.02),
            emissive: LinearRgba::rgb(2.6, 0.015, 0.008),
            unlit: true,
            cull_mode: None,
            ..default()
        }),
        glint_material: materials.add(StandardMaterial {
            base_color: Color::srgb(0.94, 0.98, 1.0),
            emissive: LinearRgba::rgb(2.2, 2.4, 2.8),
            unlit: true,
            cull_mode: None,
            ..default()
        }),
    });
}

fn clear_markers(mut markers: ResMut<MarkerEntities>) {
    markers.0.clear();
}

fn update_markers(
    mut commands: Commands,
    time: Res<Time>,
    mut scan: Local<(Option<Vec3>, f32)>,
    world: Option<Res<GameWorld>>,
    removed: Res<RemovedObjects>,
    weakpoints: Res<NodeWeakpoints>,
    assets: Res<MarkerAssets>,
    player: Query<&Motor, With<LocalPlayer>>,
    mut markers: Query<(Entity, &mut WeakpointMarker, &mut Transform)>,
    mut entities: ResMut<MarkerEntities>,
) {
    let (Some(world), Ok(player)) = (world, player.single()) else { return };
    let center = player.state.position;
    scan.1 += time.delta_secs();
    let forced = weakpoints.is_changed() || removed.is_changed();
    if weakpoints.0.is_empty() && entities.0.is_empty() && !forced {
        scan.0 = Some(center);
        scan.1 = 0.0;
        return;
    }
    if !should_rescan(center, scan.0, scan.1, forced) {
        return;
    }
    scan.0 = Some(center);
    scan.1 = 0.0;
    let radius = WEAKPOINT_RANGE;
    let mut desired: HashMap<ObjectId, (u8, ObjectClass, ObjectWeakpoint)> = HashMap::new();
    world.objects.for_each_in(center - Vec3::splat(radius), center + Vec3::splat(radius), |object| {
        if removed.contains(object.id) || !matches!(object.kind.class(), ObjectClass::Tree | ObjectClass::Rock) || object.collider().is_none() {
            return;
        }
        // A marker is only public after the server records the node as being worked.
        let Some(index) = weakpoints.0.get(&object.id).copied() else { return };
        let index = index % WEAKPOINT_COUNT;
        if let Some(point) = object.weakpoint(index) {
            desired.insert(object.id, (index, object.kind.class(), point));
        }
    });

    let current: HashMap<ObjectId, Entity> = markers.iter().map(|(entity, marker, _)| (marker.id, entity)).collect();
    for (id, (index, class, point)) in &desired {
        if let Some(entity) = current.get(id) {
            if let Ok((_, mut marker, mut transform)) = markers.get_mut(*entity) {
                marker.index = *index;
                transform.translation = point.visual_position;
                transform.rotation = Quat::from_rotation_arc(Vec3::Z, point.normal);
            }
            entities.0.insert(*id, *entity);
        } else {
            let mut parent = commands.spawn((
                WeakpointMarker { id: *id, index: *index, class: *class },
                Transform::from_translation(point.visual_position)
                    .with_rotation(Quat::from_rotation_arc(Vec3::Z, point.normal)),
                Visibility::Visible,
                DespawnOnExit(AppState::InGame),
            ));
            parent.with_children(|p| {
                let (mesh, material, angles): (&Handle<Mesh>, &Handle<StandardMaterial>, &[f32]) = match class {
                    ObjectClass::Tree => (&assets.tree_bar, &assets.tree_material, &[std::f32::consts::FRAC_PI_4, -std::f32::consts::FRAC_PI_4]),
                    ObjectClass::Rock => (
                        &assets.glint_bar,
                        &assets.glint_material,
                        &[0.0, std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_4, -std::f32::consts::FRAC_PI_4],
                    ),
                    ObjectClass::Plant => unreachable!("plants do not have weakpoint markers"),
                };
                for angle in angles {
                    p.spawn((
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(material.clone()),
                        Transform::from_rotation(Quat::from_rotation_z(*angle)),
                        Visibility::Visible,
                        NotShadowCaster,
                    ));
                }
            });
            entities.0.insert(*id, parent.id());
        }
    }

    let stale: Vec<_> = entities.0.iter().filter(|(id, _)| !desired.contains_key(id)).map(|(id, entity)| (*id, *entity)).collect();
    for (id, entity) in stale {
        commands.entity(entity).despawn();
        entities.0.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_mesh_forms_a_cross() {
        let mesh = Cuboid::new(0.26, 0.035, 0.02);
        assert!(mesh.size().x > mesh.size().y * 5.0);
        let normal = Vec3::new(0.3, 0.2, 0.9).normalize();
        let rotation = Quat::from_rotation_arc(Vec3::Z, normal);
        assert!((rotation * Vec3::Z).dot(normal) > 0.99);
    }

    #[test]
    fn marker_scan_waits_for_changes_movement_or_fallback_interval() {
        let origin = Vec3::ZERO;
        assert!(should_rescan(origin, None, 0.0, false));
        assert!(!should_rescan(Vec3::new(1.0, 0.0, 0.0), Some(origin), 0.1, false));
        assert!(should_rescan(Vec3::new(4.1, 0.0, 0.0), Some(origin), 0.1, false));
        assert!(should_rescan(origin, Some(origin), WEAKPOINT_RESCAN_SECS, false));
        assert!(should_rescan(origin, Some(origin), 0.01, true));
    }
}