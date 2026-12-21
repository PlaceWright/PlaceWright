// The depth of the terrain's ground as the sun sees it: one shadow map.

@group(0) @binding(0) var<uniform> to_map: mat4x4<f32>;

@vertex
fn vertex(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) materials: vec4<u32>,
) -> @builtin(position) vec4<f32> {
    var clip = to_map * vec4<f32>(position, 1.0);
    // What a mesh with less detail laps over the chunks beside it is half a wide voxel
    // further from the light, as it is from the eye.
    if normal.w > 0.0 {
        let level = materials.w >> 2u;
        let along = vec3<f32>(to_map[0].z, to_map[1].z, to_map[2].z);
        clip.z += f32(2u << level) * length(along);
    }
    return clip;
}
