// CORROSION terrain: photographic texture splatting.
//
// Six layers (grass, forest floor, sand, rock, snow, mud) live in a texture
// array. Per-vertex weights arrive in uv (forest, sand), uv_b (rock, snow) and
// colour alpha (mud); grass takes the remainder. Only layers with weight are
// sampled. Rock is projected triplanar so cliffs are not stretched; other
// layers use a top projection with a second, larger-scale sample to hide
// tiling. Normal maps add small-scale relief on flat ground.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
    mesh_view_bindings as view_bindings,
};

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

struct TerrainParams {
    // x: rain wetness 0..1, y: detail (1 full, 0 cheap: Low quality), z: macro variation scale, w: normal map strength
    scales: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> terrain: TerrainParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var noise_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var noise_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var albedo_array: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var albedo_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(105)
var normal_array: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(106)
var normal_sampler: sampler;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let w = in.world_position.xyz;
    let n = normalize(in.world_normal);
    // Screen-space derivatives, taken in uniform control flow; the loop below
    // skips absent layers per pixel, so it must use explicit gradients.
    let dx = dpdx(w);
    let dy = dpdy(w);
    // Normal maps are invisible far away; the cheap path (Low quality) skips
    // them and the anti-tiling sample everywhere.
    let cam_dist = length(in.world_position.xyz - view_bindings::view.world_position.xyz);
    let full = terrain.scales.y > 0.5;
    let use_normals = full && cam_dist < 150.0;

    // Layer weights.
    var weights = array<f32, 6>(0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    var tint = vec3<f32>(1.0, 1.0, 1.0);
@if(VERTEX_UVS_A) {
    weights[1] = in.uv.x;
    weights[2] = in.uv.y;
}
@if(VERTEX_UVS_B) {
    weights[3] = in.uv_b.x;
    weights[4] = in.uv_b.y;
}
@if(VERTEX_COLORS) {
    tint = in.color.rgb;
    weights[5] = in.color.a;
}
    weights[0] = max(1.0 - weights[1] - weights[2] - weights[3] - weights[4] - weights[5], 0.0);

    // Metres per texture repeat for each layer.
    var tiles = array<f32, 6>(3.0, 4.0, 4.5, 7.0, 6.0, 3.5);
    var roughness = array<f32, 6>(0.95, 0.9, 0.93, 0.82, 0.55, 0.62);

    // Triplanar weights for rock.
    var tri = pow(abs(n), vec3<f32>(4.0));
    tri = tri / (tri.x + tri.y + tri.z);

    var albedo = vec3<f32>(0.0);
    var tnormal = vec3<f32>(0.0);
    var rough = 0.0;
    var total = 0.0;
    for (var i = 0; i < 6; i = i + 1) {
        let wt = weights[i];
        if (wt < 0.015) {
            continue;
        }
        let s = 1.0 / tiles[i];
        var c: vec3<f32>;
        var tn: vec3<f32>;
        let gxz = vec4<f32>(dx.xz * s, dy.xz * s);
        if (i == 3) {
            let cx = textureSampleGrad(albedo_array, albedo_sampler, vec2<f32>(w.z, -w.y) * s, i, vec2<f32>(dx.z, -dx.y) * s, vec2<f32>(dy.z, -dy.y) * s).rgb;
            let cy = textureSampleGrad(albedo_array, albedo_sampler, w.xz * s, i, gxz.xy, gxz.zw).rgb;
            let cz = textureSampleGrad(albedo_array, albedo_sampler, vec2<f32>(w.x, -w.y) * s, i, vec2<f32>(dx.x, -dx.y) * s, vec2<f32>(dy.x, -dy.y) * s).rgb;
            c = cx * tri.x + cy * tri.y + cz * tri.z;
            tn = vec3<f32>(0.0, 0.0, 1.0);
            if (use_normals) {
                let ny = textureSampleGrad(normal_array, normal_sampler, w.xz * s, i, gxz.xy, gxz.zw).xyz * 2.0 - 1.0;
                tn = mix(tn, ny, tri.y);
            }
        } else {
            let uv = w.xz * s;
            c = textureSampleGrad(albedo_array, albedo_sampler, uv, i, gxz.xy, gxz.zw).rgb;
            if (full) {
                // A second, rotated and larger sample breaks visible repetition.
                let rot = mat2x2<f32>(0.83, 0.55, -0.55, 0.83) * 0.31;
                let uv2 = rot * uv + vec2<f32>(0.37, 0.11);
                let far = textureSampleGrad(albedo_array, albedo_sampler, uv2, i, rot * gxz.xy, rot * gxz.zw).rgb;
                c = mix(c, far, 0.35);
            }
            tn = vec3<f32>(0.0, 0.0, 1.0);
            if (use_normals) {
                tn = textureSampleGrad(normal_array, normal_sampler, uv, i, gxz.xy, gxz.zw).xyz * 2.0 - 1.0;
            }
        }
        albedo += c * wt;
        tnormal += tn * wt;
        rough += roughness[i] * wt;
        total += wt;
    }
    albedo /= max(total, 1e-4);
    tnormal /= max(total, 1e-4);
    rough /= max(total, 1e-4);

    // Large-scale tonal patches.
    let large = textureSample(noise_texture, noise_sampler, w.xz * terrain.scales.z + vec2<f32>(0.13, 0.29)).r;
    albedo *= tint * mix(0.88, 1.08, large);

    // Tangent space of a top projection: u = +X, v = +Z (OpenGL normal maps: green up = -Z).
    let steep = smoothstep(0.86, 0.62, n.y);
    let strength = terrain.scales.w * (1.0 - steep);
    let perturbed = normalize(n + vec3<f32>(tnormal.x, 0.0, -tnormal.y) * strength);
    pbr_input.N = perturbed;

    // Glossier wet ground at the waterline, and everywhere after rain.
    let shore = smoothstep(0.8, 0.0, w.y) * (1.0 - steep);
    let rain_wet = terrain.scales.x * mix(1.0, 0.6, steep);
    pbr_input.material.base_color = vec4<f32>(albedo * mix(1.0, 0.62, rain_wet), 1.0);
    pbr_input.material.perceptual_roughness = mix(mix(rough, 0.45, shore), 0.28, rain_wet);

    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color
    );

    var out: FragmentOutput;
@if(PREPASS_PIPELINE) {
    out = deferred_output(in, pbr_input);
} @else {
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
}
    return out;
}
