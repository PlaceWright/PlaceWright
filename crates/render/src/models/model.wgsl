// Custom meshes, each drawn once for each part that shows it, and once more for each
// image on a face of the part, with up to five images: its colour, the way its surface
// is tipped, how rough it is, how far it is metal and how far it gives off light.
//
// `globals.wgsl`, `sky_images.wgsl`, `material.wgsl`, `lit.wgsl`, `shade.wgsl`,
// `bend.wgsl` and `model_place.wgsl` are put before this file.

@group(1) @binding(0) var color_map: texture_2d<f32>;
@group(1) @binding(1) var normal_map: texture_2d<f32>;
@group(1) @binding(2) var rough_map: texture_2d<f32>;
@group(1) @binding(3) var metal_map: texture_2d<f32>;
@group(1) @binding(4) var map_sampler: sampler;
@group(1) @binding(5) var glow_map: texture_2d<f32>;

struct ModelIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec4<f32>,
    // xyz: the way the images run across the surface. w: which side of that their up is.
    @location(3) tangent: vec4<f32>,
    @location(4) color: vec4<f32>,
}

struct ModelInstance {
    // The part's X, Y and Z axes in the world; w is what the mesh is stretched by along
    // that axis.
    @location(5) axis_x: vec4<f32>,
    @location(6) axis_y: vec4<f32>,
    @location(7) axis_z: vec4<f32>,
    // w: the part's material and the `HAS` flags, as `model_painter.rs` packs them.
    @location(8) position: vec4<f32>,
    // The part's linear colour, and how visible it is.
    @location(9) color: vec4<f32>,
    // rgb: what the colour image is multiplied by, linear.
    @location(10) tint: vec4<f32>,
    // Where the images lie, as `LAY` says. `LAY_FACE`: coordinates from a point in
    // studs along the part's axes. `LAY_TILED`: the first of `lay_u` is the width of a
    // copy, in studs.
    @location(11) lay_u: vec4<f32>,
    @location(12) lay_v: vec4<f32>,
    // rgb: the light the glow image is a share of. w: how much of the sky is mirrored.
    @location(13) glow: vec4<f32>,
    // x: for `LAY_FACE`, the face. y: as `bent` takes it. z: for an image mixed into
    // the part's colour, how visible it is.
    @location(14) more: vec4<f32>,
}

// What goes from a corner to the pixels. A device that draws in tiles writes all of it out for
// every corner and reads it back, so what is alike all over a triangle is packed in few bits,
// and `shown` unpacks it.
struct ModelOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) local: vec3<f32>,
    @location(5) shade: vec3<f32>,
    // The colour, then the tint, in halves.
    @location(6) @interpolate(flat) colors: vec4<u32>,
    // The X and Y axes, and the look, with `ON_FACE` and `LEFT_HANDED`.
    @location(7) @interpolate(flat) axes: vec4<u32>,
    // The glow in halves, and the width of a copy.
    @location(8) @interpolate(flat) glow: vec3<u32>,
}

// What a pixel is told of a mesh.
struct Shown {
    clip: vec4<f32>,
    world: vec3<f32>,
    uv: vec2<f32>,
    normal: vec3<f32>,
    // The way the images run across in the world. w: which side of that their up is.
    tangent: vec4<f32>,
    // The point in studs along the part's own axes.
    local: vec3<f32>,
    shade: vec3<f32>,
    color: vec4<f32>,
    // w: how visible an image mixed into the part's colour is.
    tint: vec4<f32>,
    axis_x: vec3<f32>,
    axis_y: vec3<f32>,
    axis_z: vec3<f32>,
    look: u32,
    // The face an image lies on.
    face: u32,
    // How wide a copy of a repeated image is, in studs.
    copy: f32,
    glow: vec4<f32>,
}

// Beside the look, whose bits end below these: what the number of the face an image lies on is
// multiplied by, and whether the Z axis is the other way from where the X and Y axes have it.
const ON_FACE: u32 = 16777216u;
const LEFT_HANDED: u32 = 134217728u;

