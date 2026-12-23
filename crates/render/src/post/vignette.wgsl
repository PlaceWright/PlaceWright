// The vignette: a colour laid over the finished picture, clear in the middle and
// strongest in the corners.

struct Vignette {
    // The colour, as the target takes it, and how strong the corners are.
    colour: vec4<f32>,
}

@group(0) @binding(0) var<uniform> vignette: Vignette;

struct Corner {
    @builtin(position) position: vec4<f32>,
    // From -1 to 1 across and down the picture.
    @location(0) at: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Corner {
    // A strip of four corners that covers the picture.
    let at = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u)) * 2.0 - 1.0;
    var out: Corner;
    out.position = vec4<f32>(at, 0.5, 1.0);
    out.at = at;
    return out;
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    // Nothing in the middle, all of it at a corner, whatever the picture's shape.
    let reach = length(in.at) / 1.41421356;
    let share = smoothstep(0.3, 1.0, reach);
    return vec4<f32>(vignette.colour.rgb, vignette.colour.a * share);
}
