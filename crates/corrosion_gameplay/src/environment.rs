//! Day/night model shared by client (lighting) and server (temperature).

use corrosion_shared::Vec3;
use corrosion_shared::math::smoothstep;

/// Direction *from* the sun towards the world for an in-game hour (0..24).
/// Sunrise at 06:00 in the east (+X), sunset at 18:00 in the west.
pub fn sun_direction(hours: f32) -> Vec3 {
    let angle = (hours - 6.0) / 24.0 * std::f32::consts::TAU;
    -Vec3::new(angle.cos(), angle.sin(), 0.35).normalize()
}

/// Sine of the sun's elevation above the horizon.
pub fn sun_height(hours: f32) -> f32 {
    -sun_direction(hours).y
}

/// 0 at night, 1 in full daylight.
pub fn daylight(hours: f32) -> f32 {
    smoothstep(-0.08, 0.25, sun_height(hours))
}

/// Temperature swing between day and night in degrees Celsius.
pub const NIGHT_COOLING_C: f32 = 7.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daylight_follows_the_clock() {
        assert!(daylight(12.0) > 0.99);
        assert!(daylight(0.0) < 0.01);
        assert!(sun_height(6.0).abs() < 0.02);
        assert!(sun_direction(12.0).y < -0.9);
    }
}