fn halves(told: vec4<f32>) -> vec2<u32> {
    let most = vec4<f32>(65504.0);
    let held = clamp(told, -most, most);
    return vec2<u32>(pack2x16float(held.xy), pack2x16float(held.zw));
}

fn from_halves(told: vec2<u32>) -> vec4<f32> {
    return vec4<f32>(unpack2x16float(told.x), unpack2x16float(told.y));
}

fn shown(in: ModelOut) -> Shown {
    var out: Shown;
    out.clip = in.clip;
    out.world = in.world;
    out.uv = in.uv;
    out.normal = in.normal;
    out.tangent = in.tangent;
    out.local = in.local;
    out.shade = in.shade;
    out.color = from_halves(in.colors.xy);
    out.tint = from_halves(in.colors.zw);
    let second = unpack2x16snorm(in.axes.y);
    out.axis_x = vec3<f32>(unpack2x16snorm(in.axes.x), second.x);
    out.axis_y = vec3<f32>(second.y, unpack2x16snorm(in.axes.z));
    out.axis_z = cross(out.axis_x, out.axis_y) * select(1.0, -1.0, (in.axes.w & LEFT_HANDED) != 0u);
    out.look = in.axes.w;
    out.face = (in.axes.w / ON_FACE) & 7u;
    out.glow = from_halves(in.glow.xy);
    out.copy = bitcast<f32>(in.glow.z);
    return out;
}

@vertex
fn vertex(in: ModelIn, instance: ModelInstance, @builtin(vertex_index) corner: u32) -> ModelOut {
    let placed = bent(in.position, in.normal.xyz, in.tangent.xyz, corner, instance.more.y);
    let stretch = vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w);
    let axes = mat3x3<f32>(instance.axis_x.xyz, instance.axis_y.xyz, instance.axis_z.xyz);
    let local = model_local(placed.position, instance.axis_x, instance.axis_y, instance.axis_z);
    let world = model_world(
        placed.position,
        instance.axis_x,
        instance.axis_y,
        instance.axis_z,
        instance.position,
    );
    var out: ModelOut;
    out.clip = clip_from_eye(model_world(
        placed.position,
        instance.axis_x,
        instance.axis_y,
        instance.axis_z,
        vec4<f32>(instance.position.xyz - globals.eye.xyz, 0.0),
    ));
    out.world = world;
    out.uv = in.uv;
    out.normal = normalize(axes * (placed.normal / stretch));
    out.tangent = vec4<f32>(axes * (placed.tangent * stretch), in.tangent.w);
    out.local = local;
    out.shade = in.color.rgb;
    out.colors = vec4<u32>(halves(instance.color), halves(vec4<f32>(instance.tint.rgb, instance.more.z)));
    var look = u32(instance.position.w + 0.5);
    let face = u32(instance.more.x + 0.5);
    if ((look / LAY) & 3u) == LAY_FACE {
        // An image on a face lies straight over it, so its corners say where all of it is.
        out.uv = vec2<f32>(
            dot(instance.lay_u.xyz, local) + instance.lay_u.w,
            dot(instance.lay_v.xyz, local) + instance.lay_v.w,
        );
        let right = axes * instance.lay_u.xyz;
        let up = -(axes * instance.lay_v.xyz);
        let side = dot(cross(axes * face_out(face), right), up);
        out.tangent = vec4<f32>(right, select(-1.0, 1.0, side >= 0.0));
        look += face * ON_FACE;
    }
    if determinant(axes) < 0.0 {
        look += LEFT_HANDED;
    }
    out.axes = vec4<u32>(
        pack2x16snorm(axes[0].xy),
        pack2x16snorm(vec2<f32>(axes[0].z, axes[1].x)),
        pack2x16snorm(axes[1].yz),
        look,
    );
    out.glow = vec3<u32>(halves(instance.glow), bitcast<u32>(instance.lay_u.x));
    return out;
}

