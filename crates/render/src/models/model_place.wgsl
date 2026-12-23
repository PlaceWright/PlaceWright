// Where a corner of a custom mesh lies: `axis_x`, `axis_y`, `axis_z` and `position` are
// an instance's, as `model.wgsl` has them.
//
// Every shader that draws custom meshes places them with this, the picture's, the
// shadow maps' and the highlights', so each finds a face at exactly the depth the
// others do.

// A corner in studs along the part's own axes.
fn model_local(
    corner: vec3<f32>,
    axis_x: vec4<f32>,
    axis_y: vec4<f32>,
    axis_z: vec4<f32>,
) -> vec3<f32> {
    return corner * vec3<f32>(axis_x.w, axis_y.w, axis_z.w);
}

// A corner of the mesh in the world.
fn model_world(
    corner: vec3<f32>,
    axis_x: vec4<f32>,
    axis_y: vec4<f32>,
    axis_z: vec4<f32>,
    position: vec4<f32>,
) -> vec3<f32> {
    let local = model_local(corner, axis_x, axis_y, axis_z);
    return position.xyz + axis_x.xyz * local.x + axis_y.xyz * local.y + axis_z.xyz * local.z;
}
