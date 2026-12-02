//! Entities replicated from the server (other players, dropped items),
//! rendered with snapshot interpolation.

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;
use corrosion_gameplay::ai::Species;
use corrosion_items::ItemId;
use corrosion_network::{EntityKind, EntityState, NetId, ServerMessage, anim};
use corrosion_shared::rng::Pcg32;

use crate::actor_models;
use crate::models::{MeshBuilder, Surface};
use crate::net::{Data, NetMessage, Session};
use crate::objects::{ObjectMaterial, to_mesh};
use crate::AppState;

/// Render remote entities this far behind the newest snapshot.
const INTERPOLATION_DELAY: f64 = 0.1;

pub struct RemotePlugin;

impl Plugin for RemotePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RemoteMap>()
            .init_resource::<ServerTime>()
            .add_systems(Startup, (build_meshes, build_animal_meshes))
            .add_systems(OnEnter(AppState::Connecting), reset)
            .add_systems(Update, (handle_messages, interpolate, animate_players, animate_animals, remote_held_items).chain().run_if(resource_exists::<Session>));
    }
}

#[derive(Resource, Default)]
pub struct RemoteMap(pub HashMap<NetId, Entity>);

/// Offset between local and server clocks.
#[derive(Resource, Default)]
pub struct ServerTime {
    offset: Option<f64>,
}

#[derive(Component)]
pub struct RemoteEntity {
    pub id: NetId,
    pub position: Vec3,
    pub yaw: f32,
    pub flags: u8,
    pub held: Option<ItemId>,
    samples: VecDeque<(f64, EntityState)>,
    pub speed: f32,
}

#[derive(Component)]
pub struct RemotePlayerView {
    pub name: String,
    walk_phase: f32,
    swing: f32,
}

#[derive(Component)]
pub struct DroppedItemView {
    pub item: ItemId,
    pub count: u16,
}

#[derive(Component, Clone, Copy)]
enum Limb {
    LeftLeg,
    RightLeg,
    LeftArm,
    RightArm,
}

/// A replicated animal or corpse.
#[derive(Component)]
pub struct AnimalView {
    pub species: Species,
    pub dead: bool,
    phase: f32,
}

#[derive(Component, Clone, Copy)]
struct AnimalLeg {
    front: bool,
    left: bool,
}

#[derive(Resource)]
struct AnimalMeshes {
    body: HashMap<Species, Handle<Mesh>>,
    leg: HashMap<Species, Handle<Mesh>>,
    hips: HashMap<Species, [Vec3; 4]>,
}

