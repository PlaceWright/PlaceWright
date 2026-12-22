// Blocks and the images on their faces.
//
// A mesh that fills the unit cube, drawn once for each instance: the cube itself, or
// another shape. A block uses all of it under a white image; a surface uses one face
// under its own image. Both place their corners with the same arithmetic, so a surface
// lies at exactly the depth of its block.
//
// `globals.wgsl`, `material.wgsl`, `lit.wgsl` and `shade.wgsl` are put before this file.

@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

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
    // x: the radius the block's edges are rounded with, in studs.
    @location(10) round: vec4<f32>,
}

@vertex
fn vertex(in: VertexIn, instance: InstanceIn) -> VertexOut {
    // A corner of a rounded block is pulled in by the radius and pushed back out the
    // way its surface points, which leaves every other mesh as it is.
    let local = in.corner * vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w)
        + instance.round.x * (in.normal - 2.0 * in.corner);
    let world = instance.position.xyz
        + instance.axis_x.xyz * local.x
        + instance.axis_y.xyz * local.y
        + instance.axis_z.xyz * local.z;
    // Stretching a round shape tips its surface towards the axes it is shorter along.
    // A rounded block is not stretched: its rounding is the same along every axis.
    var tipped = in.normal / vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w);
    if instance.round.x > 0.0 {
        tipped = in.normal;
    }
    let normal = normalize(instance.axis_x.xyz * tipped.x
        + instance.axis_y.xyz * tipped.y
        + instance.axis_z.xyz * tipped.z);

    var out: VertexOut;
    out.clip = globals.view_projection * vec4<f32>(world, 1.0);
    out.color = instance.color;
    out.uv = vec2<f32>(
        dot(instance.uv_u.xyz, local) + instance.uv_u.w,
        dot(instance.uv_v.xyz, local) + instance.uv_v.w,
    );
    out.world = world;
    out.normal = normal;
    out.sky = sky_light(normal);
    out.under = instance.under;
    let packed = u32(instance.position.w + 0.5);
    let kind = packed & 63u;
    // The face is the one the surface is turned to most.
    let turned = abs(in.normal);
    var face = 0u;
    var along = in.normal.x;
    if turned.y >= turned.x && turned.y >= turned.z {
        face = 1u;
        along = in.normal.y;
    } else if turned.z >= turned.x {
        face = 2u;
        along = in.normal.z;
    }
    if along < 0.0 {
        face += 3u;
    }
    out.local = vec4<f32>(local, f32(kind == M_PLASTIC));
    out.look = vec3<u32>(kind, (packed >> (6u + 3u * face)) & 7u, face);
    out.half_size = 0.5 * vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w);
    out.axis_x = instance.axis_x.xyz;
    out.axis_y = instance.axis_y.xyz;
    out.axis_z = instance.axis_z.xyz;
    return out;
}

@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    let kind = in.look.x;
    let shine = shine(kind);
    // The face as it lies, for shadows, and as its relief tips it, for light.
    let flat_normal = normalize(in.normal);
    let made = made(in, flat_normal, shine.fine);
    let normal = made.normal;
    let tint = made.tint * shine.tint;

    let texel = textureSample(image, image_sampler, in.uv);
    var albedo = texel.rgb * in.color.rgb;
    var alpha = texel.a * in.color.a;
    if in.under.a > 0.5 {
        // An image on a solid block is mixed into the block's colour as a painter
        // would mix them, by the numbers a script writes, and the mix is then lit.
        albedo = decode_srgb(mix(encode_srgb(in.under.rgb * tint), encode_srgb(albedo), alpha));
        alpha = step(0.001, alpha);
    } else {
        albedo *= tint;
    }

    var stuff: Stuff;
    stuff.kind = kind;
    stuff.flat_normal = flat_normal;
    stuff.normal = normal;
    stuff.albedo = albedo;
    stuff.alpha = alpha;
    stuff.glow = in.color.rgb * (made.glow * NEON_LIGHT);
    stuff.rough = select(shine.rough, globals.surface.w, shine.rough < 0.0);
    stuff.mirror = shine.mirror;
    stuff.metal = shine.metal;
    stuff.blur = 0.0;
    stuff.seen = max(dot(normal, normalize(globals.eye.xyz - in.world)), 0.0001);
    return lit(in, stuff);
}
