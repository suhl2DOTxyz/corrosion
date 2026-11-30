// CORROSION vegetation sway: Bevy's standard mesh vertex shader plus a wind
// displacement. Each vertex carries a sway weight in uv_b.y (0 for rocks,
// buildings, animals and tools; growing with height on trees and plants;
// grass tips). Leaves (surface 5) also flutter. Wind strength and direction
// come from the material (surface_params.z = strength 0..1, .w = direction).
import bevy_pbr::render::{
    mesh_functions,
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::globals,
};

// x: wetness, y: normal maps, z: wind strength, w: wind direction (radians).
@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var<uniform> surface_params: vec4<f32>;

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);

@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);

@if(VERTEX_POSITIONS) {
    var world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    var weight = 0.0;
    var surface = 0.0;
@if(VERTEX_UVS_B) {
    weight = vertex.uv_b.y;
    surface = vertex.uv_b.x;
}
    if (weight > 0.0) {
        let t = globals.time;
        let strength = surface_params.z;
        let dir = vec2<f32>(cos(surface_params.w), sin(surface_params.w));
        // Neighbouring plants move slightly out of step; gusts roll across the land.
        let phase = dot(world.xz, vec2<f32>(0.11, 0.07));
        let gust = 0.65 + 0.35 * sin(t * 0.45 + dot(world.xz, dir) * 0.02);
        let sway = (0.55 + 0.45 * sin(t * 1.3 + phase)) * gust;
        var offset = dir * strength * weight * 0.3 * sway;
        // Leaves flutter in every direction.
        if (abs(surface - 5.0) < 0.5) {
            let f = sin(t * 7.0 + phase * 13.0 + world.y * 2.0) * 0.035 * (0.3 + strength);
            offset += vec2<f32>(f, -f * 0.7) * min(weight * 3.0, 1.0);
        }
        world = vec4<f32>(world.x + offset.x, world.y, world.z + offset.y, world.w);
    }
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
}

@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;

@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex_in.instance_index);

@if(VERTEX_COLORS)
    out.color = vertex.color;

@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;

@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex_in.instance_index, world_from_local[3]);

    return out;
}
