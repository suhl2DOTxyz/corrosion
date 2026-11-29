//! Kinematic first-person character controller.
//!
//! The same code runs on the client (for responsive local movement) and on
//! the server (to validate and simulate movement), so it is pure Rust with no
//! engine dependencies.

use corrosion_shared::math::approach;
use corrosion_shared::{Vec2, Vec3, WATER_LEVEL};
use corrosion_world::collision::{CollisionWorld, Shape, cylinder_vs_shape};
use serde::{Deserialize, Serialize};

/// Tunable movement parameters.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoveParams {
    pub walk_speed: f32,
    pub sprint_speed: f32,
    pub crouch_speed: f32,
    pub swim_speed: f32,
    pub ground_accel: f32,
    pub air_accel: f32,
    pub ground_friction: f32,
    pub gravity: f32,
    pub jump_speed: f32,
    pub max_fall_speed: f32,
    /// Steepest walkable slope (cosine of the angle from vertical).
    pub min_walkable_normal_y: f32,
    pub step_height: f32,
    pub radius: f32,
    pub stand_height: f32,
    pub crouch_height: f32,
    pub stand_eye: f32,
    pub crouch_eye: f32,
}

impl Default for MoveParams {
    fn default() -> Self {
        Self {
            walk_speed: 4.2,
            sprint_speed: 6.8,
            crouch_speed: 2.0,
            swim_speed: 2.8,
            ground_accel: 60.0,
            air_accel: 8.0,
            ground_friction: 10.0,
            gravity: 20.0,
            jump_speed: 6.6,
            max_fall_speed: 50.0,
            min_walkable_normal_y: 0.68, // ~47 degrees
            step_height: 0.45,
            radius: 0.35,
            stand_height: 1.8,
            crouch_height: 1.15,
            stand_eye: 1.65,
            crouch_eye: 1.0,
        }
    }
}

/// Player intent for one simulation step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MoveInput {
    /// Desired movement in local space: x = right, y = forward, each in [-1, 1].
    pub wish: Vec2,
    /// View yaw in radians (0 = facing -Z).
    pub yaw: f32,
    pub jump: bool,
    pub sprint: bool,
    pub crouch: bool,
}

/// What the character is currently doing; drives animation, audio and stamina.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveMode {
    #[default]
    Grounded,
    Airborne,
    Swimming,
}

/// Physical state of a character.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MoveState {
    /// Bottom centre of the character cylinder.
    pub position: Vec3,
    pub velocity: Vec3,
    pub mode: MoveMode,
    /// 0 = standing, 1 = fully crouched.
    pub crouch: f32,
    /// Seconds since last on the ground (for coyote time and fall damage).
    pub air_time: f32,
    /// Fastest downward speed reached during the current fall.
    pub fall_speed: f32,
    /// Set for exactly one step when the character lands; downward speed at impact.
    pub landed_speed: f32,
    /// Seconds before another jump is allowed.
    pub jump_cooldown: f32,
    /// True while the controller applied sprint speed this step.
    pub sprinting: bool,
}

impl MoveState {
    pub fn at(position: Vec3) -> Self {
        Self { position, ..Default::default() }
    }

    pub fn height(&self, p: &MoveParams) -> f32 {
        p.stand_height + (p.crouch_height - p.stand_height) * self.crouch
    }

    pub fn eye_height(&self, p: &MoveParams) -> f32 {
        p.stand_eye + (p.crouch_eye - p.stand_eye) * self.crouch
    }

    pub fn horizontal_speed(&self) -> f32 {
        Vec2::new(self.velocity.x, self.velocity.z).length()
    }
}

/// Extra conditions imposed by gameplay (stamina, encumbrance, injuries).
#[derive(Clone, Copy, Debug)]
pub struct MoveModifiers {
    pub can_sprint: bool,
    pub can_jump: bool,
    pub speed_multiplier: f32,
}

impl Default for MoveModifiers {
    fn default() -> Self {
        Self { can_sprint: true, can_jump: true, speed_multiplier: 1.0 }
    }
}

/// Forward and right unit vectors for a yaw angle (0 = facing -Z).
pub fn yaw_basis(yaw: f32) -> (Vec3, Vec3) {
    let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    (forward, right)
}

/// Maximum sub-step length; keeps collisions stable at high speed and low frame rates.
pub const MAX_SUBSTEP: f32 = 1.0 / 120.0;

