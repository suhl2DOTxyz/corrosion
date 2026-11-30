// CORROSION sky dome: colour gradient, sun, moon, stars and a weather-driven
// cloud layer, drawn on a large sphere that follows the camera.
//
// The horizon colour equals the distance-fog colour and the result goes
// through the same tonemapping as lit surfaces, so fogged terrain melts into
// the sky without a seam.
import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
@if(TONEMAP_IN_SHADER)
import bevy_core_pipeline::tonemapping;

struct SkyParams {
    // rgb: zenith colour, w: haze (fog hides the sky).
    zenith: vec4<f32>,
    // Equals the fog colour.
    horizon: vec4<f32>,
    // xyz: towards the sun, w: sun disc visibility.
    sun_dir: vec4<f32>,
    // rgb: sun glow colour, w: glow strength.
    sun_color: vec4<f32>,
    // xyz: towards the moon, w: moon visibility.
    moon_dir: vec4<f32>,
    // rgb: sunlit cloud colour, w: coverage 0..1.
    cloud_lit: vec4<f32>,
    // rgb: shaded cloud colour, w: how dark thick clouds get (rain).
    cloud_shade: vec4<f32>,
    // xy: cloud drift offset, z: star visibility, w: lightning flash.
    misc: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> sky: SkyParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var noise_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2)
var noise_sampler: sampler;

fn hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
}

fn cloud_noise(uv: vec2<f32>) -> f32 {
    let a = textureSample(noise_texture, noise_sampler, uv).r;
    let b = textureSample(noise_texture, noise_sampler, uv * 2.71 + vec2<f32>(0.31, 0.77)).r;
    let c = textureSample(noise_texture, noise_sampler, uv * 7.13 + vec2<f32>(0.53, 0.19)).r;
    return a * 0.58 + b * 0.3 + c * 0.12;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(in.world_position.xyz - view.world_position.xyz);
    let up = dir.y;
    let h = clamp(up, 0.0, 1.0);

    // Gradient; below the horizon everything is fog colour.
    var col = mix(sky.horizon.rgb, sky.zenith.rgb, pow(h, 0.5));

    // Sun glow (wide halo plus a tighter corona) and disc.
    let sd = normalize(sky.sun_dir.xyz);
    let cos_sun = dot(dir, sd);
    let toward = max(cos_sun, 0.0);
    col += sky.sun_color.rgb * (pow(toward, 6.0) * 0.25 + pow(toward, 90.0) * 0.8) * sky.sun_color.w;
    let disc = smoothstep(0.99962, 0.99982, cos_sun) * sky.sun_dir.w * step(0.0, up + 0.02);

    // Moon disc.
    let moon = smoothstep(0.99955, 0.99972, dot(dir, normalize(sky.moon_dir.xyz))) * sky.moon_dir.w;

    // Stars: one candidate per direction cell.
    let cells = dir * 260.0;
    let cell = floor(cells);
    let r = hash3(cell);
    let offset = vec3<f32>(hash3(cell + 3.1), hash3(cell + 7.7), hash3(cell + 1.3)) * 0.6 + 0.2;
    let star_d = length(cells - cell - offset);
    let twinkle = 0.75 + 0.25 * sin(r * 6283.0 + sky.misc.x * 40.0);
    let stars = step(0.9972, r) * smoothstep(0.35, 0.0, star_d) * twinkle * sky.misc.z * smoothstep(0.02, 0.2, up);

    // Clouds: a flat layer projected onto the dome, drifting with the wind.
    let k = 1.0 / (h + 0.1);
    let uv = dir.xz * k * 0.17 + sky.misc.xy;
    let n = cloud_noise(uv);
    // Density towards the sun: if denser there, this point is in shadow.
    let sun_flat = sd.xz + vec2<f32>(1e-4, 0.0);
    let n_sun = cloud_noise(uv + normalize(sun_flat) * 0.035);
    let coverage = sky.cloud_lit.w;
    let threshold = mix(0.72, 0.22, coverage);
    let density = smoothstep(threshold, threshold + 0.16, n);
    let lit = clamp(0.62 - (n_sun - n) * 5.0, 0.0, 1.0);
    var cloud = mix(sky.cloud_shade.rgb, sky.cloud_lit.rgb, lit);
    // Thick (rain) clouds darken towards their cores.
    cloud *= mix(1.0, 0.55, smoothstep(threshold + 0.05, threshold + 0.35, n) * sky.cloud_shade.w);
    // Bright edges facing the sun.
    cloud += sky.sun_color.rgb * pow(toward, 10.0) * (1.0 - density) * 0.6 * sky.sun_color.w;
    // Distant clouds take on the horizon haze.
    cloud = mix(sky.horizon.rgb, cloud, smoothstep(0.0, 0.3, up));
    let cloud_amount = density * smoothstep(0.0, 0.08, up);

    col += disc * sky.sun_color.rgb * 5.0 + moon * vec3<f32>(0.85, 0.88, 0.95) + stars * vec3<f32>(1.0, 0.97, 0.92);
    col = mix(col, cloud, cloud_amount);
    // Fog and heavy rain hide the sky, most of all near the horizon.
    col = mix(col, sky.horizon.rgb, sky.zenith.w * (0.95 - 0.35 * h));
    if (up < 0.0) {
        col = sky.horizon.rgb;
    }
    // Lightning lights the clouds from inside.
    col += sky.misc.w * (0.35 + cloud_amount) * vec3<f32>(0.75, 0.8, 1.0);

    var out = vec4<f32>(col, 1.0);
@if(TONEMAP_IN_SHADER) {
    out = tonemapping::tone_mapping(out, view.color_grading);
}
    return out;
}