// Where the images lie at a point of a mesh.
struct Laid {
    uv: vec2<f32>,
    // How the coordinates change from a pixel to the next across and down.
    across: vec2<f32>,
    down: vec2<f32>,
    // Whether they are read by those, since the face changes between neighbours.
    stepped: bool,
    // For copies that show no repeat: which two are mixed, and how far.
    mixed: vec3<f32>,
    // The way the images run in the world. w: which side of that their up is.
    right: vec4<f32>,
}

// The face of the part's box a point's surface is turned to most.
fn face_towards(normal: vec3<f32>, in: Shown) -> u32 {
    let along = vec3<f32>(dot(normal, in.axis_x), dot(normal, in.axis_y), dot(normal, in.axis_z));
    let turned = abs(along);
    var face = 0u;
    var way = along.x;
    if turned.y >= turned.x && turned.y >= turned.z {
        face = 1u;
        way = along.y;
    } else if turned.z >= turned.x {
        face = 2u;
        way = along.z;
    }
    if way < 0.0 {
        face += 3u;
    }
    return face;
}

fn in_world(in: Shown, local: vec3<f32>) -> vec3<f32> {
    return in.axis_x * local.x + in.axis_y * local.y + in.axis_z * local.z;
}

fn laid(in: Shown) -> Laid {
    var out: Laid;
    out.uv = in.uv;
    out.right = in.tangent;
    let across = dpdx(in.local);
    let down = dpdy(in.local);
    let uv_across = dpdx(in.uv);
    let uv_down = dpdy(in.uv);
    out.across = uv_across;
    out.down = uv_down;
    let lay = (in.look / LAY) & 3u;
    if lay == LAY_TILED {
        let face = face_towards(in.normal, in);
        let u = face_across(face) / in.copy;
        let v = -face_up(face) / in.copy;
        out.uv = vec2<f32>(dot(u, in.local), dot(v, in.local));
        out.across = vec2<f32>(dot(u, across), dot(v, across));
        out.down = vec2<f32>(dot(u, down), dot(v, down));
        out.stepped = true;
        out.right = vec4<f32>(in_world(in, u), 1.0);
        if (in.look & ORGANIC) != 0u {
            let which = smooth_value(vec3<f32>(out.uv * 0.7, f32(face) * 9.0)) * 8.0;
            out.mixed = vec3<f32>(floor(which), floor(which) + 1.0, smoothstep(0.2, 0.8, fract(which)));
        }
    }
    if (in.look & PIXELATED) != 0u {
        // Each place reads the middle of its pixel, but for the width of one of the
        // picture's own at a pixel's edge.
        let size = vec2<f32>(textureDimensions(color_map));
        let at = out.uv * size;
        let wide = max(max(abs(out.across), abs(out.down)) * size, vec2<f32>(0.0001));
        let near = floor(at + 0.5);
        if max(wide.x, wide.y) < 1.0 {
            out.uv = (near + clamp((at - near) / wide, vec2<f32>(-0.5), vec2<f32>(0.5))) / size;
            out.stepped = true;
        }
    }
    return out;
}

fn image_at(image: texture_2d<f32>, at: Laid) -> vec4<f32> {
    if at.mixed.y > 0.0 {
        let a = at.uv + fract(at.mixed.x * vec2<f32>(0.379, 0.617));
        let b = at.uv + fract(at.mixed.y * vec2<f32>(0.379, 0.617));
        return mix(
            textureSampleGrad(image, map_sampler, a, at.across, at.down),
            textureSampleGrad(image, map_sampler, b, at.across, at.down),
            at.mixed.z,
        );
    }
    if at.stepped {
        return textureSampleGrad(image, map_sampler, at.uv, at.across, at.down);
    }
    return textureSample(image, map_sampler, at.uv);
}

// Whether an image on a face of the part does not reach a point: it lies on what is
// turned towards the face at all.
fn off_face(in: Shown) -> bool {
    return ((in.look / LAY) & 3u) == LAY_FACE
        && dot(in.normal, in_world(in, face_out(in.face))) < 0.01;
}