/// Advances the character by `dt` seconds, splitting into stable sub-steps.
pub fn simulate(
    state: &mut MoveState,
    input: &MoveInput,
    params: &MoveParams,
    mods: &MoveModifiers,
    world: &impl CollisionWorld,
    dt: f32,
    scratch: &mut Vec<Shape>,
) {
    let dt = dt.clamp(0.0, 0.25);
    let steps = (dt / MAX_SUBSTEP).ceil().max(1.0) as u32;
    let h = dt / steps as f32;
    let mut landed = 0.0f32;
    for _ in 0..steps {
        step(state, input, params, mods, world, h, scratch);
        landed = landed.max(state.landed_speed);
    }
    state.landed_speed = landed;
}

fn step(
    s: &mut MoveState,
    input: &MoveInput,
    p: &MoveParams,
    mods: &MoveModifiers,
    world: &impl CollisionWorld,
    dt: f32,
    scratch: &mut Vec<Shape>,
) {
    s.landed_speed = 0.0;
    s.jump_cooldown = (s.jump_cooldown - dt).max(0.0);

    // Water: swim once roughly chest deep.
    let water_depth = WATER_LEVEL - s.position.y;
    let swimming = water_depth > 1.15;

    // Crouch (cannot stand up under a ceiling).
    let want_crouch = input.crouch && !swimming;
    let target = if want_crouch { 1.0 } else { 0.0 };
    let new_crouch = approach(s.crouch, target, dt * 6.0);
    if new_crouch < s.crouch {
        let probe = MoveState { crouch: new_crouch, ..*s };
        if !blocked_above(&probe, p, world, scratch) {
            s.crouch = new_crouch;
        }
    } else {
        s.crouch = new_crouch;
    }

    let (forward, right) = yaw_basis(input.yaw);
    let wish = input.wish.clamp_length_max(1.0);
    let mut wish_dir = forward * wish.y + right * wish.x;
    let wish_len = wish_dir.length();
    if wish_len > 1e-4 {
        wish_dir /= wish_len;
    }

    let grounded = s.mode == MoveMode::Grounded;
    s.sprinting = false;
    let speed = if swimming {
        p.swim_speed
    } else if s.crouch > 0.5 {
        p.crouch_speed
    } else if input.sprint && mods.can_sprint && wish.y > 0.3 {
        s.sprinting = wish_len > 0.1;
        p.sprint_speed
    } else {
        p.walk_speed
    } * mods.speed_multiplier;
    let target_vel = wish_dir * speed * wish_len.min(1.0);

    if swimming {
        // Water drag, gentle buoyancy towards the surface, vertical control.
        let drag = 3.0;
        let mut v = s.velocity;
        v.x += (target_vel.x - v.x) * (drag * dt).min(1.0);
        v.z += (target_vel.z - v.z) * (drag * dt).min(1.0);
        let mut vertical = 0.0;
        if input.jump {
            vertical += 2.2;
        }
        if input.crouch {
            vertical -= 2.2;
        }
        // Float with the head just above the surface when idle.
        let float_target = WATER_LEVEL - 1.35;
        let buoyancy = ((float_target - s.position.y) * 2.5).clamp(-2.0, 2.0);
        let vy_target = if vertical != 0.0 { vertical } else { buoyancy };
        v.y += (vy_target - v.y) * (2.5 * dt).min(1.0);
        s.velocity = v;
        s.mode = MoveMode::Swimming;
        s.air_time = 0.0;
        s.fall_speed = 0.0;
    } else {
        let mut v = s.velocity;
        if grounded {
            // Friction then acceleration towards the wish velocity.
            let horiz = Vec3::new(v.x, 0.0, v.z);
            let delta = target_vel - horiz;
            let max_change = p.ground_accel * dt;
            let change = delta.clamp_length_max(max_change);
            let friction = if wish_len < 0.05 { p.ground_friction * dt } else { 0.0 };
            let new_h = (horiz + change) * (1.0 - friction).max(0.0);
            v.x = new_h.x;
            v.z = new_h.z;
        } else {
            // Limited air control: can steer but not accelerate beyond the wish speed.
            let horiz = Vec3::new(v.x, 0.0, v.z);
            let delta = target_vel - horiz;
            let change = delta.clamp_length_max(p.air_accel * dt);
            if wish_len > 0.05 {
                v.x += change.x;
                v.z += change.z;
            }
        }
        let coyote = s.air_time < 0.12;
        if input.jump && mods.can_jump && s.jump_cooldown <= 0.0 && (grounded || coyote) && s.crouch < 0.5 {
            v.y = p.jump_speed;
            s.mode = MoveMode::Airborne;
            s.air_time = 1.0; // consume coyote time
            s.jump_cooldown = 0.35;
        }
        v.y = (v.y - p.gravity * dt).max(-p.max_fall_speed);
        s.velocity = v;
    }

    // Integrate and resolve collisions.
    let was_grounded = s.mode == MoveMode::Grounded;
    let mut pos = s.position + s.velocity * dt;
    let height = s.height(p);
    let mut on_ground = false;
    let mut ground_normal = Vec3::Y;

    // Static shapes.
    let falling = s.velocity.y <= 0.0;
    let margin = Vec3::new(p.radius + 0.5, 0.5, p.radius + 0.5);
    scratch.clear();
    world.collect_shapes(pos - margin, pos + Vec3::Y * height + margin, scratch);
    for _ in 0..3 {
        let mut any = false;
        for shape in scratch.iter() {
            if let Some(c) = cylinder_vs_shape(pos, p.radius, height, p.step_height, falling, shape) {
                pos += c.push;
                any = true;
                if c.normal.y > p.min_walkable_normal_y {
                    on_ground = true;
                    ground_normal = c.normal;
                    if s.velocity.y < 0.0 {
                        s.velocity.y = 0.0;
                    }
                } else if c.normal.y < -0.5 {
                    s.velocity.y = s.velocity.y.min(0.0);
                } else {
                    // Remove velocity into the surface.
                    let into = s.velocity.dot(c.normal);
                    if into < 0.0 {
                        s.velocity -= c.normal * into;
                    }
                }
            }
        }
        if !any {
            break;
        }
    }

    // Terrain.
    let ground = world.ground_height(pos.x, pos.z);
    let tnormal = world.ground_normal(pos.x, pos.z);
    let walkable = tnormal.y >= p.min_walkable_normal_y;
    if pos.y <= ground {
        pos.y = ground;
        if walkable {
            on_ground = true;
            ground_normal = tnormal;
            if s.velocity.y < 0.0 {
                s.velocity.y = 0.0;
            }
        } else {
            // Too steep: slide down and lose uphill velocity.
            let downhill = Vec3::new(tnormal.x, 0.0, tnormal.z).normalize_or_zero();
            let into = s.velocity.dot(tnormal);
            if into < 0.0 {
                s.velocity -= tnormal * into;
            }
            s.velocity += downhill * p.gravity * 0.6 * dt;
        }
    } else if !on_ground && was_grounded && s.velocity.y <= 0.0 && walkable && !swimming {
        // Ground snapping keeps us glued to slopes when walking downhill.
        let gap = pos.y - ground;
        if gap < 0.35 {
            pos.y = ground;
            on_ground = true;
            ground_normal = tnormal;
        }
    }
    let _ = ground_normal;

    // Keep the character inside the playable area is handled by the caller (map bounds).
    s.position = pos;
    if swimming {
        s.mode = MoveMode::Swimming;
    } else if on_ground {
        if s.mode != MoveMode::Grounded {
            s.landed_speed = s.fall_speed;
        }
        s.mode = MoveMode::Grounded;
        s.air_time = 0.0;
        s.fall_speed = 0.0;
    } else {
        if s.mode != MoveMode::Airborne {
            s.mode = MoveMode::Airborne;
        }
        s.air_time += dt;
        s.fall_speed = s.fall_speed.max(-s.velocity.y);
    }
}

