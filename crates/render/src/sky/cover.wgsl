// One triangle over the whole picture, behind everything.

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    // Where in the picture: x and y from -1 to 1, y up.
    @location(0) at: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> VertexOut {
    let at = vec2<f32>(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    var out: VertexOut;
    // Depth 0 is the far plane.
    out.clip = vec4<f32>(at, 0.0, 1.0);
    out.at = at;
    return out;
}