fn face_out(face: u32) -> vec3<f32> {
    let way = select(1.0, -1.0, face >= 3u);
    switch face % 3u {
        case 0u { return vec3<f32>(way, 0.0, 0.0); }
        case 1u { return vec3<f32>(0.0, way, 0.0); }
        default { return vec3<f32>(0.0, 0.0, way); }
    }
}

// How much of plastic's share of the sky a smooth face with a roughness image mirrors.
const SMOOTH_MIRROR: f32 = 1.7;

fn has(look: u32, flag: u32) -> bool {
    return (look & flag) != 0u;
}

// What is drawn at a point of a mesh; `alpha` is its colour image's, or with `cut`
// what is left of it once it is cut out.
fn drawn(in: Shown, front: bool, at: Laid, texel: vec4<f32>, cut: bool, cut_alpha: f32) -> vec4<f32> {
    let to_eye = normalize(way_to_eye(in.world));
    var normal = normalize(in.normal);
    if !front {
        // The back of a face looks the other way, so what of its normal points out of
        // its front is turned round. Leaves are often given normals of their own, as of
        // the ground under them, which lie in the face and stay.
        var out_of = normalize(cross(dpdx(in.world), dpdy(in.world)));
        out_of *= -sign(dot(out_of, to_eye));
        normal = normalize(normal - 2.0 * max(dot(normal, out_of), 0.0) * out_of);
    }

    var own = in.color.rgb;
    var shade = in.shade;
    if has(in.look, PAINTED) {
        own *= decode_srgb(shade);
    }
    if has(in.look, PAINTED | UNSHADED) {
        shade = vec3<f32>(1.0);
    }
    let kind = in.look & 63u;
    let shine = shine(kind);
    var stuff: Stuff;
    stuff.kind = kind;
    stuff.flat_normal = normal;
    stuff.glow = vec3<f32>(0.0);
    stuff.alpha = in.color.a;
    stuff.rough = select(shine.rough, globals.surface.w, shine.rough < 0.0);
    stuff.mirror = shine.mirror;
    stuff.metal = shine.metal;
    stuff.blur = 0.0;
    stuff.field = 0.0;

    // What the shared shading is told of a point: as of a block's face, the one the
    // surface is turned to most.
    var point: VertexOut;
    point.clip = in.clip;
    point.color = in.color;
    point.uv = in.uv;
    point.world = in.world;
    point.normal = normal;
    point.sky = sky_light(normal);
    point.under = vec4<f32>(0.0);
    point.local = vec4<f32>(in.local, f32(kind == M_PLASTIC));
    point.axis_x = in.axis_x;
    point.axis_y = in.axis_y;
    point.axis_z = in.axis_z;
    point.half_size = vec4<f32>(0.0, 0.0, 0.0, in.glow.w);

    // What the image of a material takes its colour from: the part, or, of a union of parts
    // of several colours, the one this face came from.
    let painted = has(in.look, PAINTED) && ((in.look / LAY) & 3u) == LAY_TILED;
    let tint = select(in.tint.rgb, own, painted);
    var under = own;
    // Only what the patterned shader draws has one.
    if PATTERNED && has(in.look, HAS_PATTERN) {
        point.look = vec3<u32>(kind, F_SMOOTH, face_towards(normal, in));
        let made = made(point, normal, shine.fine);
        normal = made.normal;
        under = own * made.tint * shine.tint;
        stuff.glow = own * (made.glow * neon_light());
    }
    if !has(in.look, HAS_COLOR) {
        stuff.albedo = under;
    } else if kind == M_FORCEFIELD {
        // The lighter the image, the more of the field shows.
        stuff.albedo = own;
        stuff.field = dot(encode_srgb(texel.rgb * in.tint.rgb), vec3<f32>(0.2126, 0.7152, 0.0722)) * texel.a;
    } else {
        switch (in.look / ALPHA_MODE) & 3u {
            // The image lies over the part's colour, mixed as a painter would.
            case 0u {
                let over = texel.a * in.tint.w;
                stuff.albedo = decode_srgb(mix(encode_srgb(under), encode_srgb(texel.rgb * in.tint.rgb), over));
                if ((in.look / LAY) & 3u) == LAY_FACE {
                    stuff.alpha *= step(0.001, over);
                }
            }
            // Its alpha is how much is there to see.
            case 1u {
                stuff.albedo = texel.rgb * tint;
                stuff.alpha *= texel.a;
            }
            // Its alpha is how much of the tint it takes.
            case 2u {
                stuff.albedo = texel.rgb * mix(vec3<f32>(1.0), tint, texel.a);
            }
            default {
                stuff.albedo = texel.rgb * tint;
            }
        }
    }
    if cut {
        stuff.alpha = cut_alpha;
    }
    stuff.albedo *= shade;

    if has(in.look, HAS_NORMAL) {
        let tip = image_at(normal_map, at).rg * 2.0 - 1.0;
        let across = at.right.xyz - normal * dot(at.right.xyz, normal);
        let long = length(across);
        if long > 0.0001 {
            let right = across / long;
            let up = cross(normal, right) * at.right.w;
            normal = normalize(right * tip.x + up * tip.y
                + normal * sqrt(max(1.0 - dot(tip, tip), 0.0)));
        }
    }
    if has(in.look, HAS_ROUGH) {
        let rough = image_at(rough_map, at).r;
        stuff.rough = max(rough * rough, 0.03);
        stuff.mirror = SMOOTH_MIRROR * (1.0 - stuff.rough);
        stuff.blur = smoothstep(SHARP_METAL, 1.0, stuff.rough);
    }
    if has(in.look, HAS_METAL) {
        // Metal shows by what it mirrors: with no mirrored light it is not metal.
        stuff.metal = image_at(metal_map, at).r * globals.detail_more.w;
    }
    if has(in.look, HAS_GLOW) {
        stuff.glow += stuff.albedo * in.glow.rgb * image_at(glow_map, at).r;
    }
    stuff.normal = normal;
    // A normal turned from the eye, as leaves' are, is no glancing view.
    stuff.seen = max(abs(dot(normal, to_eye)), 0.0001);
    return lit(point, stuff);
}

