// The depth of the terrain's ground as the sun sees it: one shadow map.

@group(0) @binding(0) var<uniform> to_map: mat4x4<f32>;

@vertex
fn vertex(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return to_map * vec4<f32>(position, 1.0);
}
