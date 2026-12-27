// The vertex stage of draws that facial flexes move, in the colour and the depth passes. It does
// what Bevy's own mesh and prepass vertex stages do, except that the morph targets hold only the
// deltas that exist (rendering/face_flex/sparse.rs writes the table): each vertex reads its own
// entries instead of one row for every channel of the face.
import bevy_pbr::render::{
    mesh_bindings::mesh,
    mesh_functions,
    mesh_types::MorphDescriptor,
    skinning,
    view_transformations::position_world_to_clip,
};
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::forward_io::{Vertex, UncompressedVertex, VertexOutput, decompress_vertex};
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, UncompressedVertex, VertexOutput, decompress_vertex};

@group(2) @binding(2) var<storage> morph_weights: array<f32>;
// Counted in fours of words from the mesh's own start: where each vertex's entries begin (one
// word a vertex, and one more for the end of the last), then the entries: delta and channel.
@group(2) @binding(3) var<storage> morph_table: array<vec4<u32>>;
@group(2) @binding(7) var<storage> prev_morph_weights: array<f32>;
@group(2) @binding(8) var<storage> morph_descriptors: array<MorphDescriptor>;

// Bevy counts a mesh's place in rows of 48 bytes.
const FOURS_IN_A_ROW: u32 = 3u;

fn word(table: u32, index: u32) -> u32 {
    return morph_table[table + index / 4u][index % 4u];
}

// An instance new this frame may have no descriptor yet; its index is then past the last one.
fn descriptor_of(instance_index: u32) -> MorphDescriptor {
    let index = mesh[instance_index].morph_descriptor_index;
    if index >= arrayLength(&morph_descriptors) {
        return MorphDescriptor(0u, 0u, 0u, 0u, 0u);
    }
    return morph_descriptors[index];
}

// Where the vertex's entries begin and end. A descriptor may also be out of date, so the words
// read here may be anything: no entries then, and never a read past the buffer or an endless loop.
fn entries_of(descriptor: MorphDescriptor, vertex: u32) -> vec2<u32> {
    let table = descriptor.targets_offset * FOURS_IN_A_ROW;
    let length = arrayLength(&morph_table);
    if vertex >= descriptor.vertex_count || table + (vertex + 1u) / 4u >= length {
        return vec2(0u);
    }
    let start = word(table, vertex);
    let end = word(table, vertex + 1u);
    if end <= start || end - start > descriptor.weight_count || end > length - table {
        return vec2(0u);
    }
    return table + vec2(start, end);
}

// The instance_index parameter works around a wgpu dx12 bug, as in Bevy's stages.
fn morphed(vertex: UncompressedVertex, instance_index: u32) -> vec3<f32> {
    let descriptor = descriptor_of(instance_index);
    let entries = entries_of(descriptor, vertex.index - mesh[instance_index].first_vertex_index);
    var position = vertex.position;
    for (var i = entries.x; i < entries.y; i++) {
        let entry = morph_table[i];
        let place = descriptor.current_weights_offset + entry.w;
        if entry.w < descriptor.weight_count && place < arrayLength(&morph_weights) {
            position += morph_weights[place] * bitcast<vec3<f32>>(entry.xyz);
        }
    }
    return position;
}

@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS && HAS_PREVIOUS_MORPH)
fn previously_morphed(vertex: UncompressedVertex, instance_index: u32) -> vec3<f32> {
    let descriptor = descriptor_of(instance_index);
    let entries = entries_of(descriptor, vertex.index - mesh[instance_index].first_vertex_index);
    var position = vertex.position;
    for (var i = entries.x; i < entries.y; i++) {
        let entry = morph_table[i];
        let place = descriptor.prev_weights_offset + entry.w;
        if entry.w < descriptor.weight_count && place < arrayLength(&prev_morph_weights) {
            position += prev_morph_weights[place] * bitcast<vec3<f32>>(entry.xyz);
        }
    }
    return position;
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let instance_index = vertex_in.instance_index;
    let vertex = decompress_vertex(vertex_in, instance_index);
    let position = vec4<f32>(morphed(vertex, instance_index), 1.0);
    let mesh_world_from_local = mesh_functions::get_world_from_local(instance_index);
    @if(SKINNED)
    let world_from_local = skinning::skin_model(vertex.joint_indices, vertex.joint_weights, instance_index);
    @if(!SKINNED)
    let world_from_local = mesh_world_from_local;

    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, position);
    out.position = position_world_to_clip(out.world_position.xyz);
    @if(PREPASS_PIPELINE && UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }

    @if(VERTEX_UVS_A)
    out.uv = vertex.uv;
    @if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
    @if(VERTEX_COLORS)
    out.color = vertex.color;

    @if(!PREPASS_PIPELINE || NORMAL_PREPASS_OR_DEFERRED_PREPASS) {
        @if(VERTEX_NORMALS && SKINNED)
        out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
        @if(VERTEX_NORMALS && !SKINNED)
        out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, instance_index);
        @if(VERTEX_TANGENTS)
        out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, instance_index);
    }

    @if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
        @if(HAS_PREVIOUS_MORPH)
        let previous = vec4<f32>(previously_morphed(vertex, instance_index), 1.0);
        @if(!HAS_PREVIOUS_MORPH)
        let previous = vec4<f32>(vertex.position, 1.0);
        @if(SKINNED && HAS_PREVIOUS_SKIN)
        let previous_model = skinning::skin_prev_model(vertex.joint_indices, vertex.joint_weights, instance_index);
        @if(!(SKINNED && HAS_PREVIOUS_SKIN))
        let previous_model = mesh_functions::get_previous_world_from_local(instance_index);
        out.previous_world_position = mesh_functions::mesh_position_local_to_world(previous_model, previous);
    }

    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = instance_index;
    @if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(instance_index, mesh_world_from_local[3]);
    return out;
}
