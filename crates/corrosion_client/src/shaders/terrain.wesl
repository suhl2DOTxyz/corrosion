// CORROSION terrain shading: multi-scale detail (breaks texture tiling),
// side projection on cliffs (rock strata instead of stretched texture),
// large-scale tonal patches. Base colour comes from the vertex colours.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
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
    // x: fine scale, y: mid scale, z: macro scale, w: detail strength
    scales: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> terrain: TerrainParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var noise_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var noise_sampler: sampler;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let w = in.world_position.xyz;
    let n = normalize(in.world_normal);
    let fine = textureSample(noise_texture, noise_sampler, w.xz * terrain.scales.x).r;
    let mid = textureSample(noise_texture, noise_sampler, w.xz * terrain.scales.y + vec2<f32>(0.37, 0.71)).r;
    let large = textureSample(noise_texture, noise_sampler, w.xz * terrain.scales.z + vec2<f32>(0.13, 0.29)).r;
    // Close-up grain (≈0.7 m) so the ground is not blurry at your feet.
    let grain = textureSample(noise_texture, noise_sampler, w.xz * 1.43 + vec2<f32>(0.61, 0.17)).r;
    // Cliffs: triplanar side projection (X and Z planes weighted by the normal),
    // squashed vertically for layered rock strata.
    let bx = textureSample(noise_texture, noise_sampler, vec2<f32>(w.z * 0.22, w.y * 0.6)).r;
    let bz = textureSample(noise_texture, noise_sampler, vec2<f32>(w.x * 0.22, w.y * 0.6)).r;
    let wx = abs(n.x) / max(abs(n.x) + abs(n.z), 1e-4);
    let side = mix(bz, bx, wx);
    let steep = smoothstep(0.86, 0.62, n.y);

    let ground = mix(0.62, 1.14, fine) * mix(0.82, 1.12, mid) * mix(0.9, 1.08, grain);
    let rock = mix(0.55, 1.15, side);
    var detail = mix(ground, rock, steep);
    detail = mix(1.0, detail, terrain.scales.w) * mix(0.86, 1.1, large);

    pbr_input.material.base_color = vec4<f32>(pbr_input.material.base_color.rgb * detail, 1.0);
    // Rougher on rock, slightly glossier wet sand near the water line.
    let wet = smoothstep(0.8, 0.0, w.y) * (1.0 - steep);
    pbr_input.material.perceptual_roughness = mix(0.95, 0.6, wet);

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
