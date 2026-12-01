//! Explosive charges as the server reports them: the thrown tin flying and
//! sticking (with a blinking fuse light), then the blast: a flash of light, a
//! fireball, rising smoke, the sound and a camera shake when close.

use std::collections::HashMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use corrosion_network::ServerMessage;

use crate::AppState;
use crate::audio::{PlaySfx, Sfx};
use crate::net::NetMessage;
use crate::player::PlayerCamera;

pub struct ExplosivesPlugin;

impl Plugin for ExplosivesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shake>()
            .add_systems(Update, (charge_messages, fly_charges, animate_blasts).chain().run_if(in_state(AppState::InGame)))
            // After the player controller has set the camera for this frame.
            .add_systems(PostUpdate, shake_camera.before(bevy::transform::TransformSystems::Propagate).run_if(in_state(AppState::InGame)));
    }
}

/// Camera shake strength (decays over time).
#[derive(Resource, Default)]
pub struct Shake(pub f32);

#[derive(Component)]
struct ChargeView {
    id: u32,
    velocity: Vec3,
    stuck: bool,
    age: f32,
}

#[derive(Component)]
struct FuseLight;

/// One part of an explosion that grows and fades over `life` seconds.
#[derive(Component)]
struct BlastPart {
    age: f32,
    life: f32,
    from: f32,
    to: f32,
    rise: f32,
    light: Option<f32>,
}

/// Sideways drift of a smoke puff.
#[derive(Component)]
struct Drift(Vec3);

#[derive(Default)]
struct ChargeAssets {
    tin: Handle<Mesh>,
    tin_mat: Handle<StandardMaterial>,
    fuse: Handle<Mesh>,
    fuse_mat: Handle<StandardMaterial>,
    ball: Handle<Mesh>,
    puff: Handle<Mesh>,
    fire_mat: Handle<StandardMaterial>,
    smoke_mat: Handle<StandardMaterial>,
}

fn charge_messages(
    mut commands: Commands,
    mut messages: MessageReader<NetMessage>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut assets: Local<Option<ChargeAssets>>,
    mut charges: Query<(Entity, &mut ChargeView, &mut Transform)>,
    mut sfx: MessageWriter<PlaySfx>,
    mut shake: ResMut<Shake>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
) {
    let a = assets.get_or_insert_with(|| ChargeAssets {
        tin: meshes.add(Cylinder::new(0.09, 0.16)),
        tin_mat: materials.add(StandardMaterial { base_color: Color::srgb(0.32, 0.31, 0.3), metallic: 0.6, perceptual_roughness: 0.5, ..default() }),
        fuse: meshes.add(Sphere::new(0.025)),
        fuse_mat: materials.add(StandardMaterial { base_color: Color::srgb(1.0, 0.3, 0.1), emissive: LinearRgba::rgb(30.0, 6.0, 1.0), unlit: true, ..default() }),
        ball: meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap()),
        puff: meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap()),
        fire_mat: materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 0.6, 0.2, 0.85),
            emissive: LinearRgba::rgb(40.0, 14.0, 3.0),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            ..default()
        }),
        // Matte, faceted puffs (no glossy highlights) to match the low-poly world.
        smoke_mat: materials.add(StandardMaterial {
            base_color: Color::srgba(0.3, 0.29, 0.28, 0.42),
            perceptual_roughness: 1.0,
            reflectance: 0.0,
            alpha_mode: AlphaMode::Blend,
            ..default()
        }),
    });
    let ids: HashMap<u32, Entity> = charges.iter().map(|(e, c, _)| (c.id, e)).collect();
    for NetMessage(m) in messages.read() {
        match m {
            ServerMessage::ChargeThrown { id, origin, velocity } => {
                commands
                    .spawn((
                        Mesh3d(a.tin.clone()),
                        MeshMaterial3d(a.tin_mat.clone()),
                        Transform::from_translation(*origin),
                        ChargeView { id: *id, velocity: *velocity, stuck: false, age: 0.0 },
                        DespawnOnExit(AppState::InGame),
                    ))
                    .with_children(|c| {
                        c.spawn((Mesh3d(a.fuse.clone()), MeshMaterial3d(a.fuse_mat.clone()), Transform::from_xyz(0.0, 0.1, 0.0), FuseLight, NotShadowCaster));
                    });
            }
            ServerMessage::ChargeStuck { id, position } => {
                if let Some(&e) = ids.get(id)
                    && let Ok((_, mut c, mut tf)) = charges.get_mut(e)
                {
                    c.stuck = true;
                    c.velocity = Vec3::ZERO;
                    tf.translation = *position;
                }
            }
            ServerMessage::Explosion { id, position, radius } => {
                if let Some(&e) = ids.get(id) {
                    commands.entity(e).despawn();
                }
                sfx.write(PlaySfx::at(Sfx::Explosion, *position));
                let p = *position;
                // Flash and fireball.
                commands.spawn((
                    PointLight { color: Color::srgb(1.0, 0.7, 0.4), intensity: 4.0e7, range: radius * 8.0, shadow_maps_enabled: false, ..default() },
                    Transform::from_translation(p + Vec3::Y * 0.5),
                    BlastPart { age: 0.0, life: 0.45, from: 0.0, to: 0.0, rise: 0.0, light: Some(4.0e7) },
                    DespawnOnExit(AppState::InGame),
                ));
                commands.spawn((
                    Mesh3d(a.ball.clone()),
                    MeshMaterial3d(a.fire_mat.clone()),
                    Transform::from_translation(p).with_scale(Vec3::splat(0.3)),
                    BlastPart { age: 0.0, life: 0.5, from: 0.3, to: radius * 0.55, rise: 0.5, light: None },
                    NotShadowCaster,
                    DespawnOnExit(AppState::InGame),
                ));
                // A cloud of smoke puffs billowing up and out.
                let mut rng = corrosion_shared::rng::Pcg32::new(*id as u64 ^ 0xB1A5);
                for k in 0..9 {
                    let off = Vec3::new(rng.range(-0.9, 0.9), rng.range(0.1, 1.4), rng.range(-0.9, 0.9));
                    let size = rng.range(0.18, 0.32) * radius;
                    commands.spawn((
                        Mesh3d(a.puff.clone()),
                        MeshMaterial3d(a.smoke_mat.clone()),
                        Transform::from_translation(p + off * 0.3).with_rotation(Quat::from_rotation_y(rng.range(0.0, std::f32::consts::TAU))).with_scale(Vec3::splat(0.3)),
                        BlastPart { age: -0.04 * k as f32, life: rng.range(2.8, 4.5), from: 0.3, to: size, rise: 0.9 + off.y, light: None },
                        Drift(off),
                        NotShadowCaster,
                        DespawnOnExit(AppState::InGame),
                    ));
                }
                if let Ok(eye) = cam.single() {
                    let d = eye.translation().distance(p);
                    shake.0 = shake.0.max((1.0 - d / (radius * 6.0)).clamp(0.0, 1.0));
                }
            }
            _ => {}
        }
    }
}

