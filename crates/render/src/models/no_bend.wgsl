// What stands in the place of `bend.wgsl` where the device cannot bend meshes: each
// comes bent already.

struct Bent {
    position: vec3<f32>,
    normal: vec3<f32>,
    tangent: vec3<f32>,
}

fn bent(position: vec3<f32>, normal: vec3<f32>, tangent: vec3<f32>, corner: u32, start: f32) -> Bent {
    return Bent(position, normal, tangent);
}
