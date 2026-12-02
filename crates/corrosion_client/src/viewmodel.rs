//! First-person held item (rendered by a separate camera layer so it never
//! clips into walls), torch light, projectile visuals, reload input and
//! hit/damage feedback state.

use std::collections::HashMap;

use bevy::camera::visibility::RenderLayers;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy_renet::RenetClient;
use corrosion_items::ItemId;
use corrosion_network::{ClientMessage, ServerMessage};
use corrosion_shared::rng::Pcg32;

use crate::game_state::LocalState;
use crate::interaction::SwingState;
use crate::item_models;
use crate::keys::{Action, Keybinds};
use crate::models::{MeshBuilder, Surface};
use crate::net::{Data, NetMessage, Session, send};
use crate::objects::{ObjectMaterial, to_mesh};
use crate::player::{LocalPlayer, Motor, PlayerCamera};
use crate::remote::{RemoteEntity, RemotePlayerView};
use crate::structure_models::cuboid;
use crate::world::GameWorld;
use crate::{AppState, InGameMenu};

/// Render layer used by the view-model camera.
pub const VIEW_LAYER: usize = 1;

pub struct ViewModelPlugin;

impl Plugin for ViewModelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HeldMeshes>();
        app.init_resource::<Feedback>()
            .add_systems(Update, spawn_view_camera.run_if(in_state(AppState::InGame)))
            .add_systems(
                Update,
                (update_view_model, remote_torches, fly_projectiles, decay_feedback).run_if(in_state(AppState::InGame)),
            )
            .add_systems(Update, (reload_input.run_if(in_state(InGameMenu::None)), feedback_messages).run_if(in_state(AppState::InGame)))
            .add_systems(Update, spawn_projectiles.run_if(resource_exists::<Session>));
    }
}

/// Short-lived combat feedback for the HUD.
#[derive(Resource, Default)]
pub struct Feedback {
    /// Seconds left on the hit marker, and whether it was a kill.
    pub hit: f32,
    pub kill: bool,
    /// Damage flash strength (0..1) and its screen-space direction (x: -1 left .. 1 right).
    pub damage: f32,
    pub damage_dir: f32,
}

#[derive(Component)]
pub struct ViewCamera;

#[derive(Component)]
struct ViewModel {
    item: Option<ItemId>,
}

#[derive(Component)]
struct LocalTorchLight;

#[derive(Component)]
struct RemoteTorch;

#[derive(Component)]
struct Flight {
    velocity: Vec3,
    gravity: f32,
    life: f32,
}

/// Held-item meshes by item (shared by the view model and other players' hands).
#[derive(Resource, Default)]
pub struct HeldMeshes(HashMap<ItemId, Handle<Mesh>>);

impl HeldMeshes {
    pub fn get(&mut self, id: ItemId, data: &Data, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.0
            .entry(id)
            .or_insert_with(|| {
                let def = data.0.items.get(id);
                let (p, s) = (def.icon.primary, def.icon.secondary);
                let model = item_models::get(&def.id)
                    .cloned()
                    .unwrap_or_else(|| held_mesh(&def.icon.shape, [p.0, p.1, p.2], [s.0, s.1, s.2]));
                meshes.add(to_mesh(model))
            })
            .clone()
    }
}

/// Adds the view-model camera once the player camera exists (it is spawned by
/// another `OnEnter` system, so we react to it being added).
fn spawn_view_camera(mut commands: Commands, cam: Query<Entity, Added<PlayerCamera>>) {
    let Ok(cam) = cam.single() else { return };
    if std::env::var_os("CORROSION_PERF_NO_VIEWMODEL").is_some() {
        return;
    }
    commands.entity(cam).with_children(|c| {
        c.spawn((
            Camera3d::default(),
            Camera { order: 1, clear_color: ClearColorConfig::None, ..default() },
            // Must match the main camera (kept in sync by `apply_graphics_settings`).
            bevy::render::view::Msaa::Off,
            Projection::Perspective(PerspectiveProjection { fov: 62.0f32.to_radians(), near: 0.02, far: 10.0, ..default() }),
            RenderLayers::layer(VIEW_LAYER),
            ViewCamera,
        ));
        c.spawn((
            Transform::from_xyz(0.3, -0.3, -0.55),
            Visibility::default(),
            ViewModel { item: None },
            RenderLayers::layer(VIEW_LAYER),
        ));
        c.spawn((
            PointLight { color: Color::srgb(1.0, 0.65, 0.3), intensity: 0.0, range: 16.0, shadow_maps_enabled: false, ..default() },
            Transform::from_xyz(0.3, 0.1, -0.4),
            Visibility::Hidden,
            RenderLayers::from_layers(&[0, VIEW_LAYER]),
            LocalTorchLight,
        ));
    });
}

