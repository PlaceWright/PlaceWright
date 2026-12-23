// Bending a custom mesh to where its bones are.
//
// `BEND` is made the number of the bind group before this is compiled. `no_bend.wgsl`
// stands in its place on a device whose vertex shaders read no storage; what is bent is
// bent on the processor there.

// Each corner's four bones, two to a number, and then its four shares of them.
@group(BEND) @binding(0) var<storage, read> bend_shares: array<vec4<u32>>;
// What takes a point from where it rests to where its bone has it, three rows a bone:
// every bone of every mesh of the frame.
@group(BEND) @binding(1) var<storage, read> bend_bones: array<mat3x4<f32>>;

struct Bent {
    position: vec3<f32>,
    normal: vec3<f32>,
    tangent: vec3<f32>,
}

// A corner where its bones have it. `start` is one more than the place of the mesh's
// first bone, or 0 for a mesh that is not bent.
fn bent(position: vec3<f32>, normal: vec3<f32>, tangent: vec3<f32>, corner: u32, start: f32) -> Bent {
    if start < 0.5 {
        return Bent(position, normal, tangent);
    }
    let first = u32(start - 0.5);
    let shares = bend_shares[corner];
    let bones = vec4<u32>(shares.x & 0xffffu, shares.x >> 16u, shares.y & 0xffffu, shares.y >> 16u);
    let parts = vec4<f32>(unpack2x16unorm(shares.z), unpack2x16unorm(shares.w));
    let moved = (bend_bones[first + bones.x] * parts.x
        + bend_bones[first + bones.y] * parts.y
        + bend_bones[first + bones.z] * parts.z
        + bend_bones[first + bones.w] * parts.w)
        * (1.0 / max(parts.x + parts.y + parts.z + parts.w, 0.0001));
    return Bent(
        vec4<f32>(position, 1.0) * moved,
        vec4<f32>(normal, 0.0) * moved,
        vec4<f32>(tangent, 0.0) * moved,
    );
}
