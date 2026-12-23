// Lays the highlights over the picture: each one's fill where it shows, and its outline
// round that.

struct Look {
    // Colours as the target mixes them, and how much of each shows.
    fill: vec4<f32>,
    outline: vec4<f32>,
}

struct Looks {
    // x: how wide an outline is, in pixels. y: how many pixels apart it is looked for.
    // z: how many steps of that each way.
    reach: vec4<f32>,
    // By the highlight's number; there is no number 0.
    each: array<Look, 256>,
}

@group(0) @binding(0) var<uniform> looks: Looks;
@group(0) @binding(1) var marks: texture_multisampled_2d<u32>;

// The number of a sample that shows no highlight, so that every other is before it.
const NONE: u32 = 256u;

// Where the samples of a pixel are, from its middle.
const SPOTS = array<vec2<f32>, 4>(
    vec2<f32>(-0.125, -0.375),
    vec2<f32>(0.375, -0.125),
    vec2<f32>(-0.375, 0.125),
    vec2<f32>(0.125, 0.375),
);

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let at = vec2<f32>(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return vec4<f32>(at, 0.0, 1.0);
}

fn shown(color: vec4<f32>, share: f32) -> vec4<f32> {
    let alpha = color.a * share;
    return vec4<f32>(color.rgb * alpha, alpha);
}

@fragment
fn fragment(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(clip.xy);
    let last = vec2<i32>(textureDimensions(marks)) - 1;
    var own: array<u32, 4>;
    var farthest = 0u;
    for (var s = 0; s < 4; s++) {
        let mark = textureLoad(marks, at, s).r;
        own[s] = select(mark, NONE, mark == 0u);
        farthest = max(farthest, own[s]);
    }

    // The nearest of the highlights before this one, or before none, and how much of
    // this pixel its outline reaches over. Numbers count from the front.
    var outer = NONE;
    var cover = 0.0;
    let steps = i32(looks.reach.z);
    var spots = SPOTS;
    for (var y = -steps; y <= steps; y++) {
        for (var x = -steps; x <= steps; x++) {
            // Another sample of each pixel in turn, along a row and down a column, so an
            // edge is found between pixels.
            let s = (x + y) & 3;
            let off = vec2<f32>(f32(x), f32(y)) * looks.reach.y;
            let reached = clamp(looks.reach.x + 0.5 - length(off + spots[s]), 0.0, 1.0);
            if reached <= 0.0 {
                continue;
            }
            let there = clamp(at + vec2<i32>(off), vec2<i32>(0), last);
            let mark = textureLoad(marks, there, s).r;
            if mark == 0u || mark >= farthest {
                continue;
            }
            if reached > cover + 0.001 || (reached > cover - 0.001 && mark < outer) {
                outer = mark;
                cover = max(cover, reached);
            }
        }
    }

    var out = vec4<f32>(0.0);
    for (var s = 0; s < 4; s++) {
        var color = vec4<f32>(0.0);
        if own[s] != NONE {
            color = shown(looks.each[own[s]].fill, 1.0);
        }
        if outer < own[s] {
            let line = shown(looks.each[outer].outline, cover);
            color = line + color * (1.0 - line.a);
        }
        out += color * 0.25;
    }
    return out;
}
