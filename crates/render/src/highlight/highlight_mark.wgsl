// Which highlight each sample of the picture shows, if any: every highlighted block and
// custom mesh is drawn again, as its highlight's number.
//
// `globals.wgsl`, `bend.wgsl`, `block_place.wgsl` and `model_place.wgsl` are put before this file, with
// `NEAR`, `FAR`, `ON_TOP` and `model_plan::shader_constants`.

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

@vertex
fn block(in: VertexIn, instance: InstanceIn) -> Marked {
    let world = block_world(block_local(in, instance), instance);
    return marked(world, u32(instance.round.y + 0.5));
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
    @location(14) more: vec4<f32>,
}

@vertex
fn model(in: ModelIn, @builtin(vertex_index) corner: u32) -> Marked {
    let none = vec3<f32>(0.0);
    let at = bent(in.position, none, none, corner, in.more.y).position;
    let world = model_world(at, in.axis_x, in.axis_y, in.axis_z, in.place);
    var out = marked(world, u32(in.tint.w + 0.5));
    out.uv = in.uv;
    let look = u32(in.place.w + 0.5);
    // An alpha mode of 1 is `Transparency`.
    if (look & HAS_COLOR) != 0u && ((look / ALPHA_MODE) & 3u) == 1u {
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
