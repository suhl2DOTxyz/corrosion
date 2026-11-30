// CORROSION precipitation: rain streaks or snowflakes drawn on open cylinders
// centred on the camera (a few nested radii give depth). Drops fall in world
// space, so jumping or walking does not drag the rain along vertically.
import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
@if(TONEMAP_IN_SHADER)
import bevy_core_pipeline::tonemapping;

struct RainParams {
    // x: intensity 0..1, y: time (s), z: 0 rain / 1 snow, w: layer seed.
    a: vec4<f32>,
    // xy: wind (m/s, world x/z), z: columns per metre, w: visibility (shelter fade).
    b: vec4<f32>,
    // rgb: lit colour of drops, a: opacity.
    color: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> rain: RainParams;

fn hash11(x: f32) -> f32 {
    return fract(sin(x * 127.1 + rain.a.w * 311.7) * 43758.5453);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let intensity = rain.a.x;
    let t = rain.a.y;
    let snow = rain.a.z > 0.5;
    let cols = rain.b.z;
    let fall = select(9.5, 1.1, snow);
    let period = select(2.4, 0.8, snow);

    // Tangential wind component around the cylinder slants the streaks.
    let rel = in.world_position.xz - view.world_position.xz;
    let tangent = normalize(vec2<f32>(-rel.y, rel.x) + vec2<f32>(1e-5, 0.0));
    let drift = clamp(dot(rain.b.xy, tangent) / fall, -1.5, 1.5);
    let wy = in.world_position.y;

    // uv: x = metres around the cylinder, y = metres from its centre height.
    var u = 0.0;
    var v = 0.0;
@if(VERTEX_UVS_A) {
    u = in.uv.x;
    v = in.uv.y;
}
    let x = (u + (wy + t * fall) * drift) * cols;
    let aa = fwidth(x);
    let col = floor(x);
    let fx = fract(x) - 0.5;
    let r1 = hash11(col);
    let r2 = hash11(col + 17.3);
    let r3 = hash11(col + 41.9);
    let speed = fall * (0.85 + 0.3 * r2);
    let y = (wy + t * speed) / period + r3 * 7.0;
    let row = floor(y);
    let fy = fract(y);
    // Only some columns and some drops in each column fall, depending on intensity.
    let live = step(1.0 - intensity * 0.9, r1) * step(0.3, hash11(col * 3.7 + row * 13.1));

    var a = 0.0;
    if (snow) {
        let wobble = sin(t * 1.6 + row * 3.1 + r2 * 6.28) * 0.3;
        let d = vec2<f32>((fx - wobble) / cols, (fy - 0.5) * period);
        a = smoothstep(0.022, 0.008, length(d));
    } else {
        let len = 0.55 / period;
        let along = smoothstep(0.0, len * 0.3, fy) * (1.0 - smoothstep(len * 0.6, len, fy));
        let across = 1.0 - smoothstep(0.0, 0.06 + aa, abs(fx - (r2 - 0.5) * 0.6));
        a = along * across;
    }
    // Fade out towards the top and bottom of the cylinder.
    let vy = abs(v) / 12.0;
    a *= live * (1.0 - smoothstep(0.55, 1.0, vy)) * rain.b.w * rain.color.a * clamp(intensity * 1.5, 0.0, 1.0);

    var out = vec4<f32>(rain.color.rgb, a);
@if(TONEMAP_IN_SHADER) {
    out = tonemapping::tone_mapping(out, view.color_grading);
}
    return out;
}