/// Body (without legs) and one leg mesh for a species, plus hip positions.
fn animal_parts(species: Species) -> (MeshBuilder, MeshBuilder, [Vec3; 4]) {
    let mut body = MeshBuilder { surface: Surface::Hide, ..Default::default() };
    let mut leg = MeshBuilder { surface: Surface::Hide, ..Default::default() };
    let mut rng = Pcg32::new(0xA417 ^ species as u64);
    match species {
        Species::Deer => {
            let c = [0.55, 0.4, 0.25];
            body.blob(Vec3::new(0.0, 0.96, 0.12), Vec3::new(0.23, 0.31, 0.53), true, 0.05, c, &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 1.0, -0.27), Vec3::new(0.22, 0.29, 0.3), true, 0.04, shade(c, 0.94), &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 0.78, 0.08), Vec3::new(0.19, 0.12, 0.42), false, 0.04, [0.76, 0.68, 0.56], &mut rng, |_, _| None);
            body.cylinder(Vec3::new(0.0, 1.04, -0.4), Vec3::new(0.0, 1.52, -0.66), 0.15, 0.095, 6, c, &mut rng, false);
            body.blob(Vec3::new(0.0, 1.57, -0.7), Vec3::new(0.14, 0.16, 0.2), true, 0.035, c, &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 1.51, -0.86), Vec3::new(0.095, 0.075, 0.16), false, 0.03, [0.68, 0.52, 0.36], &mut rng, |_, _| None);
            body.surface = Surface::Plain;
            body.blob(Vec3::new(0.0, 1.54, -1.0), Vec3::splat(0.045), false, 0.0, [0.18, 0.13, 0.1], &mut rng, |_, _| None);
            for s in [-1.0f32, 1.0] {
                body.surface = Surface::Plain;
                body.blob(Vec3::new(s * 0.125, 1.61, -0.79), Vec3::new(0.025, 0.03, 0.022), false, 0.0, [0.08, 0.055, 0.035], &mut rng, |_, _| None);
                body.surface = Surface::Hide;
                body.cylinder(Vec3::new(s * 0.09, 1.65, -0.64), Vec3::new(s * 0.3, 1.79, -0.53), 0.055, 0.018, 4, [0.58, 0.4, 0.25], &mut rng, false);
                body.surface = Surface::Plain;
                let antler = [0.72, 0.62, 0.43];
                let base = Vec3::new(s * 0.06, 1.68, -0.65);
                let crown = Vec3::new(s * 0.27, 1.91, -0.63);
                body.cylinder(base, crown, 0.025, 0.012, 4, antler, &mut rng, false);
                body.cylinder(Vec3::new(s * 0.2, 1.82, -0.64), Vec3::new(s * 0.39, 1.99, -0.62), 0.016, 0.008, 4, antler, &mut rng, false);
                body.cylinder(Vec3::new(s * 0.26, 1.9, -0.63), Vec3::new(s * 0.25, 2.08, -0.62), 0.014, 0.006, 4, antler, &mut rng, false);
                body.surface = Surface::Hide;
            }
            leg.cylinder(Vec3::new(0.0, -0.78, 0.0), Vec3::ZERO, 0.027, 0.048, 5, [0.45, 0.32, 0.2], &mut rng, true);
            leg.surface = Surface::Plain;
            leg.cylinder(Vec3::new(0.0, -0.81, 0.0), Vec3::new(0.0, -0.69, 0.0), 0.045, 0.042, 5, [0.16, 0.12, 0.09], &mut rng, true);
            (body, leg, [Vec3::new(-0.12, 0.8, -0.4), Vec3::new(0.12, 0.8, -0.4), Vec3::new(-0.12, 0.8, 0.38), Vec3::new(0.12, 0.8, 0.38)])
        }
        Species::Rabbit => {
            let c = [0.5, 0.45, 0.38];
            body.blob(Vec3::new(0.0, 0.2, 0.05), Vec3::new(0.12, 0.12, 0.18), true, 0.08, c, &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 0.3, -0.15), Vec3::new(0.08, 0.08, 0.09), true, 0.05, c, &mut rng, |_, _| None);
            for s in [-1.0f32, 1.0] {
                cuboid(&mut body, Vec3::new(s * 0.04 - 0.015, 0.36, -0.16), Vec3::new(s * 0.04 + 0.015, 0.52, -0.12), [0.6, 0.52, 0.45]);
            }
            body.blob(Vec3::new(0.0, 0.22, 0.24), Vec3::splat(0.04), false, 0.0, [0.9, 0.9, 0.88], &mut rng, |_, _| None);
            cuboid(&mut leg, Vec3::new(-0.025, -0.12, -0.03), Vec3::new(0.025, 0.0, 0.05), c);
            (body, leg, [Vec3::new(-0.06, 0.12, -0.08), Vec3::new(0.06, 0.12, -0.08), Vec3::new(-0.07, 0.12, 0.14), Vec3::new(0.07, 0.12, 0.14)])
        }
        Species::Wolf => {
            let c = [0.46, 0.45, 0.43];
            body.blob(Vec3::new(0.0, 0.63, 0.02), Vec3::new(0.22, 0.29, 0.57), true, 0.05, c, &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 0.64, -0.34), Vec3::new(0.23, 0.32, 0.31), true, 0.04, shade(c, 0.91), &mut rng, |_, _| None);
            body.cylinder(Vec3::new(0.0, 0.72, -0.45), Vec3::new(0.0, 0.87, -0.75), 0.19, 0.14, 6, c, &mut rng, false);
            body.blob(Vec3::new(0.0, 0.9, -0.78), Vec3::new(0.19, 0.19, 0.23), true, 0.04, c, &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 0.82, -0.98), Vec3::new(0.12, 0.095, 0.2), false, 0.03, [0.38, 0.36, 0.34], &mut rng, |_, _| None);
            body.surface = Surface::Plain;
            body.blob(Vec3::new(0.0, 0.84, -1.14), Vec3::new(0.07, 0.055, 0.06), false, 0.0, [0.11, 0.1, 0.09], &mut rng, |_, _| None);
            for s in [-1.0f32, 1.0] {
                body.surface = Surface::Plain;
                body.blob(Vec3::new(s * 0.17, 0.91, -0.88), Vec3::new(0.028, 0.035, 0.025), false, 0.0, [0.06, 0.055, 0.05], &mut rng, |_, _| None);
                body.surface = Surface::Hide;
                body.cylinder(Vec3::new(s * 0.1, 1.02, -0.69), Vec3::new(s * 0.14, 1.23, -0.74), 0.09, 0.012, 4, shade(c, 0.8), &mut rng, true);
            }
            body.cylinder(Vec3::new(0.0, 0.69, 0.48), Vec3::new(0.0, 0.49, 0.88), 0.075, 0.035, 5, c, &mut rng, true);
            leg.cylinder(Vec3::new(0.0, -0.48, 0.0), Vec3::ZERO, 0.052, 0.082, 5, [0.4, 0.39, 0.37], &mut rng, true);
            leg.blob(Vec3::new(0.0, -0.45, -0.025), Vec3::new(0.085, 0.07, 0.12), false, 0.04, [0.35, 0.34, 0.32], &mut rng, |_, _| None);
            (body, leg, [Vec3::new(-0.1, 0.5, -0.33), Vec3::new(0.1, 0.5, -0.33), Vec3::new(-0.1, 0.5, 0.33), Vec3::new(0.1, 0.5, 0.33)])
        }
        Species::Trader => {
            // A trader in a green coat and wide hat, with an overloaded pack.
            body.surface = Surface::Cloth;
            cuboid(&mut body, Vec3::new(-0.24, 0.88, -0.14), Vec3::new(0.24, 1.52, 0.14), [0.24, 0.32, 0.22]);
            cuboid(&mut body, Vec3::new(-0.26, 0.95, 0.14), Vec3::new(0.26, 1.6, 0.42), [0.42, 0.33, 0.22]);
            body.surface = Surface::Plain;
            body.blob(Vec3::new(0.0, 1.68, 0.0), Vec3::new(0.14, 0.16, 0.15), true, 0.05, [0.55, 0.42, 0.33], &mut rng, |_, _| None);
            body.surface = Surface::Hide;
            body.cylinder(Vec3::new(0.0, 1.78, 0.0), Vec3::new(0.0, 1.8, 0.0), 0.3, 0.3, 10, [0.3, 0.22, 0.15], &mut rng, true);
            body.cylinder(Vec3::new(0.0, 1.8, 0.0), Vec3::new(0.0, 1.95, 0.0), 0.16, 0.14, 8, [0.3, 0.22, 0.15], &mut rng, true);
            leg.surface = Surface::Cloth;
            cuboid(&mut leg, Vec3::new(-0.08, -0.82, -0.08), Vec3::new(0.08, 0.0, 0.08), [0.26, 0.24, 0.2]);
            (body, leg, [Vec3::new(-0.31, 1.45, 0.0), Vec3::new(0.31, 1.45, 0.0), Vec3::new(-0.11, 0.88, 0.0), Vec3::new(0.11, 0.88, 0.0)])
        }
        Species::Scavenger => {
            // Hooded scavenger in patched burlap with a backpack; limbs are the "legs".
            let coat = [0.25, 0.25, 0.21];
            let skin = [0.5, 0.39, 0.32];
            body.surface = Surface::Cloth;
            cuboid(&mut body, Vec3::new(-0.23, 0.88, -0.13), Vec3::new(0.23, 1.5, 0.13), coat);
            cuboid(&mut body, Vec3::new(-0.2, 1.0, 0.13), Vec3::new(0.2, 1.42, 0.3), [0.21, 0.19, 0.15]);
            body.surface = Surface::Plain;
            body.blob(Vec3::new(0.0, 1.68, 0.0), Vec3::new(0.14, 0.16, 0.15), true, 0.05, skin, &mut rng, |_, _| None);
            body.surface = Surface::Cloth;
            body.blob(Vec3::new(0.0, 1.74, 0.03), Vec3::new(0.17, 0.15, 0.17), false, 0.05, [0.19, 0.18, 0.16], &mut rng, |_, _| None);
            // A rusty pipe in hand.
            body.surface = Surface::Metal;
            body.cylinder(Vec3::new(0.3, 0.75, -0.15), Vec3::new(0.32, 1.25, -0.45), 0.03, 0.03, 5, [0.45, 0.3, 0.2], &mut rng, true);
            leg.surface = Surface::Cloth;
            cuboid(&mut leg, Vec3::new(-0.08, -0.82, -0.08), Vec3::new(0.08, 0.0, 0.08), [0.17, 0.17, 0.18]);
            // "Front legs" are the arms at the shoulders, "back legs" the legs at the hips.
            (body, leg, [Vec3::new(-0.3, 1.45, 0.0), Vec3::new(0.3, 1.45, 0.0), Vec3::new(-0.11, 0.88, 0.0), Vec3::new(0.11, 0.88, 0.0)])
        }
        Species::Bear => {
            let c = [0.25, 0.19, 0.14];
            body.blob(Vec3::new(0.0, 0.95, 0.05), Vec3::new(0.48, 0.45, 0.85), true, 0.06, c, &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 1.06, -0.42), Vec3::new(0.4, 0.48, 0.43), true, 0.05, shade(c, 0.9), &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 1.15, -0.85), Vec3::new(0.28, 0.26, 0.28), true, 0.05, c, &mut rng, |_, _| None);
            body.blob(Vec3::new(0.0, 1.06, -1.08), Vec3::new(0.16, 0.12, 0.22), false, 0.03, [0.4, 0.32, 0.24], &mut rng, |_, _| None);
            body.surface = Surface::Plain;
            body.blob(Vec3::new(0.0, 1.1, -1.27), Vec3::new(0.075, 0.06, 0.055), false, 0.0, [0.1, 0.075, 0.06], &mut rng, |_, _| None);
            for s in [-1.0f32, 1.0] {
                body.blob(Vec3::new(s * 0.23, 1.37, -0.87), Vec3::splat(0.08), false, 0.0, c, &mut rng, |_, _| None);
                body.blob(Vec3::new(s * 0.22, 1.2, -1.02), Vec3::new(0.025, 0.03, 0.025), false, 0.0, [0.06, 0.045, 0.035], &mut rng, |_, _| None);
            }
            body.surface = Surface::Hide;
            leg.cylinder(Vec3::new(0.0, -0.62, 0.0), Vec3::ZERO, 0.13, 0.17, 6, [0.21, 0.16, 0.12], &mut rng, true);
            leg.blob(Vec3::new(0.0, -0.57, -0.035), Vec3::new(0.16, 0.1, 0.19), false, 0.04, [0.19, 0.14, 0.1], &mut rng, |_, _| None);
            (body, leg, [Vec3::new(-0.28, 0.62, -0.5), Vec3::new(0.28, 0.62, -0.5), Vec3::new(-0.28, 0.62, 0.55), Vec3::new(0.28, 0.62, 0.55)])
        }
    }
}

