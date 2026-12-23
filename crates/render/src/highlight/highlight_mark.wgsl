// Which highlight each sample of the picture shows, if any: every highlighted block and
// custom mesh is drawn again, as its highlight's number.
//
// `globals.wgsl` is put before this file, with `NEAR`, `FAR`, `ON_TOP` and
// `model_painter::shader_constants`.

@group(1) @binding(0) var color_map: texture_2d<f32>;
@group(1) @binding(4) var map_sampler: sampler;
// The depth of what is solid in the picture.
@group(2) @binding(0) var scene_depth: texture_depth_multisampled_2d;

struct Marked {
    @builtin(position) clip: vec4<f32>,
    // How far along the look it is.
    @location(0) @interpolate(perspective, sample) away: f32,
    @location(1) uv: vec2<f32>,
    // x: the highlight's number, and `ON_TOP` if it shows through what is before it.
    // y: 1 if the mesh's colour image cuts it out.
    @location(2) @interpolate(flat) mark: vec2<u32>,
}

fn marked(world: vec3<f32>, mark: u32) -> Marked {
    var out: Marked;
    out.clip = globals.view_projection * vec4<f32>(world, 1.0);
    out.away = out.clip.w;
    // What shows through everything has the nearer half of the depths to itself, so it
    // shows through the other highlighted things too.
    out.clip.z *= 0.5;
    if (mark & ON_TOP) != 0u {
        out.clip.z += 0.5 * out.clip.w;
    }
    out.mark = vec2<u32>(mark, 0u);
    return out;
}

struct BlockIn {
    @location(0) corner: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // As `block.wgsl` has them.
    @location(2) axis_x: vec4<f32>,
    @location(3) axis_y: vec4<f32>,
    @location(4) axis_z: vec4<f32>,
    @location(5) position: vec4<f32>,
    // x: the radius the block's edges are rounded with, in studs. y: the mark.
    @location(10) round: vec4<f32>,
}

@vertex
fn block(in: BlockIn) -> Marked {
    let local = in.corner * vec3<f32>(in.axis_x.w, in.axis_y.w, in.axis_z.w)
        + in.round.x * (in.normal - 2.0 * in.corner);
    let world = in.position.xyz
        + in.axis_x.xyz * local.x
        + in.axis_y.xyz * local.y
        + in.axis_z.xyz * local.z;
    return marked(world, u32(in.round.y + 0.5));
}

struct ModelIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // As `model.wgsl` has them.
    @location(5) axis_x: vec4<f32>,
    @location(6) axis_y: vec4<f32>,
    @location(7) axis_z: vec4<f32>,
    @location(8) place: vec4<f32>,
    // w: the mark.
    @location(10) tint: vec4<f32>,
}

@vertex
fn model(in: ModelIn) -> Marked {
    let world = in.place.xyz
        + in.axis_x.xyz * (in.position.x * in.axis_x.w)
        + in.axis_y.xyz * (in.position.y * in.axis_y.w)
        + in.axis_z.xyz * (in.position.z * in.axis_z.w);
    var out = marked(world, u32(in.tint.w + 0.5));
    out.uv = in.uv;
    let look = u32(in.place.w + 0.5);
    // An alpha mode of 1 is `Transparency`.
    if (look & HAS_COLOR) != 0u && (look / ALPHA_MODE) == 1u {
        out.mark.y = 1u;
    }
    return out;
}

// Whether something solid stands before the point at this sample. A little is allowed
// for, since the thing itself is among what is solid.
fn hidden(in: Marked, sample: u32) -> bool {
    let slant = fwidth(in.away);
    if (in.mark.x & ON_TOP) != 0u {
        return false;
    }
    let stored = textureLoad(scene_depth, vec2<i32>(in.clip.xy), i32(sample));
    let solid = NEAR * FAR / ((FAR - NEAR) * stored + NEAR);
    return solid < in.away - (0.02 + 0.001 * in.away + min(slant, 0.5));
}

@fragment
fn fragment_block(in: Marked, @builtin(sample_index) sample: u32) -> @location(0) u32 {
    if hidden(in, sample) {
        discard;
    }
    return in.mark.x & 255u;
}

@fragment
fn fragment_model(in: Marked, @builtin(sample_index) sample: u32) -> @location(0) u32 {
    let alpha = textureSample(color_map, map_sampler, in.uv).a;
    if hidden(in, sample) || (in.mark.y == 1u && alpha < 0.5) {
        discard;
    }
    return in.mark.x & 255u;
}
