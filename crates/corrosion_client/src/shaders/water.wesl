// CORROSION sea surface: animated swell and ripples, sky reflection with
// Fresnel, sun glints from PBR specular, and fog like every other surface.
// A baked water-depth map adds shallow turquoise water and surf foam.
//
// The world has no environment map, so the reflection of the sky is added by
// hand from the same zenith/horizon colours the sky dome uses.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
};
import bevy_pbr::render::mesh_view_bindings::{view, globals};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct WaterParams {
    // Linear sky colours for the reflection.
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    // xy: wind direction (unit, world x/z), z: choppiness 0..1, w: reflection strength.
    wind: vec4<f32>,
    // rgb: deep water colour, a: opacity looking straight down.
    deep: vec4<f32>,
    // x: 1 / world size, y: metres encoded by the depth map (0: no map yet).
    shore: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> water: WaterParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var noise_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var noise_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var depth_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var depth_sampler: sampler;

fn noise_slope(uv: vec2<f32>) -> vec2<f32> {
    let e = 1.0 / 256.0;
    let dx = textureSample(noise_texture, noise_sampler, uv + vec2<f32>(e, 0.0)).r - textureSample(noise_texture, noise_sampler, uv - vec2<f32>(e, 0.0)).r;
    let dz = textureSample(noise_texture, noise_sampler, uv + vec2<f32>(0.0, e)).r - textureSample(noise_texture, noise_sampler, uv - vec2<f32>(0.0, e)).r;
    return vec2<f32>(dx, dz) / (2.0 * e);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.world_position.xz;
    let t = globals.time;
    let to_eye = view.world_position.xyz - in.world_position.xyz;
    let dist = length(to_eye);
    let v = to_eye / max(dist, 1e-4);
    // Waves fade with distance so they do not shimmer at the horizon.
    let near = 1.0 - smoothstep(60.0, 450.0, dist);
    let chop = water.wind.z;
    let wind = water.wind.xy;

    // Swell: deep-water waves (speed from the dispersion relation), leaning
    // towards the wind direction.
    var dirs = array<vec2<f32>, 4>(vec2<f32>(0.8, 0.6), vec2<f32>(-0.45, 0.89), vec2<f32>(0.96, -0.28), vec2<f32>(-0.71, -0.7));
    var lens = array<f32, 4>(17.0, 10.5, 6.3, 3.7);
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < 4; i = i + 1) {
        let d = normalize(mix(dirs[i], wind, 0.55));
        let k = 6.2831853 / lens[i];
        let omega = sqrt(9.81 * k);
        let amp = lens[i] * 0.011 * (0.35 + chop);
        slope += d * k * amp * cos(k * dot(d, p) - omega * t + f32(i) * 1.7);
    }
    // Ripples: two noise layers drifting with the wind.
    slope += noise_slope(p * 0.045 + wind * t * 0.012) * 0.02 * (0.5 + chop);
    slope += noise_slope(p * 0.13 - vec2<f32>(wind.y, -wind.x) * t * 0.02) * 0.008 * (0.6 + chop);
    let n = normalize(vec3<f32>(-slope.x * near, 1.0, -slope.y * near));
    pbr_input.N = n;

    // How deep the water is here (metres); without a map it is all deep sea.
    var depth = 100.0;
    if (water.shore.y > 0.0) {
        let d = textureSampleLevel(depth_texture, depth_sampler, p * water.shore.x, 0.0).r * water.shore.y;
        depth = select(d, 100.0, d >= water.shore.y * 0.99);
    }
    let shallow = 1.0 - smoothstep(0.0, 4.0, depth);
    // Surf: foam bands rolling in towards the beach plus a line at the waterline,
    // both broken up by drifting noise.
    let breakup = textureSample(noise_texture, noise_sampler, p * 0.07 + wind * t * 0.01).r;
    let bands = smoothstep(0.6, 0.97, sin(depth * 2.6 + t * 1.3)) * (1.0 - smoothstep(0.4, 2.4, depth));
    let edge = 1.0 - smoothstep(0.05, 0.45, depth);
    let foam = clamp((bands * smoothstep(0.4, 0.7, breakup) + edge * smoothstep(0.3, 0.6, breakup)) * (0.6 + 0.4 * chop) * near, 0.0, 1.0);

    let cos_v = clamp(dot(n, v), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - cos_v, 5.0);
    // Shallow water is lighter, greener and more see-through.
    let water_rgb = mix(water.deep.rgb, vec3<f32>(0.035, 0.17, 0.16), shallow * 0.85);
    let water_a = mix(water.deep.a, 0.3, shallow);
    pbr_input.material.base_color = mix(
        vec4<f32>(water_rgb, mix(water_a, 1.0, fresnel)),
        vec4<f32>(0.8, 0.84, 0.84, 0.92),
        foam
    );
    pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.85, foam);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color
    );

    var out: FragmentOutput;
@if(PREPASS_PIPELINE) {
    out = deferred_output(in, pbr_input);
} @else {
    var color = apply_pbr_lighting(pbr_input);
    // Reflected sky.
    let r = reflect(-v, n);
    let sky = mix(water.horizon.rgb, water.zenith.rgb, pow(clamp(r.y, 0.0, 1.0), 0.5));
    color = vec4<f32>(color.rgb + sky * fresnel * water.wind.w * (1.0 - foam), color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, color);
}
    return out;
}