fn build_animal_meshes(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let mut body = HashMap::new();
    let mut leg = HashMap::new();
    let mut hips = HashMap::new();
    for s in Species::ALL {
        let (fallback_body, fallback_limb, anchors) = animal_parts(s);
        let key = match s {
            Species::Deer => "deer",
            Species::Rabbit => "rabbit",
            Species::Wolf => "wolf",
            Species::Bear => "bear",
            Species::Trader => "trader",
            Species::Scavenger => "scavenger",
        };
        let body_model = actor_models::get(&format!("animal_{key}_body")).cloned().unwrap_or(fallback_body);
        let limb_model = actor_models::get(&format!("animal_{key}_limb")).cloned().unwrap_or(fallback_limb);
        body.insert(s, meshes.add(to_mesh(body_model)));
        leg.insert(s, meshes.add(to_mesh(limb_model)));
        hips.insert(s, anchors);
    }
    commands.insert_resource(AnimalMeshes { body, leg, hips });
}

#[derive(Resource)]
struct HumanMeshes {
    torso: Handle<Mesh>,
    head: Handle<Mesh>,
    leg: Handle<Mesh>,
    arm: Handle<Mesh>,
    bag: Handle<Mesh>,
}

fn cuboid(m: &mut MeshBuilder, min: Vec3, max: Vec3, color: [f32; 3]) {
    let (a, b) = (min, max);
    let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    // +Y, -Y, +X, -X, +Z, -Z faces (counter-clockwise from outside).
    m.quad(p(a.x, b.y, a.z), p(a.x, b.y, b.z), p(b.x, b.y, b.z), p(b.x, b.y, a.z), color);
    m.quad(p(a.x, a.y, a.z), p(b.x, a.y, a.z), p(b.x, a.y, b.z), p(a.x, a.y, b.z), color);
    m.quad(p(b.x, a.y, a.z), p(b.x, b.y, a.z), p(b.x, b.y, b.z), p(b.x, a.y, b.z), color);
    m.quad(p(a.x, a.y, a.z), p(a.x, a.y, b.z), p(a.x, b.y, b.z), p(a.x, b.y, a.z), color);
    m.quad(p(a.x, a.y, b.z), p(b.x, a.y, b.z), p(b.x, b.y, b.z), p(a.x, b.y, b.z), color);
    m.quad(p(a.x, a.y, a.z), p(a.x, b.y, a.z), p(b.x, b.y, a.z), p(b.x, a.y, a.z), color);
}