@fragment
fn fragment(from_corners: ModelOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let in = shown(from_corners);
    let at = laid(in);
    let texel = image_at(color_map, at);
    if off_face(in) {
        discard;
    }
    return drawn(in, front, at, texel, false, 1.0);
}

// What is solid all over, which no image on a face is. It never discards: a device that
// draws in tiles leaves out what something nearer hides only where no shader may.
@fragment
fn fragment_solid(from_corners: ModelOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let in = shown(from_corners);
    let at = laid(in);
    return drawn(in, front, at, image_at(color_map, at), false, 1.0);
}

// How much of a pixel is left of what the colour image cuts out: what its alpha is over a
// half of, its edge as wide as a pixel.
fn left_of(alpha: f32) -> f32 {
    return clamp((alpha - 0.5) / max(fwidth(alpha), 0.0001) + 0.5, 0.0, 1.0);
}

@fragment
fn fragment_cut(from_corners: ModelOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let in = shown(from_corners);
    let at = laid(in);
    let texel = image_at(color_map, at);
    let left = left_of(texel.a);
    if left <= 0.0 {
        discard;
    }
    return drawn(in, front, at, texel, true, left);
}

// The depth alone of what is cut out: the samples its edge covers are chosen here, and
// `fragment_left` lights those of them that nothing nearer took.
@fragment
fn depth_cut(from_corners: ModelOut) -> @location(0) vec4<f32> {
    let in = shown(from_corners);
    let left = left_of(image_at(color_map, laid(in)).a);
    if left <= 0.0 {
        discard;
    }
    return vec4<f32>(0.0, 0.0, 0.0, left);
}

@fragment
fn fragment_left(from_corners: ModelOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let in = shown(from_corners);
    let at = laid(in);
    let texel = image_at(color_map, at);
    return drawn(in, front, at, texel, true, left_of(texel.a));
}