fn blocked_above(s: &MoveState, p: &MoveParams, world: &impl CollisionWorld, scratch: &mut Vec<Shape>) -> bool {
    let height = s.height(p);
    let margin = Vec3::new(p.radius, 0.1, p.radius);
    let mut shapes = std::mem::take(scratch);
    shapes.clear();
    world.collect_shapes(s.position - margin, s.position + Vec3::Y * height + margin, &mut shapes);
    let blocked = shapes.iter().any(|shape| {
        cylinder_vs_shape(s.position, p.radius * 0.9, height, 0.0, false, shape).is_some_and(|c| c.normal.y < -0.5 || c.push.y < 0.0)
    });
    *scratch = shapes;
    blocked
}

/// Fall damage for a landing at `speed` m/s (0 when harmless).
pub fn fall_damage(speed: f32) -> f32 {
    let safe = 11.0;
    if speed <= safe { 0.0 } else { (speed - safe).powf(1.6) * 2.2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestWorld {
        slope: f32,
        shapes: Vec<Shape>,
        base: f32,
    }
    impl CollisionWorld for TestWorld {
        fn ground_height(&self, x: f32, _z: f32) -> f32 {
            self.base + x * self.slope
        }
        fn collect_shapes(&self, _: Vec3, _: Vec3, out: &mut Vec<Shape>) {
            out.extend_from_slice(&self.shapes);
        }
    }

    fn flat() -> TestWorld {
        TestWorld { slope: 0.0, shapes: vec![], base: 5.0 }
    }

    fn run(world: &TestWorld, state: &mut MoveState, input: MoveInput, seconds: f32) {
        let p = MoveParams::default();
        let mut scratch = Vec::new();
        let frames = (seconds * 60.0) as u32;
        for _ in 0..frames {
            simulate(state, &input, &p, &MoveModifiers::default(), world, 1.0 / 60.0, &mut scratch);
        }
    }

    #[test]
    fn falls_and_lands_on_ground() {
        let w = flat();
        let mut s = MoveState::at(Vec3::new(0.0, 20.0, 0.0));
        run(&w, &mut s, MoveInput::default(), 3.0);
        assert_eq!(s.mode, MoveMode::Grounded);
        assert!((s.position.y - 5.0).abs() < 1e-4);
        assert_eq!(s.velocity.y, 0.0);
    }

    #[test]
    fn walking_reaches_walk_speed_and_sprinting_is_faster() {
        let w = flat();
        let p = MoveParams::default();
        let mut s = MoveState::at(Vec3::new(0.0, 5.0, 0.0));
        let walk = MoveInput { wish: Vec2::new(0.0, 1.0), ..Default::default() };
        run(&w, &mut s, walk, 1.0);
        assert!((s.horizontal_speed() - p.walk_speed).abs() < 0.05);
        // Yaw 0 faces -Z.
        assert!(s.velocity.z < 0.0 && s.velocity.x.abs() < 1e-3);

        let sprint = MoveInput { sprint: true, ..walk };
        run(&w, &mut s, sprint, 1.0);
        assert!((s.horizontal_speed() - p.sprint_speed).abs() < 0.05);
        assert!(s.sprinting);
    }

    #[test]
    fn stops_quickly_without_input() {
        let w = flat();
        let mut s = MoveState::at(Vec3::new(0.0, 5.0, 0.0));
        run(&w, &mut s, MoveInput { wish: Vec2::Y, ..Default::default() }, 1.0);
        run(&w, &mut s, MoveInput::default(), 0.5);
        assert!(s.horizontal_speed() < 0.05);
    }

    #[test]
    fn jump_reaches_expected_height() {
        let w = flat();
        let p = MoveParams::default();
        let mut s = MoveState::at(Vec3::new(0.0, 5.0, 0.0));
        run(&w, &mut s, MoveInput::default(), 0.2);
        let mut scratch = Vec::new();
        let mut peak: f32 = 0.0;
        let jump = MoveInput { jump: true, ..Default::default() };
        simulate(&mut s, &jump, &p, &MoveModifiers::default(), &w, 1.0 / 60.0, &mut scratch);
        for _ in 0..120 {
            simulate(&mut s, &MoveInput::default(), &p, &MoveModifiers::default(), &w, 1.0 / 60.0, &mut scratch);
            peak = peak.max(s.position.y - 5.0);
        }
        let expected = p.jump_speed * p.jump_speed / (2.0 * p.gravity);
        assert!((peak - expected).abs() < 0.08, "peak {peak} expected {expected}");
        assert_eq!(s.mode, MoveMode::Grounded);
    }

    #[test]
    fn cannot_walk_up_cliffs() {
        let w = TestWorld { slope: 2.0, shapes: vec![], base: 0.0 };
        let mut s = MoveState::at(Vec3::new(0.0, 0.0, 0.0));
        // Face +X: yaw of -90 degrees.
        let input = MoveInput { wish: Vec2::Y, yaw: -std::f32::consts::FRAC_PI_2, ..Default::default() };
        run(&w, &mut s, input, 3.0);
        assert!(s.position.x < 1.0, "climbed a 63 degree slope to x={}", s.position.x);
    }

    #[test]
    fn can_walk_up_gentle_slopes() {
        let w = TestWorld { slope: 0.4, shapes: vec![], base: 0.0 };
        let mut s = MoveState::at(Vec3::new(0.0, 0.0, 0.0));
        let input = MoveInput { wish: Vec2::Y, yaw: -std::f32::consts::FRAC_PI_2, ..Default::default() };
        run(&w, &mut s, input, 2.0);
        assert!(s.position.x > 6.0, "only reached x={}", s.position.x);
        assert!((s.position.y - s.position.x * 0.4).abs() < 0.05);
    }

    #[test]
    fn walls_block_movement() {
        let wall = Shape::Box { center: Vec3::new(0.0, 6.5, -3.0), half: Vec3::new(5.0, 1.5, 0.1), yaw: 0.0 };
        let w = TestWorld { slope: 0.0, shapes: vec![wall], base: 5.0 };
        let mut s = MoveState::at(Vec3::new(0.0, 5.0, 0.0));
        run(&w, &mut s, MoveInput { wish: Vec2::Y, sprint: true, ..Default::default() }, 3.0);
        assert!(s.position.z > -3.0 + 0.1 + 0.3, "walked through wall: z={}", s.position.z);
    }

    #[test]
    fn steps_up_onto_foundation() {
        let foundation = Shape::Box { center: Vec3::new(0.0, 5.15, -3.0), half: Vec3::new(1.5, 0.15, 1.5), yaw: 0.0 };
        let w = TestWorld { slope: 0.0, shapes: vec![foundation], base: 5.0 };
        let mut s = MoveState::at(Vec3::new(0.0, 5.0, 0.0));
        run(&w, &mut s, MoveInput { wish: Vec2::Y, ..Default::default() }, 0.8);
        assert!((s.position.y - 5.3).abs() < 0.01, "y={}", s.position.y);
        assert_eq!(s.mode, MoveMode::Grounded);
    }

    #[test]
    fn walks_up_ramp() {
        // Ramp rising towards -Z (yaw PI flips local +Z to world -Z), 1.5 m high over 4 m.
        let ramp = Shape::Ramp {
            center: Vec3::new(0.0, 5.75, -3.0),
            half: Vec3::new(1.0, 0.75, 2.0),
            yaw: std::f32::consts::PI,
        };
        let w = TestWorld { slope: 0.0, shapes: vec![ramp], base: 5.0 };
        let mut s = MoveState::at(Vec3::new(0.0, 5.0, 0.5));
        run(&w, &mut s, MoveInput { wish: Vec2::Y, ..Default::default() }, 1.0);
        assert!(s.position.y > 5.9, "only climbed to y={} at z={}", s.position.y, s.position.z);
    }

    #[test]
    fn swims_in_deep_water() {
        let w = TestWorld { slope: 0.0, shapes: vec![], base: -10.0 };
        let mut s = MoveState::at(Vec3::new(0.0, -5.0, 0.0));
        run(&w, &mut s, MoveInput::default(), 5.0);
        assert_eq!(s.mode, MoveMode::Swimming);
        // Floats with head near the surface.
        let eye = s.position.y + MoveParams::default().stand_eye;
        assert!(eye > WATER_LEVEL - 0.1 && eye < WATER_LEVEL + 0.6, "eye at {eye}");
    }

    #[test]
    fn landing_reports_fall_speed() {
        let w = flat();
        let mut s = MoveState::at(Vec3::new(0.0, 30.0, 0.0));
        let p = MoveParams::default();
        let mut scratch = Vec::new();
        let mut landed = 0.0;
        for _ in 0..300 {
            simulate(&mut s, &MoveInput::default(), &p, &MoveModifiers::default(), &w, 1.0 / 60.0, &mut scratch);
            if s.landed_speed > 0.0 {
                landed = s.landed_speed;
                break;
            }
        }
        // v = sqrt(2 g h) = sqrt(2 * 20 * 25) ~ 31.6
        assert!((landed - 31.6).abs() < 1.0, "landed at {landed}");
        assert!(fall_damage(landed) > 50.0);
        assert_eq!(fall_damage(5.0), 0.0);
    }

    #[test]
    fn simulation_is_frame_rate_independent() {
        let w = flat();
        let p = MoveParams::default();
        let input = MoveInput { wish: Vec2::new(0.3, 1.0), yaw: 0.7, ..Default::default() };
        let mut a = MoveState::at(Vec3::new(0.0, 5.0, 0.0));
        let mut b = a;
        let mut scratch = Vec::new();
        for _ in 0..60 {
            simulate(&mut a, &input, &p, &MoveModifiers::default(), &w, 1.0 / 60.0, &mut scratch);
        }
        for _ in 0..144 {
            simulate(&mut b, &input, &p, &MoveModifiers::default(), &w, 1.0 / 144.0, &mut scratch);
        }
        assert!((a.position - b.position).length() < 0.1, "{} vs {}", a.position, b.position);
    }
}