fn shade(color: [f32; 3], factor: f32) -> [f32; 3] {
    color.map(|channel| channel * factor)
}

#[cfg(test)]
mod procedural_model_tests {
    use super::*;

    #[test]
    fn quadruped_meshes_have_finite_textured_geometry() {
        for species in [Species::Deer, Species::Wolf, Species::Bear] {
            let (body, legs, hips) = animal_parts(species);
            for mesh in [&body, &legs] {
                assert!(mesh.vertex_count() > 0, "{species:?} has an empty mesh");
                assert_eq!(mesh.positions.len(), mesh.normals.len());
                assert_eq!(mesh.positions.len(), mesh.uvs.len());
                assert_eq!(mesh.positions.len(), mesh.surfaces.len());
                assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()), "{species:?} has a non-finite vertex");
                assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertex_count()), "{species:?} has an invalid index");
            }
            assert!(body.surfaces.iter().any(|s| s[0] == Surface::Hide as u8 as f32), "{species:?} body lost its fur texture");
            assert!(hips.iter().all(|p| p.is_finite()), "{species:?} has a non-finite leg anchor");
        }
    }

    #[test]
    fn remote_human_meshes_have_valid_geometry_and_clothing_surfaces() {
        let (torso, head, legs, arms, bag) = human_parts();
        for mesh in [&torso, &head, &legs, &arms, &bag] {
            assert!(mesh.vertex_count() > 0);
            assert_eq!(mesh.positions.len(), mesh.normals.len());
            assert_eq!(mesh.positions.len(), mesh.uvs.len());
            assert_eq!(mesh.positions.len(), mesh.surfaces.len());
            assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
            assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertex_count()));
        }
        assert!(torso.surfaces.iter().any(|s| s[0] == Surface::Cloth as u8 as f32));
        assert!(legs.surfaces.iter().any(|s| s[0] == Surface::Cloth as u8 as f32));
        assert!(arms.surfaces.iter().any(|s| s[0] == Surface::Cloth as u8 as f32));
        assert!(bag.surfaces.iter().any(|s| s[0] == Surface::Hide as u8 as f32));
    }
}

