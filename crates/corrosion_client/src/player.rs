//! Local player: input, first-person movement and camera.

use std::f32::consts::FRAC_PI_2;

use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use corrosion_gameplay::movement::{MoveInput, MoveMode, MoveModifiers, MoveParams, MoveState, simulate};
use corrosion_shared::Vec2 as SVec2;
use corrosion_world::collision::Shape;

use crate::AppState;
use crate::InGameMenu;
use crate::settings::ClientSettings;
use crate::world::{GameWorld, RemovedObjects};

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MoveParamsRes>()
            .add_systems(OnEnter(InGameMenu::None), grab_cursor)
            .add_systems(OnExit(InGameMenu::None), release_cursor)
            .add_systems(OnExit(AppState::InGame), release_cursor)
            .add_systems(
                Update,
                (
                    mouse_look.run_if(in_state(InGameMenu::None)),
                    player_movement.run_if(in_state(InGameMenu::None).or_else(in_state(InGameMenu::Inventory))),
                    update_camera,
                )
                    .chain()
                    .run_if(in_state(AppState::InGame)),
            );
    }
}

#[derive(Resource, Default)]
pub struct MoveParamsRes(pub MoveParams);

/// The player controlled by this client.
#[derive(Component)]
pub struct LocalPlayer;

/// Physical movement state of a character.
#[derive(Component, Default)]
pub struct Motor {
    pub state: MoveState,
    pub input: MoveInput,
    pub scratch: Vec<Shape>,
}

/// View angles in radians.
#[derive(Component, Default, Clone, Copy)]
pub struct Look {
    pub yaw: f32,
    pub pitch: f32,
}

/// First-person camera with smoothing state.
#[derive(Component, Default)]
pub struct PlayerCamera {
    smoothed_eye: Option<f32>,
    bob_phase: f32,
    bob_amount: f32,
    land_dip: f32,
    land_velocity: f32,
}

impl PlayerCamera {
    /// Forgets smoothing state (after teleports).
    pub fn reset_smoothing(&mut self) {
        self.smoothed_eye = None;
        self.land_dip = 0.0;
        self.land_velocity = 0.0;
    }
}

/// Spawns the local player at `feet`.
pub fn spawn_local_player(commands: &mut Commands, feet: Vec3, yaw: f32) -> Entity {
    commands
        .spawn((
            LocalPlayer,
            Motor { state: MoveState::at(feet), ..default() },
            Look { yaw, pitch: 0.0 },
            Transform::from_translation(feet),
            DespawnOnExit(AppState::InGame),
            Name::new("Local Player"),
        ))
        .id()
}

fn grab_cursor(mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>) {
    if let Ok(mut c) = cursor.single_mut() {
        c.grab_mode = CursorGrabMode::Locked;
        c.visible = false;
    }
}

fn release_cursor(mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>) {
    if let Ok(mut c) = cursor.single_mut() {
        c.grab_mode = CursorGrabMode::None;
        c.visible = true;
    }
}

fn mouse_look(
    motion: Res<AccumulatedMouseMotion>,
    settings: Res<ClientSettings>,
    mut q: Query<&mut Look, With<LocalPlayer>>,
    window: Query<&Window, With<PrimaryWindow>>,
) {
    // Ignore mouse movement while the window is unfocused.
    if window.single().is_ok_and(|w| !w.focused) {
        return;
    }
    let Ok(mut look) = q.single_mut() else { return };
    let sens = 0.0022 * settings.controls.mouse_sensitivity;
    let invert = if settings.controls.invert_y { -1.0 } else { 1.0 };
    look.yaw -= motion.delta.x * sens;
    look.pitch = (look.pitch - motion.delta.y * sens * invert).clamp(-FRAC_PI_2 + 0.01, FRAC_PI_2 - 0.01);
    look.yaw = corrosion_shared::math::wrap_angle(look.yaw);
}

