// Custom meshes, each drawn once for each part that shows it, with up to four images:
// its colour, the way its surface is tipped, how rough it is and how far it is metal.
//
// `globals.wgsl`, `material.wgsl`, `lit.wgsl`, `shade.wgsl` and `model_place.wgsl` are
// put before this file.

@group(1) @binding(0) var color_map: texture_2d<f32>;
@group(1) @binding(1) var normal_map: texture_2d<f32>;
@group(1) @binding(2) var rough_map: texture_2d<f32>;
@group(1) @binding(3) var metal_map: texture_2d<f32>;
@group(1) @binding(4) var map_sampler: sampler;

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
}

struct ModelOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) tangent: vec4<f32>,
    // The point in studs along the part's own axes.
    @location(4) local: vec3<f32>,
    @location(5) shade: vec4<f32>,
    @location(6) @interpolate(flat) color: vec4<f32>,
    @location(7) @interpolate(flat) tint: vec3<f32>,
    @location(8) @interpolate(flat) axis_x: vec3<f32>,
    @location(9) @interpolate(flat) axis_y: vec3<f32>,
    @location(10) @interpolate(flat) axis_z: vec3<f32>,
    @location(11) @interpolate(flat) look: u32,
}

@vertex
fn vertex(in: ModelIn, instance: ModelInstance) -> ModelOut {
    let stretch = vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w);
    let local = model_local(in.position, instance.axis_x, instance.axis_y, instance.axis_z);
    let world = model_world(
        in.position,
        instance.axis_x,
        instance.axis_y,
        instance.axis_z,
        instance.position,
    );
    let tipped = in.normal.xyz / stretch;
    let along = in.tangent.xyz * stretch;
    var out: ModelOut;
    out.clip = globals.view_projection * vec4<f32>(world, 1.0);
    out.world = world;
    out.uv = in.uv;
    out.normal = normalize(instance.axis_x.xyz * tipped.x
        + instance.axis_y.xyz * tipped.y
        + instance.axis_z.xyz * tipped.z);
    out.tangent = vec4<f32>(
        instance.axis_x.xyz * along.x + instance.axis_y.xyz * along.y + instance.axis_z.xyz * along.z,
        in.tangent.w,
    );
    out.local = local;
    out.shade = in.color;
    out.color = instance.color;
    out.tint = instance.tint.rgb;
    out.axis_x = instance.axis_x.xyz;
    out.axis_y = instance.axis_y.xyz;
    out.axis_z = instance.axis_z.xyz;
    out.look = u32(instance.position.w + 0.5);
    return out;
}

// How much of plastic's share of the sky a smooth face with a roughness image mirrors.
const SMOOTH_MIRROR: f32 = 1.7;

// How rough metal may be and still mirror sharply.
const SHARP_METAL: f32 = 0.1;

fn has(look: u32, flag: u32) -> bool {
    return (look & flag) != 0u;
}

// What is drawn at a point of a mesh; `alpha` is its colour image's, or with `cut`
// what is left of it once it is cut out.
fn drawn(in: ModelOut, front: bool, texel: vec4<f32>, cut: bool, cut_alpha: f32) -> vec4<f32> {
    let to_eye = normalize(globals.eye.xyz - in.world);
    var normal = normalize(in.normal);
    if !front {
        // The back of a face looks the other way, so what of its normal points out of
        // its front is turned round. Leaves are often given normals of their own, as of
        // the ground under them, which lie in the face and stay.
        var out_of = normalize(cross(dpdx(in.world), dpdy(in.world)));
        out_of *= -sign(dot(out_of, to_eye));
        normal = normalize(normal - 2.0 * max(dot(normal, out_of), 0.0) * out_of);
    }

    let own = in.color.rgb;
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
    point.half_size = vec3<f32>(0.0);

    if !has(in.look, HAS_COLOR) {
        stuff.albedo = own;
        if has(in.look, HAS_PATTERN) {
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
            point.look = vec3<u32>(kind, F_SMOOTH, face);
            let made = made(point, normal, shine.fine);
            normal = made.normal;
            stuff.albedo = own * made.tint * shine.tint;
            stuff.glow = own * (made.glow * NEON_LIGHT);
        }
    } else {
        switch (in.look / ALPHA_MODE) & 3u {
            // The image lies over the part's colour, mixed as a painter would.
            case 0u {
                stuff.albedo = decode_srgb(mix(encode_srgb(own), encode_srgb(texel.rgb * in.tint), texel.a));
            }
            // Its alpha is how much is there to see.
            case 1u {
                stuff.albedo = texel.rgb * in.tint;
                stuff.alpha *= texel.a;
            }
            // Its alpha is how much of the tint it takes.
            case 2u {
                stuff.albedo = texel.rgb * mix(vec3<f32>(1.0), in.tint, texel.a);
            }
            default {
                stuff.albedo = texel.rgb * in.tint;
            }
        }
    }
    if cut {
        stuff.alpha = cut_alpha;
    }
    stuff.albedo *= in.shade.rgb;

    if has(in.look, HAS_NORMAL) {
        let tip = textureSample(normal_map, map_sampler, in.uv).rg * 2.0 - 1.0;
        let across = in.tangent.xyz - normal * dot(in.tangent.xyz, normal);
        let long = length(across);
        if long > 0.0001 {
            let right = across / long;
            let up = cross(normal, right) * in.tangent.w;
            normal = normalize(right * tip.x + up * tip.y
                + normal * sqrt(max(1.0 - dot(tip, tip), 0.0)));
        }
    }
    if has(in.look, HAS_ROUGH) {
        let rough = textureSample(rough_map, map_sampler, in.uv).r;
        stuff.rough = max(rough * rough, 0.03);
        stuff.mirror = SMOOTH_MIRROR * (1.0 - stuff.rough);
        stuff.blur = smoothstep(SHARP_METAL, 1.0, stuff.rough);
    }
    if has(in.look, HAS_METAL) {
        // Metal shows by what it mirrors: with no mirrored light it is not metal.
        stuff.metal = textureSample(metal_map, map_sampler, in.uv).r * globals.detail_more.w;
    }
    stuff.normal = normal;
    // A normal turned from the eye, as leaves' are, is no glancing view.
    stuff.seen = max(abs(dot(normal, to_eye)), 0.0001);
    return lit(point, stuff);
}

@fragment
fn fragment(in: ModelOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return drawn(in, front, textureSample(color_map, map_sampler, in.uv), false, 1.0);
}

// Only what the colour image's alpha is over a half of, its edge as wide as a pixel.
@fragment
fn fragment_cut(in: ModelOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(color_map, map_sampler, in.uv);
    let left = clamp((texel.a - 0.5) / max(fwidth(texel.a), 0.0001) + 0.5, 0.0, 1.0);
    if left <= 0.0 {
        discard;
    }
    return drawn(in, front, texel, true, left);
}