fn build_meshes(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let (torso, head, leg, arm, bag) = human_parts();
    let torso = actor_models::get("human_torso").cloned().unwrap_or(torso);
    let head = actor_models::get("human_head").cloned().unwrap_or(head);
    let leg = actor_models::get("human_leg").cloned().unwrap_or(leg);
    let arm = actor_models::get("human_arm").cloned().unwrap_or(arm);
    let bag = actor_models::get("human_bag").cloned().unwrap_or(bag);
    commands.insert_resource(HumanMeshes {
        torso: meshes.add(to_mesh(torso)),
        head: meshes.add(to_mesh(head)),
        leg: meshes.add(to_mesh(leg)),
        arm: meshes.add(to_mesh(arm)),
        bag: meshes.add(to_mesh(bag)),
    });
}

fn human_parts() -> (MeshBuilder, MeshBuilder, MeshBuilder, MeshBuilder, MeshBuilder) {
    let shirt = [0.36, 0.33, 0.27];
    let trousers = [0.2, 0.2, 0.22];
    let skin = [0.72, 0.55, 0.43];
    let mut rng = Pcg32::new(7);

    let mut torso = MeshBuilder { surface: Surface::Cloth, ..Default::default() };
    torso.blob(Vec3::new(0.0, 1.2, 0.0), Vec3::new(0.25, 0.33, 0.17), true, 0.025, shirt, &mut rng, |_, _| None);
    for x in [-0.13, 0.13] {
        torso.blob(Vec3::new(x, 1.16, -0.15), Vec3::new(0.075, 0.075, 0.04), false, 0.015, [0.28, 0.26, 0.22], &mut rng, |_, _| None);
    }

    let mut head = MeshBuilder::default();
    head.blob(Vec3::new(0.0, 1.7, 0.0), Vec3::new(0.15, 0.17, 0.16), true, 0.04, skin, &mut rng, |_, _| None);
    for s in [-1.0f32, 1.0] {
        head.blob(Vec3::new(s * 0.148, 1.69, -0.005), Vec3::new(0.035, 0.055, 0.045), false, 0.0, skin, &mut rng, |_, _| None);
        head.blob(Vec3::new(s * 0.06, 1.73, -0.145), Vec3::new(0.018, 0.024, 0.014), false, 0.0, [0.08, 0.055, 0.04], &mut rng, |_, _| None);
    }
    head.blob(Vec3::new(0.0, 1.67, -0.16), Vec3::new(0.035, 0.04, 0.035), false, 0.0, [0.55, 0.37, 0.29], &mut rng, |_, _| None);

    let mut leg = MeshBuilder { surface: Surface::Cloth, ..Default::default() };
    leg.cylinder(Vec3::new(0.0, -0.86, 0.0), Vec3::ZERO, 0.065, 0.105, 6, trousers, &mut rng, true);
    leg.surface = Surface::Plain;
    leg.blob(Vec3::new(0.0, -0.82, -0.045), Vec3::new(0.085, 0.055, 0.14), false, 0.025, [0.16, 0.14, 0.12], &mut rng, |_, _| None);

    let mut arm = MeshBuilder { surface: Surface::Cloth, ..Default::default() };
    arm.cylinder(Vec3::new(0.0, -0.66, 0.0), Vec3::ZERO, 0.052, 0.08, 6, shirt, &mut rng, true);
    arm.surface = Surface::Plain;
    arm.blob(Vec3::new(0.0, -0.63, -0.02), Vec3::new(0.057, 0.06, 0.06), false, 0.02, skin, &mut rng, |_, _| None);

    let mut bag = MeshBuilder { surface: Surface::Hide, ..Default::default() };
    bag.blob(Vec3::new(0.0, 0.14, 0.02), Vec3::new(0.18, 0.15, 0.14), true, 0.025, [0.5, 0.42, 0.3], &mut rng, |_, _| None);
    bag.surface = Surface::Cloth;
    cuboid(&mut bag, Vec3::new(-0.12, 0.06, -0.125), Vec3::new(0.12, 0.18, -0.08), [0.4, 0.33, 0.24]);
    (torso, head, leg, arm, bag)
}