fn fly_charges(time: Res<Time>, mut charges: Query<(&mut ChargeView, &mut Transform, &Children)>, mut lights: Query<&mut Visibility, With<FuseLight>>) {
    let dt = time.delta_secs();
    for (mut c, mut tf, children) in &mut charges {
        c.age += dt;
        if !c.stuck {
            c.velocity.y -= corrosion_gameplay::combat::PROJECTILE_GRAVITY * dt;
            tf.translation += c.velocity * dt;
            tf.rotate_local_x(dt * 9.0);
        }
        // The fuse blinks faster as it burns down.
        let rate = 2.0 + c.age * 1.6;
        let on = (c.age * rate).fract() < 0.5;
        for child in children.iter() {
            if let Ok(mut v) = lights.get_mut(child) {
                *v = if on { Visibility::Inherited } else { Visibility::Hidden };
            }
        }
    }
}

fn animate_blasts(
    mut commands: Commands,
    time: Res<Time>,
    mut parts: Query<(Entity, &mut BlastPart, &mut Transform, Option<&mut PointLight>, Option<&Drift>)>,
) {
    let dt = time.delta_secs();
    for (e, mut b, mut tf, light, drift) in &mut parts {
        b.age += dt;
        if b.age < 0.0 {
            continue;
        }
        let t = (b.age / b.life).clamp(0.0, 1.0);
        if t >= 1.0 {
            commands.entity(e).despawn();
            continue;
        }
        if let (Some(mut l), Some(max)) = (light, b.light) {
            l.intensity = max * (1.0 - t).powi(2);
        } else {
            let ease = 1.0 - (1.0 - t).powi(3);
            // Grow, then shrink a little at the very end so the puff thins out.
            let s = b.from + (b.to - b.from) * ease;
            tf.scale = Vec3::splat(s * (1.0 - 0.6 * t.powi(4)));
            tf.translation.y += b.rise * dt * (1.0 - t);
            if let Some(Drift(d)) = drift {
                tf.translation += Vec3::new(d.x, 0.0, d.z) * dt * 0.8 * (1.0 - t);
            }
        }
    }
}

fn shake_camera(time: Res<Time>, mut shake: ResMut<Shake>, mut cam: Query<&mut Transform, With<PlayerCamera>>) {
    if shake.0 <= 0.001 {
        return;
    }
    let t = time.elapsed_secs();
    let s = shake.0 * shake.0 * 0.03;
    if let Ok(mut tf) = cam.single_mut() {
        tf.rotate_local_x((t * 47.0).sin() * s);
        tf.rotate_local_y((t * 61.0).cos() * s);
    }
    shake.0 = (shake.0 - time.delta_secs() * 1.6).max(0.0);
}
