// The depth of each custom mesh as the sun sees it: one shadow map.

@group(0) @binding(0) var<uniform> to_map: mat4x4<f32>;
@group(1) @binding(0) var color_map: texture_2d<f32>;
@group(1) @binding(4) var map_sampler: sampler;

struct ShadowIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // As `model.wgsl` has them.
    @location(5) axis_x: vec4<f32>,
    @location(6) axis_y: vec4<f32>,
    @location(7) axis_z: vec4<f32>,
    @location(8) place: vec4<f32>,
}

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex(in: ShadowIn) -> ShadowOut {
    let world = in.place.xyz
        + in.axis_x.xyz * (in.position.x * in.axis_x.w)
        + in.axis_y.xyz * (in.position.y * in.axis_y.w)
        + in.axis_z.xyz * (in.position.z * in.axis_z.w);
    return ShadowOut(to_map * vec4<f32>(world, 1.0), in.uv);
}

// Leaves out what the colour image cuts out.
@fragment
fn cut(in: ShadowOut) {
    if textureSample(color_map, map_sampler, in.uv).a < 0.5 {
        discard;
    }
}