fn reset(mut map: ResMut<RemoteMap>, mut time: ResMut<ServerTime>) {
    map.0.clear();
    time.offset = None;
}

fn handle_messages(
    mut commands: Commands,
    mut messages: MessageReader<NetMessage>,
    mut map: ResMut<RemoteMap>,
    mut server_time: ResMut<ServerTime>,
    time: Res<Time>,
    meshes: Option<Res<HumanMeshes>>,
    animal_meshes: Option<Res<AnimalMeshes>>,
    material: Option<Res<ObjectMaterial>>,
    data: Res<Data>,
    mut item_meshes: ResMut<Assets<Mesh>>,
    mut held_meshes: ResMut<crate::viewmodel::HeldMeshes>,
    mut remotes: Query<&mut RemoteEntity>,
) {
    let (Some(meshes), Some(material), Some(animal_meshes)) = (meshes, material, animal_meshes) else { return };
    let now = time.elapsed_secs_f64();
    for NetMessage(m) in messages.read() {
        match m {
            ServerMessage::EntitySpawned { id, kind } => {
                if let Some(old) = map.0.remove(id) {
                    commands.entity(old).try_despawn();
                }
                let remote = RemoteEntity { id: *id, position: Vec3::ZERO, yaw: 0.0, flags: 0, held: None, samples: VecDeque::new(), speed: 0.0 };
                let entity = match kind {
                    EntityKind::Player { name } => commands
                        .spawn((
                            remote,
                            RemotePlayerView { name: name.clone(), walk_phase: 0.0, swing: 1.0 },
                            Transform::default(),
                            Visibility::Hidden,
                            DespawnOnExit(AppState::InGame),
                            Name::new(format!("Player {name}")),
                        ))
                        .with_children(|p| {
                            let mat = MeshMaterial3d(material.0.clone());
                            p.spawn((Mesh3d(meshes.torso.clone()), mat.clone()));
                            p.spawn((Mesh3d(meshes.head.clone()), mat.clone()));
                            for (limb, x, y, mesh) in [
                                (Limb::LeftLeg, -0.11, 0.9, &meshes.leg),
                                (Limb::RightLeg, 0.11, 0.9, &meshes.leg),
                                (Limb::LeftArm, -0.32, 1.5, &meshes.arm),
                                (Limb::RightArm, 0.32, 1.5, &meshes.arm),
                            ] {
                                p.spawn((Mesh3d(mesh.clone()), mat.clone(), Transform::from_xyz(x, y, 0.0), limb));
                            }
                        })
                        .id(),
                    EntityKind::Animal { species } | EntityKind::Corpse { species } => {
                        let dead = matches!(kind, EntityKind::Corpse { .. });
                        let mat = MeshMaterial3d(material.0.clone());
                        commands
                            .spawn((
                                remote,
                                AnimalView { species: *species, dead, phase: 0.0 },
                                Transform::default(),
                                Visibility::Hidden,
                                DespawnOnExit(AppState::InGame),
                                Name::new(format!("{species:?}")),
                            ))
                            .with_children(|p| {
                                p.spawn((Mesh3d(animal_meshes.body[species].clone()), mat.clone()));
                                for (i, hip) in animal_meshes.hips[species].iter().enumerate() {
                                    p.spawn((
                                        Mesh3d(animal_meshes.leg[species].clone()),
                                        mat.clone(),
                                        Transform::from_translation(*hip),
                                        AnimalLeg { front: i < 2, left: i % 2 == 0 },
                                    ));
                                }
                            })
                            .id()
                    }
                    EntityKind::DroppedItem { item, count } => {
                        let mesh = if data.0.items.try_get(*item).is_some() {
                            held_meshes.get(*item, &data, &mut item_meshes)
                        } else {
                            meshes.bag.clone()
                        };
                        commands
                            .spawn((
                                remote,
                                DroppedItemView { item: *item, count: *count },
                                Mesh3d(mesh),
                                MeshMaterial3d(material.0.clone()),
                                Transform::default(),
                                Visibility::Hidden,
                                DespawnOnExit(AppState::InGame),
                                Name::new("Dropped item"),
                            ))
                            .id()
                    }
                };
                map.0.insert(*id, entity);
            }
            ServerMessage::EntityDespawned(id) => {
                if let Some(e) = map.0.remove(id) {
                    commands.entity(e).try_despawn();
                }
            }
            ServerMessage::Snapshot { time: t, entities, .. } => {
                // Track the clock offset (smoothed, but snap on large errors).
                let offset = now - t;
                server_time.offset = Some(match server_time.offset {
                    Some(o) if (o - offset).abs() < 0.5 => o + (offset - o) * 0.05,
                    _ => offset,
                });
                for s in entities {
                    if let Some(&e) = map.0.get(&s.id)
                        && let Ok(mut r) = remotes.get_mut(e)
                    {
                        if r.samples.back().is_none_or(|b| b.0 < *t) {
                            r.samples.push_back((*t, *s));
                        }
                        while r.samples.len() > 30 {
                            r.samples.pop_front();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn animate_animals(
    time: Res<Time>,
    mut animals: Query<(&RemoteEntity, &mut AnimalView, &Children, &mut Transform), Without<AnimalLeg>>,
    mut legs: Query<(&AnimalLeg, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (r, mut view, children, mut tf) in &mut animals {
        if view.dead {
            // Lying on its side.
            tf.rotation *= Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
            tf.translation.y += view.species.def().radius * 0.6;
            continue;
        }
        let speed = r.speed;
        view.phase += dt * speed * if view.species == Species::Rabbit { 3.0 } else { 2.4 };
        let stride = (speed / 3.0).min(1.0) * 0.6;
        if view.species == Species::Rabbit && speed > 0.3 {
            tf.translation.y += (view.phase * 1.0).sin().abs() * 0.12;
        }
        for &c in children {
            if let Ok((leg, mut lt)) = legs.get_mut(c) {
                let offset = if leg.front == leg.left { 0.0 } else { std::f32::consts::PI };
                lt.rotation = Quat::from_rotation_x((view.phase + offset).sin() * stride);
            }
        }
    }
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    a + corrosion_shared::math::wrap_angle(b - a) * t
}

fn interpolate(time: Res<Time>, server_time: Res<ServerTime>, mut q: Query<(&mut RemoteEntity, &mut Transform, &mut Visibility)>) {
    let Some(offset) = server_time.offset else { return };
    let render_t = time.elapsed_secs_f64() - offset - INTERPOLATION_DELAY;
    for (mut r, mut tf, mut vis) in &mut q {
        if r.samples.is_empty() {
            continue;
        }
        // Drop samples that are entirely in the past (keep one before render time).
        while r.samples.len() > 2 && r.samples[1].0 <= render_t {
            r.samples.pop_front();
        }
        let (t0, s0) = r.samples[0];
        let (pos, yaw, sample) = if let Some(&(t1, s1)) = r.samples.get(1) {
            let k = (((render_t - t0) / (t1 - t0).max(1e-6)) as f32).clamp(0.0, 1.0);
            (s0.position.lerp(s1.position, k), lerp_angle(s0.yaw, s1.yaw, k), if k < 0.5 { s0 } else { s1 })
        } else {
            (s0.position, s0.yaw, s0)
        };
        let dt = time.delta_secs().max(1e-4);
        let moved = Vec3::new(pos.x - r.position.x, 0.0, pos.z - r.position.z).length();
        r.speed = r.speed + (moved / dt - r.speed) * (dt * 10.0).min(1.0);
        r.position = pos;
        r.yaw = yaw;
        r.flags = sample.flags;
        r.held = sample.held;
        *tf = Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw));
        *vis = Visibility::Inherited;
    }
}

fn animate_players(
    time: Res<Time>,
    mut players: Query<(&RemoteEntity, &mut RemotePlayerView, &Children, &mut Transform), Without<Limb>>,
    mut limbs: Query<(&Limb, &mut Transform)>,
    mut items: Query<(&RemoteEntity, &mut Transform), (With<DroppedItemView>, Without<Limb>, Without<RemotePlayerView>)>,
) {
    let dt = time.delta_secs();
    for (r, mut view, children, mut tf) in &mut players {
        let crouch = r.flags & anim::CROUCH != 0;
        let dead = r.flags & anim::DEAD != 0;
        view.walk_phase += dt * r.speed.min(8.0) * 2.2;
        if r.flags & anim::SWING != 0 && view.swing >= 1.0 {
            view.swing = 0.0;
        }
        view.swing = (view.swing + dt * 3.0).min(1.0);
        let stride = (r.speed / 5.0).min(1.0) * 0.7;
        let leg = view.walk_phase.sin() * stride;
        let swing_arm = if view.swing < 1.0 { -(view.swing * std::f32::consts::PI).sin() * 1.8 } else { 0.0 };
        if crouch {
            tf.translation.y -= 0.35;
        }
        if dead {
            tf.rotation *= Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
            tf.translation.y += 0.2;
        }
        for &child in children {
            if let Ok((limb, mut lt)) = limbs.get_mut(child) {
                let angle = match limb {
                    Limb::LeftLeg => leg,
                    Limb::RightLeg => -leg,
                    Limb::LeftArm => -leg * 0.8,
                    Limb::RightArm => leg * 0.8 + swing_arm,
                };
                lt.rotation = Quat::from_rotation_x(angle);
            }
        }
    }
    let t = time.elapsed_secs();
    for (remote, mut tf) in &mut items {
        *tf = dropped_item_pose(remote.position, remote.id, t);
    }
}

fn dropped_item_pose(position: Vec3, id: NetId, elapsed: f32) -> Transform {
    let phase = (id.0 % 997) as f32 * std::f32::consts::TAU / 997.0;
    Transform::from_translation(position + Vec3::Y * ((elapsed * 2.4 + phase).sin() * 0.04))
        .with_rotation(Quat::from_rotation_y(elapsed * 0.8 + phase))
        .with_scale(Vec3::splat(0.55))
}

/// The item a remote player is holding, attached to their right hand.
#[derive(Component)]
pub struct HeldItemView(pub ItemId);

/// Puts each remote player's held item in their right hand.
fn remote_held_items(
    mut commands: Commands,
    data: Res<crate::net::Data>,
    material: Option<Res<crate::objects::ObjectMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut cache: ResMut<crate::viewmodel::HeldMeshes>,
    players: Query<(&RemoteEntity, &Children), With<RemotePlayerView>>,
    arms: Query<(&Limb, Option<&Children>)>,
    held: Query<&HeldItemView>,
) {
    let Some(material) = material else { return };
    for (r, children) in &players {
        let want = if r.flags & anim::DEAD != 0 { None } else { r.held };
        let Some((arm, arm_children)) = children.iter().find_map(|c| match arms.get(c) {
            Ok((Limb::RightArm, ch)) => Some((c, ch)),
            _ => None,
        }) else {
            continue;
        };
        let current = arm_children.and_then(|ch| ch.iter().find_map(|c| held.get(c).ok().map(|h| (c, h.0))));
        if current.map(|c| c.1) == want {
            continue;
        }
        if let Some((e, _)) = current {
            commands.entity(e).despawn();
        }
        if let Some(id) = want {
            let mesh = cache.get(id, &data, &mut meshes);
            // In the fist at the end of the arm, pointing forward.
            commands.entity(arm).with_child((
                Mesh3d(mesh),
                MeshMaterial3d(material.0.clone()),
                Transform::from_xyz(0.0, -0.6, -0.03).with_rotation(Quat::from_rotation_x(-1.3)).with_scale(Vec3::splat(0.55)),
                HeldItemView(id),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_items_bob_and_spin_without_drifting() {
        let position = Vec3::new(12.0, 3.0, -7.0);
        let first = dropped_item_pose(position, NetId(42), 0.0);
        let later = dropped_item_pose(position, NetId(42), 0.5);
        assert_eq!(first.translation.x, position.x);
        assert_eq!(first.translation.z, position.z);
        assert_eq!(later.translation.x, position.x);
        assert_eq!(later.translation.z, position.z);
        assert!((first.translation.y - later.translation.y).abs() > 0.01, "item did not bob");
        assert!(first.rotation.dot(later.rotation).abs() < 0.999, "item did not spin");
    }
}

