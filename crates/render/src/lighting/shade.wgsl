// How a face of a block or of a custom mesh is lit, once what it is made of is worked
// out.
//
// `globals.wgsl`, `sky_images.wgsl`, `material.wgsl`, `lit.wgsl` and `local_lights.wgsl`
// are put before this file.

struct VertexOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) world: vec3<f32>,
    @location(3) normal: vec3<f32>,
    // The sky's light on this face.
    @location(4) sky: vec3<f32>,
    @location(5) under: vec4<f32>,
    // xyz: the point in studs along the block's own axes. w: 1 if the block is
    // plastic, which has a grain.
    @location(6) local: vec4<f32>,
    // The block's axes in the world.
    @location(7) @interpolate(flat) axis_x: vec3<f32>,
    @location(8) @interpolate(flat) axis_y: vec3<f32>,
    @location(9) @interpolate(flat) axis_z: vec3<f32>,
    // x: the block's material. y: the finish of this face. z: which face it is.
    @location(10) @interpolate(flat) look: vec3<u32>,
    // xyz: half the block's length along each of its axes, in studs. w: how much of the
    // sky's images it mirrors.
    @location(11) @interpolate(flat) half_size: vec4<f32>,
}

// How high plastic's grain stands at a point, in studs along the block's axes: small
// bumps with smaller ones on them.
fn grain_height(at: vec3<f32>) -> f32 {
    return smooth_value(at * GRAIN_PER_STUD)
        + 0.5 * smooth_value(at * (GRAIN_PER_STUD * 2.3) + vec3<f32>(17.0, 5.0, 11.0));
}

// How many bumps of grain there are to a stud.
const GRAIN_PER_STUD: f32 = 26.0;
// How far the grain tips a face.
const GRAIN_TILT: f32 = 0.05;

// The way a face points once plastic's grain has tipped it. `local` is the point
// along the block's own axes, with how much grain the block has in w. The grain
// fades out where a pixel covers more than a bump of it.
fn grained(normal: vec3<f32>, local: vec4<f32>, axis_x: vec3<f32>, axis_y: vec3<f32>, axis_z: vec3<f32>) -> vec3<f32> {
    let pixel = max(length(dpdx(local.xyz)), length(dpdy(local.xyz))) * GRAIN_PER_STUD;
    let shown = local.w * (1.0 - smoothstep(0.35, 1.2, pixel));
    if shown <= 0.0 {
        return normal;
    }
    let step = 0.25 / GRAIN_PER_STUD;
    let here = grain_height(local.xyz);
    let slope = vec3<f32>(
        grain_height(local.xyz + vec3<f32>(step, 0.0, 0.0)) - here,
        grain_height(local.xyz + vec3<f32>(0.0, step, 0.0)) - here,
        grain_height(local.xyz + vec3<f32>(0.0, 0.0, step)) - here,
    ) / 0.25;
    let uphill = axis_x * slope.x + axis_y * slope.y + axis_z * slope.z;
    let along = uphill - normal * dot(uphill, normal);
    return normalize(normal - along * (GRAIN_TILT * shown));
}

// How bright neon is, against a face in full light.
const NEON_LIGHT: f32 = 9.0;
// How much of the sky metal mirrors, how far its colour is deepened, and how bright
// the ground it mirrors is against the sky.
const METAL_MIRROR: f32 = 1.6;
const METAL_DEPTH: f32 = 1.2;
const METAL_GROUND: f32 = 1.0;

// The share of the sky's mirrored light a face under a roof keeps.
const ROOF_MIRRORS: f32 = 0.35;

// What a face is like at one point, once its material and its finish are worked out.
struct Made {
    // The way the face points, tipped by its relief.
    normal: vec3<f32>,
    // What the block's colour is multiplied by.
    tint: vec3<f32>,
    // How much light of the block's own colour the face gives off.
    glow: f32,
}