/// Builds a held-item model from the item's icon shape and colours.
fn held_mesh(shape: &str, p: [f32; 3], s: [f32; 3]) -> MeshBuilder {
    let mut m = MeshBuilder { surface: Surface::Wood, grain: Some(1), ..Default::default() };
    // Heads are stone when grey-ish and dark, metal when light; colour decides.
    let head = if (s[0] - s[2]).abs() < 0.08 && s[0] > 0.5 { Surface::Metal } else { Surface::Stone };
    let mut rng = Pcg32::new(shape.len() as u64);
    let handle = [0.42, 0.3, 0.19];
    match shape {
        "axe" | "pickaxe" | "hammer" => {
            m.cylinder(Vec3::new(0.0, -0.2, 0.0), Vec3::new(0.0, 0.25, -0.05), 0.022, 0.02, 5, p, &mut rng, true);
            m.surface = head;
            m.grain = None;
            match shape {
                "axe" => cuboid(&mut m, Vec3::new(-0.01, 0.15, -0.07), Vec3::new(0.12, 0.27, -0.03), s),
                "pickaxe" => cuboid(&mut m, Vec3::new(-0.16, 0.2, -0.08), Vec3::new(0.16, 0.25, -0.03), s),
                _ => cuboid(&mut m, Vec3::new(-0.06, 0.19, -0.09), Vec3::new(0.06, 0.27, -0.02), s),
            }
        }
        "torch" => {
            m.cylinder(Vec3::new(0.0, -0.2, 0.0), Vec3::new(0.0, 0.2, -0.04), 0.022, 0.025, 5, handle, &mut rng, false);
            m.surface = Surface::Cloth;
            m.blob(Vec3::new(0.0, 0.22, -0.045), Vec3::splat(0.04), false, 0.1, [1.0, 0.7, 0.25], &mut rng, |_, _| None);
        }
        "spear" => {
            m.cylinder(Vec3::new(0.0, -0.3, 0.3), Vec3::new(0.0, 0.25, -0.6), 0.02, 0.018, 5, p, &mut rng, false);
            m.surface = head;
            m.cylinder(Vec3::new(0.0, 0.25, -0.6), Vec3::new(0.0, 0.3, -0.72), 0.03, 0.0, 4, s, &mut rng, false);
        }
        "knife" => {
            cuboid(&mut m, Vec3::new(-0.015, -0.12, -0.015), Vec3::new(0.015, 0.0, 0.015), s);
            m.surface = head;
            cuboid(&mut m, Vec3::new(-0.006, 0.0, -0.03), Vec3::new(0.006, 0.18, 0.02), p);
        }
        "bow" => {
            for k in 0..6 {
                let a0 = -0.9 + k as f32 * 0.3;
                let a1 = a0 + 0.3;
                let pt = |a: f32| Vec3::new(0.0, a.sin() * 0.35, -a.cos() * 0.12);
                m.cylinder(pt(a0), pt(a1), 0.012, 0.012, 4, p, &mut rng, false);
            }
            m.surface = Surface::Plain;
            m.cylinder(Vec3::new(0.0, -0.27, -0.07), Vec3::new(0.0, 0.27, -0.07), 0.003, 0.003, 3, s, &mut rng, false);
        }
        "pistol" => {
            m.surface = Surface::Metal;
            cuboid(&mut m, Vec3::new(-0.025, 0.0, -0.22), Vec3::new(0.025, 0.06, 0.0), p);
            cuboid(&mut m, Vec3::new(-0.022, -0.12, -0.03), Vec3::new(0.022, 0.0, 0.02), s);
        }
        "rock" => m.with_surface(Surface::Stone, |m| m.blob(Vec3::ZERO, Vec3::new(0.06, 0.05, 0.06), false, 0.2, p, &mut rng, |_, _| None)),
        "plan" => m.with_surface(Surface::Plain, |m| cuboid(m, Vec3::new(-0.1, -0.08, -0.002), Vec3::new(0.1, 0.06, 0.002), p)),
        _ => m.with_surface(Surface::Plain, |m| cuboid(m, Vec3::new(-0.05, -0.05, -0.05), Vec3::new(0.05, 0.05, 0.05), p)),
    }
    m
}