fn player_movement(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    binds: Res<crate::keys::Keybinds>,
    world: Option<Res<GameWorld>>,
    removed: Res<RemovedObjects>,
    local: Res<crate::game_state::LocalState>,
    structures: Res<crate::structures::ClientStructures>,
    params: Res<MoveParamsRes>,
    mut q: Query<(&mut Motor, &Look, &mut Transform), With<LocalPlayer>>,
) {
    let Some(world) = world else { return };
    let Ok((mut motor, look, mut transform)) = q.single_mut() else { return };
    use crate::keys::Action;
    let mut wish = SVec2::ZERO;
    if binds.pressed(Action::Forward, &keys) {
        wish.y += 1.0;
    }
    if binds.pressed(Action::Back, &keys) {
        wish.y -= 1.0;
    }
    if binds.pressed(Action::Right, &keys) {
        wish.x += 1.0;
    }
    if binds.pressed(Action::Left, &keys) {
        wish.x -= 1.0;
    }
    let dead = local.dead.is_some();
    if dead {
        wish = SVec2::ZERO;
    }
    let input = MoveInput {
        wish,
        yaw: look.yaw,
        jump: !dead && binds.pressed(Action::Jump, &keys),
        sprint: binds.pressed(Action::Sprint, &keys),
        crouch: binds.pressed(Action::Crouch, &keys),
    };
    motor.input = input;
    let v = &local.vitals;
    let mods = MoveModifiers {
        can_sprint: v.can_sprint(),
        can_jump: v.stamina >= 3.5,
        speed_multiplier: v.speed_multiplier(),
    };
    let Motor { state, scratch, .. } = &mut *motor;
    world.with_collision(&removed, Some(&structures.index), |collision| {
        simulate(state, &input, &params.0, &mods, collision, time.delta_secs(), scratch);
    });

    // Keep the player on the map.
    let size = world.generator.size();
    state.position.x = state.position.x.clamp(1.0, size - 1.0);
    state.position.z = state.position.z.clamp(1.0, size - 1.0);
    transform.translation = state.position;
    transform.rotation = Quat::from_rotation_y(look.yaw);
}

fn update_camera(
    time: Res<Time>,
    settings: Res<ClientSettings>,
    params: Res<MoveParamsRes>,
    player: Query<(&Motor, &Look), With<LocalPlayer>>,
    mut cam: Query<(&mut Transform, &mut PlayerCamera, &mut Projection)>,
) {
    let Ok((motor, look)) = player.single() else { return };
    let Ok((mut tf, mut pc, mut projection)) = cam.single_mut() else { return };
    let dt = time.delta_secs();
    let s = &motor.state;
    let target_eye = s.position.y + s.eye_height(&params.0);

    // Smooth small vertical steps (stairs, foundations) but follow large moves instantly.
    let eye = match pc.smoothed_eye {
        Some(prev) if (target_eye - prev).abs() < 0.8 && s.mode == MoveMode::Grounded => {
            prev + (target_eye - prev) * (1.0 - (-dt * 18.0).exp())
        }
        _ => target_eye,
    };
    pc.smoothed_eye = Some(eye);

    // Landing dip: a damped spring kicked by impact speed.
    if s.landed_speed > 3.0 {
        pc.land_velocity -= (s.landed_speed * 0.05).min(0.9);
    }
    let spring = -pc.land_dip * 90.0 - pc.land_velocity * 14.0;
    pc.land_velocity += spring * dt;
    pc.land_dip += pc.land_velocity * dt;

    // Head bob scales with ground speed.
    let speed = s.horizontal_speed();
    let bobbing = settings.graphics.head_bob && s.mode == MoveMode::Grounded && speed > 0.5;
    let target_amount = if bobbing { (speed / 6.8).min(1.0) } else { 0.0 };
    pc.bob_amount += (target_amount - pc.bob_amount) * (1.0 - (-dt * 8.0).exp());
    pc.bob_phase += dt * (5.0 + speed * 1.2);
    let bob_y = (pc.bob_phase * 2.0).sin() * 0.04 * pc.bob_amount;
    let bob_x = pc.bob_phase.sin() * 0.025 * pc.bob_amount;

    let rotation = Quat::from_euler(EulerRot::YXZ, look.yaw, look.pitch, 0.0);
    let right = rotation * Vec3::X;
    tf.translation = Vec3::new(s.position.x, eye + bob_y + pc.land_dip, s.position.z) + right * bob_x;
    tf.rotation = rotation * Quat::from_rotation_z(-bob_x * 0.15);

    if let Projection::Perspective(p) = &mut *projection {
        let sprint_fov = if s.sprinting { 4.0 } else { 0.0 };
        let target = (settings.graphics.fov_degrees + sprint_fov).to_radians();
        p.fov += (target - p.fov) * (1.0 - (-dt * 8.0).exp());
    }
}