// A face's pattern and relief. The pattern is worked out at three points a little
// apart, which gives the slope its relief tips the face by. It fades out where a
// pixel covers more than a few of its finest marks.
fn made(in: VertexOut, flat_normal: vec3<f32>, fine: f32) -> Made {
    let kind = in.look.x;
    let finish = in.look.y;
    let face = in.look.z;
    var out = Made(flat_normal, vec3<f32>(1.0), 0.0);
    if kind == M_PLASTIC {
        out.normal = grained(flat_normal, in.local, in.axis_x, in.axis_y, in.axis_z);
    }
    if fine <= 0.0 && finish == F_SMOOTH {
        return out;
    }

    let across = face_across(face);
    let up = face_up(face);
    let at = vec2<f32>(dot(in.local.xyz, across), dot(in.local.xyz, up));
    let pixel = max(length(dpdx(in.local.xyz)), length(dpdy(in.local.xyz)));
    var slope = vec2<f32>(0.0);

    // Left out of the shader the plain blocks are drawn with, which compiles in a
    // fraction of the time; it never draws a material with a pattern.
    if PATTERNED && fine > 0.0 {
        let shown = 1.0 - smoothstep(0.5, 2.5, pixel * fine);
        if shown > 0.0 {
            let salt = i32(face) * 31;
            let step = 0.3 / fine;
            // The three points are taken in a loop, not written out, so the pattern's
            // code is in the shader once: a browser's shader compiler on Windows takes
            // seconds over each copy.
            var taken: array<Pattern, 3>;
            for (var i = 0; i < 3; i++) {
                var point = at;
                if i == 1 {
                    point = at + vec2<f32>(step, 0.0);
                } else if i == 2 {
                    point = at + vec2<f32>(0.0, step);
                }
                taken[i] = pattern(kind, point, salt);
            }
            let here = taken[0];
            slope = vec2<f32>(
                taken[1].height - here.height,
                taken[2].height - here.height,
            ) * (shown / step);
            out.tint = mix(vec3<f32>(1.0), here.tint, shown);
            out.glow = here.glow * shown;
        }
    }

    if finish != F_SMOOTH {
        let shown = 1.0 - smoothstep(0.08, 0.4, pixel);
        if shown > 0.0 {
            // Studs are counted from a corner of the face: the left as it is seen from
            // outside, but the right on the top face; and the bottom.
            let half_size = vec2<f32>(dot(in.half_size.xyz, abs(across)), dot(in.half_size.xyz, abs(up)));
            var from_corner = at + half_size;
            if face == 1u {
                from_corner.x = half_size.x - at.x;
            }
            let step = 0.01;
            let here = moulded(finish, from_corner);
            var tip = vec2<f32>(
                moulded(finish, from_corner + vec2<f32>(step, 0.0)).x - here.x,
                moulded(finish, from_corner + vec2<f32>(0.0, step)).x - here.x,
            ) * (shown / step);
            if face == 1u {
                tip.x = -tip.x;
            }
            slope += tip;
            out.tint *= mix(1.0, here.y, shown);
        }
    }

    let world_across = in.axis_x * across.x + in.axis_y * across.y + in.axis_z * across.z;
    let world_up = in.axis_x * up.x + in.axis_y * up.y + in.axis_z * up.z;
    out.normal = normalize(out.normal - world_across * slope.x - world_up * slope.y);
    return out;
}

// What a point of a face is made of.
struct Stuff {
    kind: u32,
    // The way it faces as it lies, for shadows, and as its relief tips it, for light.
    flat_normal: vec3<f32>,
    normal: vec3<f32>,
    albedo: vec3<f32>,
    alpha: f32,
    // The light it gives off by itself.
    glow: vec3<f32>,
    // As `Shine` has them, the roughness worked out.
    rough: f32,
    mirror: f32,
    metal: f32,
    // How far what metal mirrors is blurred into the light round it, from 0 to 1.
    blur: f32,
    // How squarely it is seen, from just over 0 to 1.
    seen: f32,
    // For a force field, how much an image has it show wherever it is seen from.
    field: f32,
}