fn update_view_model(
    mut commands: Commands,
    time: Res<Time>,
    local: Res<LocalState>,
    data: Res<Data>,
    swing: Res<SwingState>,
    material: Option<Res<ObjectMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut held: ResMut<HeldMeshes>,
    player: Query<&Motor, With<LocalPlayer>>,
    mut vm: Query<(Entity, &mut ViewModel, &mut Transform, Option<&Children>)>,
    mut light: Query<(&mut PointLight, &mut Visibility), With<LocalTorchLight>>,
    menu: Res<State<InGameMenu>>,
) {
    let Some(material) = material else { return };
    let Ok((entity, mut model, mut tf, children)) = vm.single_mut() else { return };
    let item = if local.dead.is_some() { None } else { local.active_item().map(|s| s.item) };
    if model.item != item {
        model.item = item;
        if let Some(ch) = children {
            for &c in ch {
                commands.entity(c).despawn();
            }
        }
        if let Some(id) = item {
            let mesh = held.get(id, &data, &mut meshes);
            commands.entity(entity).with_child((
                Mesh3d(mesh),
                MeshMaterial3d(material.0.clone()),
                RenderLayers::layer(VIEW_LAYER),
                NotShadowCaster,
            ));
        }
    }
    // Swing animation and walk bob.
    let t = time.elapsed_secs();
    let speed = player.single().map_or(0.0, |m| m.state.horizontal_speed());
    let bob = (t * 9.0).sin() * 0.012 * (speed / 6.0).min(1.0);
    let s = if swing.anim < 1.0 { (swing.anim * std::f32::consts::PI).sin() } else { 0.0 };
    let catalog_item = item.is_some_and(|id| item_models::get(&data.0.items.get(id).id).is_some());
    tf.translation = Vec3::new(0.3 + bob * 0.5, -0.18 + bob - s * 0.08, -0.68 - s * 0.12);
    tf.rotation = Quat::from_rotation_x(-s * 1.4) * Quat::from_rotation_z(0.1 + s * 0.3);
    tf.scale = Vec3::splat(if catalog_item { 0.46 } else { 0.7 });
    // Torches light the way.
    let torch = item.is_some_and(|i| data.0.items.get(i).id == "torch") && *menu.get() != InGameMenu::Dead;
    if let Ok((mut l, mut vis)) = light.single_mut() {
        // Hidden lights are skipped by clustering entirely (a zero-intensity light is not).
        let flicker = 1.0 + (t * 17.0).sin() * 0.06 + (t * 7.0).sin() * 0.04;
        l.intensity = 120_000.0 * flicker;
        let want = if torch { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
    }
}

/// Remote players holding torches emit light too.
fn remote_torches(
    mut commands: Commands,
    data: Res<Data>,
    players: Query<(Entity, &RemoteEntity, Option<&Children>), With<RemotePlayerView>>,
    torches: Query<(), With<RemoteTorch>>,
) {
    let torch_id = data.0.items.id("torch");
    for (e, r, children) in &players {
        let holding = r.held.is_some() && r.held == torch_id;
        let existing = children.and_then(|c| c.iter().find(|c| torches.contains(*c)));
        match (holding, existing) {
            (true, None) => {
                commands.entity(e).with_child((
                    PointLight { color: Color::srgb(1.0, 0.65, 0.3), intensity: 100_000.0, range: 14.0, shadow_maps_enabled: false, ..default() },
                    Transform::from_xyz(0.35, 1.5, -0.3),
                    RemoteTorch,
                ));
            }
            (false, Some(c)) => commands.entity(c).despawn(),
            _ => {}
        }
    }
}

fn reload_input(keys: Res<ButtonInput<KeyCode>>, binds: Res<Keybinds>, local: Res<LocalState>, data: Res<Data>, client: Option<ResMut<RenetClient>>) {
    if !binds.just_pressed(Action::Reload, &keys) {
        return;
    }
    let ranged = local.active_item().is_some_and(|s| data.0.items.get(s.item).ranged.is_some());
    if ranged && let Some(mut c) = client {
        send(&mut c, &ClientMessage::Reload);
    }
}

fn spawn_projectiles(
    mut commands: Commands,
    mut messages: MessageReader<NetMessage>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut assets: Local<Option<(Handle<Mesh>, Handle<Mesh>, Handle<StandardMaterial>, Handle<StandardMaterial>)>>,
) {
    let (arrow_mesh, bullet_mesh, arrow_mat, bullet_mat) = assets
        .get_or_insert_with(|| {
            (
                meshes.add(Cuboid::new(0.025, 0.025, 0.7)),
                meshes.add(Cuboid::new(0.02, 0.02, 1.2)),
                materials.add(StandardMaterial { base_color: Color::srgb(0.55, 0.4, 0.25), ..default() }),
                materials.add(StandardMaterial { base_color: Color::srgb(1.0, 0.85, 0.5), emissive: LinearRgba::rgb(8.0, 5.0, 2.0), unlit: true, ..default() }),
            )
        })
        .clone();
    for NetMessage(m) in messages.read() {
        if let ServerMessage::ProjectileFired { origin, velocity, gravity_scale, arrow } = m {
            let (mesh, mat) = if *arrow { (arrow_mesh.clone(), arrow_mat.clone()) } else { (bullet_mesh.clone(), bullet_mat.clone()) };
            commands.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(mat),
                Transform::from_translation(*origin).looking_to(*velocity, Vec3::Y),
                Flight { velocity: *velocity, gravity: *gravity_scale * 9.81, life: 3.0 },
                NotShadowCaster,
                DespawnOnExit(AppState::InGame),
            ));
        }
    }
}

