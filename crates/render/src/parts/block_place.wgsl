// One corner of a block, as the device is given it, and where it lies.
//
// Every shader that draws blocks places them with this, the picture's, the shadow
// maps' and the highlights', so each finds a face at exactly the depth the others do.

struct VertexIn {
    @location(0) corner: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

struct InstanceIn {
    // The block's X, Y and Z axes in the world; w is its length along that axis.
    @location(2) axis_x: vec4<f32>,
    @location(3) axis_y: vec4<f32>,
    @location(4) axis_z: vec4<f32>,
    // w: the block's material and the finish of each face, as `plan::look` packs them.
    @location(5) position: vec4<f32>,
    // Linear colour, and how visible.
    @location(6) color: vec4<f32>,
    // Image coordinates from a point in studs about the block's centre.
    @location(7) uv_u: vec4<f32>,
    @location(8) uv_v: vec4<f32>,
    // For an image on a solid block: the block's own linear colour, and 1.
    @location(9) under: vec4<f32>,
    // x: the radius the block's edges are rounded with, in studs. y: the mark of the
    // highlight it is drawn again for, in `highlight_mark.wgsl` alone. z: how much of the sky it
    // mirrors.
    @location(10) round: vec4<f32>,
}

// A corner in studs from the block's centre, along the block's own axes. A corner of a
// rounded block is pulled in by the radius and pushed back out the way its surface
// points, which leaves every other mesh as it is.
fn block_local(in: VertexIn, instance: InstanceIn) -> vec3<f32> {
    return in.corner * vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w)
        + instance.round.x * (in.normal - 2.0 * in.corner);
}

// Such a corner in the world.
fn block_world(local: vec3<f32>, instance: InstanceIn) -> vec3<f32> {
    return instance.position.xyz
        + instance.axis_x.xyz * local.x
        + instance.axis_y.xyz * local.y
        + instance.axis_z.xyz * local.z;
}
