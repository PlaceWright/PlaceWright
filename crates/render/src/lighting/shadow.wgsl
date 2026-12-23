// The depth of each block as the sun sees it: one shadow map.

@group(0) @binding(0) var<uniform> to_map: mat4x4<f32>;

struct VertexIn {
    @location(0) corner: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

struct InstanceIn {
    @location(2) axis_x: vec4<f32>,
    @location(3) axis_y: vec4<f32>,
    @location(4) axis_z: vec4<f32>,
    @location(5) position: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) uv_u: vec4<f32>,
    @location(8) uv_v: vec4<f32>,
    @location(9) under: vec4<f32>,
    // x: the radius the block's edges are rounded with, in studs.
    @location(10) round: vec4<f32>,
}

@vertex
fn vertex(in: VertexIn, instance: InstanceIn) -> @builtin(position) vec4<f32> {
    // A corner of a rounded block is pulled in by the radius and pushed back out the
    // way its surface points, which leaves every other mesh as it is.
    let local = in.corner * vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w)
        + instance.round.x * (in.normal - 2.0 * in.corner);
    let world = instance.position.xyz
        + instance.axis_x.xyz * local.x
        + instance.axis_y.xyz * local.y
        + instance.axis_z.xyz * local.z;
    return to_map * vec4<f32>(world, 1.0);
}

// One triangle over the whole map at its farthest depth, which clears the part of it
// the pass is held to, to draw that part again.
@vertex
fn clear(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let at = vec2<f32>(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return vec4<f32>(at, 1.0, 1.0);
}