fn fly_projectiles(
    mut commands: Commands,
    time: Res<Time>,
    world: Option<Res<GameWorld>>,
    mut q: Query<(Entity, &mut Flight, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (e, mut f, mut tf) in &mut q {
        f.velocity.y -= f.gravity * dt;
        tf.translation += f.velocity * dt;
        if f.velocity.length_squared() > 1e-3 {
            let v = f.velocity;
            tf.look_to(v, Vec3::Y);
        }
        f.life -= dt;
        let below = world.as_ref().is_some_and(|w| tf.translation.y < w.generator.ground_height(tf.translation.x, tf.translation.z));
        if f.life <= 0.0 || below {
            commands.entity(e).despawn();
        }
    }
}

fn feedback_messages(
    mut messages: MessageReader<NetMessage>,
    mut fb: ResMut<Feedback>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
) {
    for NetMessage(m) in messages.read() {
        match m {
            ServerMessage::HitConfirm { killed } => {
                fb.hit = 0.25;
                fb.kill = *killed;
            }
            ServerMessage::Damaged { amount, from } => {
                fb.damage = (fb.damage + amount / 30.0).min(1.0);
                if let Ok(c) = cam.single() {
                    let to = (*from - c.translation()).normalize_or_zero();
                    fb.damage_dir = to.dot(c.right().as_vec3());
                }
            }
            _ => {}
        }
    }
}

fn decay_feedback(time: Res<Time>, mut fb: ResMut<Feedback>) {
    let dt = time.delta_secs();
    fb.hit = (fb.hit - dt).max(0.0);
    fb.damage = (fb.damage - dt * 0.8).max(0.0);
}