// The colour a point of a face shows on the target, and how visible it is.
fn lit(in: VertexOut, stuff: Stuff) -> vec4<f32> {
    let kind = stuff.kind;
    let flat_normal = stuff.flat_normal;
    let normal = stuff.normal;
    let albedo = stuff.albedo;
    var alpha = stuff.alpha;
    let to_eye = globals.eye.xyz - in.world;
    let distance = length(to_eye);
    let to_eye_unit = to_eye / distance;
    let seen = stuff.seen;
    // Haze takes a share of the light for every stud and gives back its own.
    let clear = through_haze(distance);
    let haze = haze_light(-to_eye);

    if kind == M_NEON || kind == M_FORCEFIELD {
        // Both shine by themselves and take no light. A force field shows mostly at
        // its edges, where it is seen at a glance.
        var color = albedo * NEON_LIGHT;
        if kind == M_FORCEFIELD {
            alpha *= clamp(max(0.05 + 0.7 * pow(1.0 - seen, 3.0), stuff.field), 0.0, 1.0);
        }
        color = tonemap(mix(haze, color, clear) * globals.eye.w);
        return vec4<f32>(to_target(color), alpha);
    }

    let ahead = dot(-to_eye, globals.eye_look.xyz);
    let towards_light = globals.towards_light.xyz;
    let facing = max(dot(normal, towards_light), 0.0);
    var share = 0.0;
    // How much of the sky's light the point keeps: what shades it from the sun hides
    // some of the sky too.
    var open = vec3<f32>(1.0);
    var shade_share = 1.0;
    if facing > 0.0 {
        share = lit_share(
            in.world,
            flat_normal,
            max(dot(flat_normal, towards_light), 0.0),
            ahead,
            shadow_edges(),
        );
        open = mix(SHADE_KEEPS, vec3<f32>(1.0), share);
        shade_share = share;
    }
    let direct = globals.light.rgb * (facing * share);

    // The light's glint off a rough face: broad, and drawn out into a streak where
    // the light and the eye are both low. Metal glints in its own colour.
    let half_way = normalize(towards_light + to_eye_unit);
    let rough = stuff.rough * stuff.rough;
    let spread = max(dot(normal, half_way), 0.0);
    let lobe = spread * spread * (rough - 1.0) + 1.0;
    let glance_light = pow(1.0 - max(dot(to_eye_unit, half_way), 0.0), 5.0);
    let hidden = facing * sqrt(seen * seen * (1.0 - rough) + rough)
        + seen * sqrt(facing * facing * (1.0 - rough) + rough);
    let glint = globals.light.rgb
        * mix(vec3<f32>(0.06 + 0.3 * glance_light), albedo, stuff.metal)
        * (facing * share
        * rough / (3.14159265 * lobe * lobe)
        * 0.5 / max(hidden, 0.0001));

    // The sky mirrored in the face, blurred by its roughness: faint seen square on
    // and stronger at a glance. Metal mirrors it in its own colour from any side.
    // What lies under the horizon is mostly the ground, darker than the sky's image.
    let towards = reflect(-to_eye_unit, normal);
    let glance = pow(1.0 - seen, 5.0);
    let above = smoothstep(-0.4, 0.1, towards.y);
    let sky = sky_light(towards);
    let plain = sky * ((globals.surface.y + globals.surface.z * glance) * stuff.mirror)
        * mix(0.5, 1.0, above);
    // Metal mirrors sharply, which the sky's light, being a blur, cannot show: so
    // the sky's colour is deepened, and under the horizon it mirrors grey ground.
    let bright = dot(sky, vec3<f32>(0.2126, 0.7152, 0.0722));
    let deep = sky * pow(sky / max(bright, 0.0001), vec3<f32>(METAL_DEPTH));
    let sharp = mix(vec3<f32>(bright * METAL_GROUND), deep, above)
        * mix(albedo, vec3<f32>(1.0), glance) * METAL_MIRROR;
    // Rough metal mirrors so wide a view that it is lit as any other face is.
    let around = all_round(in.world, flat_normal);
    let everywhere = around.rgb + in.sky * (globals.surface.x * around.a);
    let round = albedo * everywhere;
    let metal = mix(sharp, round, stuff.blur);
    let mirrored = mix(plain, metal, stuff.metal);

    var color = albedo * (1.0 - stuff.metal)
        * (direct + everywhere * open)
        + glint
        + mirrored * (mix(SHADE_MIRRORS, 1.0, shade_share) * mix(ROOF_MIRRORS, 1.0, around.a))
        + stuff.glow;
    let local_lit = local_light(in.world, normal, to_eye_unit, stuff.rough, in.clip.xy);
    color += albedo * (1.0 - stuff.metal) * local_lit.light
        + local_lit.glint * mix(vec3<f32>(1.0), albedo * 12.0, stuff.metal);

    // A glass pane seen at a glance shows more of what it mirrors than of what is
    // behind it.
    if kind == M_GLASS && alpha < 1.0 {
        alpha = mix(alpha, 1.0, GLASS_EDGE * glance);
    }
    // What mirrors the sky does so whatever may be seen through it.
    let mirrors = in.half_size.w;
    if mirrors > 0.0 {
        let whole = mix(alpha, 1.0, mirrors);
        color = mix(color, sky_seen(towards, MIRROR_BLUR), mirrors / whole);
        alpha = whole;
    }

    color = mix(haze, color, clear);
    color = tonemap(color * globals.eye.w);
    return vec4<f32>(to_target(color), alpha);
}

// How much less is seen through glass at the shallowest glance.
const GLASS_EDGE: f32 = 0.6;
// How many halvings the sky's images are blurred by in what mirrors them.
const MIRROR_BLUR: f32 = 1.0;
