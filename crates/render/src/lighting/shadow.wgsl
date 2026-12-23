// The depth of each block as the sun sees it: one shadow map.
//
// `block_place.wgsl` is put before this file.

@group(0) @binding(0) var<uniform> to_map: mat4x4<f32>;

@vertex
fn vertex(in: VertexIn, instance: InstanceIn) -> @builtin(position) vec4<f32> {
    let world = block_world(block_local(in, instance), instance);
    return to_map * vec4<f32>(world, 1.0);
}

// One triangle over the whole map at its farthest depth, which clears the part of it
// the pass is held to, to draw that part again.
@vertex
fn clear(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let at = vec2<f32>(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return vec4<f32>(at, 1.0, 1.0);
}
