// CORROSION object surfaces: photographic detail on vertex-coloured models.
//
// Every object mesh (trees, rocks, buildings, deployables, animals, players,
// held items) carries box-projected UVs in metres (uv) and a surface id
// (uv_b.x: 0 = plain, 1..7 = bark, wood, stone, metal, foliage, cloth, hide).
// The detail maps are normalised to a mean of 0.3, so dividing by 0.3 keeps
// the authored vertex colour on average while adding real texture. Normal
// maps are applied with a tangent frame derived from screen-space
// derivatives, so meshes need no tangent attribute.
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

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var detail_array: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var detail_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var normal_array: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var normal_sampler: sampler;
// x: rain wetness 0..1, y: normal maps (1 on, 0 off: Low quality).
@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var<uniform> surface_params: vec4<f32>;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    var surface = 0;
    var uv = vec2<f32>(0.0);
@if(VERTEX_UVS_A) {
    uv = in.uv;
}
@if(VERTEX_UVS_B) {
    surface = i32(in.uv_b.x + 0.5);
}
    let s = clamp(surface, 0, 7);
    // Metres per texture repeat, roughness and normal strength per surface.
    var tiles = array<f32, 8>(1.0, 1.6, 1.4, 2.0, 1.6, 1.3, 0.45, 0.7);
    var roughness = array<f32, 8>(0.88, 0.95, 0.86, 0.9, 0.6, 0.85, 0.95, 0.75);
    var bump = array<f32, 8>(0.0, 1.0, 0.7, 0.9, 0.6, 0.8, 0.8, 0.9);

    let tuv = uv / tiles[s];
    let layer = max(s - 1, 0);
    // Derivatives are taken in uniform control flow, before any branch.
    let p = in.world_position.xyz;
    let dp1 = dpdx(p);
    let dp2 = dpdy(p);
    let duv1 = dpdx(tuv);
    let duv2 = dpdy(tuv);
    let camera_distance = length(p - view_bindings::view.world_position.xyz);
    // Normal-map detail is invisible beyond a few dozen metres.
    let use_normals = surface_params.y > 0.5 && camera_distance < 70.0;

    if (s > 0) {
        var detail = textureSampleGrad(detail_array, detail_sampler, tuv, layer, duv1, duv2).rgb * (1.0 / 0.3);
        // A rotated, broader sample breaks up obvious repetition on nearby objects.
        // Keep the extra fetch off at Low quality and at distances where detail is tiny.
        if (surface_params.y > 0.5 && camera_distance < 55.0) {
            let rot = mat2x2<f32>(0.83, 0.55, -0.55, 0.83) * 0.31;
            let macro_uv = rot * tuv + vec2<f32>(0.37, 0.11);
            let macro_detail = textureSampleGrad(detail_array, detail_sampler, macro_uv, layer, rot * duv1, rot * duv2).rgb * (1.0 / 0.3);
            detail = mix(detail, macro_detail, 0.28);
        }
        pbr_input.material.base_color = vec4<f32>(pbr_input.material.base_color.rgb * detail, 1.0);
        pbr_input.material.perceptual_roughness = roughness[s];

        if (use_normals) {
        let tn = textureSampleGrad(normal_array, normal_sampler, tuv, layer, duv1, duv2).xyz * 2.0 - 1.0;
        // Cotangent frame (Schüler): T follows +U, B follows +V.
        let n = pbr_input.N;
        let dp2perp = cross(dp2, n);
        let dp1perp = cross(n, dp1);
        let t = dp2perp * duv1.x + dp1perp * duv2.x;
        let b = dp2perp * duv1.y + dp1perp * duv2.y;
        let inv = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
        // OpenGL-style normal maps: green points towards decreasing V.
        let k = bump[s];
        pbr_input.N = normalize((t * tn.x - b * tn.y) * inv * k + n * max(tn.z, 0.2));
        }
    }

    // Rain: wet surfaces darken and turn glossy, upward faces most.
    let wet = surface_params.x * (0.45 + 0.55 * smoothstep(-0.2, 0.7, pbr_input.N.y));
    pbr_input.material.base_color = vec4<f32>(pbr_input.material.base_color.rgb * mix(1.0, 0.68, wet), pbr_input.material.base_color.a);
    pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.32, wet);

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
