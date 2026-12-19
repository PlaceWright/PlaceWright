// Blocks and the images on their faces.
//
// A mesh that fills the unit cube, drawn once for each instance: the cube itself, or
// another shape. A block uses all of it under a white image; a surface uses one face
// under its own image. Both place their corners with the same arithmetic, so a surface
// lies at exactly the depth of its block.
//
// `globals.wgsl` and `material.wgsl` are put before this file.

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
    // Half the block's length along each of its axes, in studs.
    @location(11) @interpolate(flat) half_size: vec3<f32>,
}

// The sky's light on a face with this normal: the light on a face square to each of
// the six directions, shared out by how far the face is turned to each.
fn sky_light(normal: vec3<f32>) -> vec3<f32> {
    let share = normal * normal;
    return mix(globals.sky_light[3].rgb, globals.sky_light[0].rgb, step(0.0, normal.x)) * share.x
        + mix(globals.sky_light[4].rgb, globals.sky_light[1].rgb, step(0.0, normal.y)) * share.y
        + mix(globals.sky_light[5].rgb, globals.sky_light[2].rgb, step(0.0, normal.z)) * share.z;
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

// Where the taps of a shadow lookup lie: evenly over a disc of radius 1.
fn disc_tap(index: i32, count: i32) -> vec2<f32> {
    let radius = sqrt((f32(index) + 0.5) / f32(count));
    let angle = f32(index) * 2.39996323;
    return vec2<f32>(cos(angle), sin(angle)) * radius;
}

// How much of the light reaches a point: 1 in the open, 0 in shadow. `ahead` is how
// far the point is from the eye along its look.
fn lit_share(world: vec3<f32>, normal: vec3<f32>, facing: f32, ahead: f32) -> f32 {
    if globals.towards_light.w <= 0.0 || ahead >= globals.shadow_reach.z {
        return 1.0;
    }
    var index = 0;
    if ahead > globals.shadow_reach.x {
        index = 1;
    }
    if ahead > globals.shadow_reach.y {
        index = 2;
    }
    let texel = globals.shadow_texel[index];
    let side = globals.shadow_texel.w;
    // Looked up a little off the face, more so where the light only grazes it, so a
    // face does not shade itself.
    let origin = world + normal * texel * (1.0 + 2.0 * (1.0 - facing));
    let at = globals.shadow_maps[index] * vec4<f32>(origin, 1.0);
    let uv = vec2<f32>(at.x * 0.5 + 0.5, 0.5 - at.y * 0.5);
    let depth = at.z - 0.00002;
    // One unit of depth is the whole of what the map sees.
    let studs_deep = texel * side + SHADOW_BEHIND;

    // The edge is the same width wherever the shadow falls, as Studio's is: the taps
    // reach half of it, and never less than enough to smooth the map's own steps.
    let reach = max(globals.shadow_reach.w * 0.5 / texel, 1.25);

    // What shades a point shades it fully only from `SHADOW_GAP` studs towards the
    // light, and less the nearer it is, as in Studio, where a small part resting on a
    // face hardly shades the face beside it. So the taps ask in turn whether something
    // stands a sixth, a half and five sixths of that gap in front.
    var lit = 0.0;
    for (var tap = 0; tap < SHADOW_TAPS; tap++) {
        let off = disc_tap(tap, SHADOW_TAPS) * reach;
        let gap = SHADOW_GAP * (f32(tap % 3) + 0.5) / 3.0;
        lit += textureSampleCompareLevel(
            shadow_map,
            shadow_sampler,
            uv + off / side,
            index,
            depth - gap / studs_deep,
        );
    }
    let share = lit / f32(SHADOW_TAPS);
    // Shadows fade out over the last tenth of their reach.
    let fade = clamp((ahead / globals.shadow_reach.z - 0.9) * 10.0, 0.0, 1.0);
    return 1.0 - globals.towards_light.w * (1.0 - mix(share, 1.0, fade));
}

// The share of the sky's light that a point in the sun's shadow keeps, fitted to how
// dark and how blue Studio's shadows are.
const SHADE_KEEPS: vec3<f32> = vec3<f32>(1.13, 1.09, 1.05);
// The share of the sky's mirrored light such a point keeps.
const SHADE_MIRRORS: f32 = 0.5;

// How far towards the light, in studs, what shades a point must be to shade it fully.
// How many taps a shadow lookup takes.
const SHADOW_TAPS: i32 = 48;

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

// Light of any strength brought into what a screen can show: the dim made a little
// dimmer, and the bright eased towards white.
fn tonemap(color: vec3<f32>) -> vec3<f32> {
    let contrast = 1.332;
    let bend = 1.293;
    let held = pow(max(color, vec3<f32>(0.0)), vec3<f32>(contrast));
    return held / pow(1.0 + pow(held, vec3<f32>(bend)), vec3<f32>(1.0 / bend));
}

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
            let half_size = vec2<f32>(dot(in.half_size, abs(across)), dot(in.half_size, abs(up)));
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

    let to_eye = globals.eye.xyz - in.world;
    let distance = length(to_eye);
    let to_eye_unit = to_eye / distance;
    let seen = max(dot(normal, to_eye_unit), 0.0001);
    // Haze takes a share of the light for every stud and gives back its own: the
    // sky's light from the way one looks, tinted.
    let level = normalize(vec3<f32>(-to_eye.x, 0.0, -to_eye.z) + vec3<f32>(0.0, 0.0, 0.00001));
    let clear = exp(-distance * globals.haze.w);
    let haze = sky_light(level) * globals.haze.rgb;

    if kind == M_NEON || kind == M_FORCEFIELD {
        // Both shine by themselves and take no light. A force field shows mostly at
        // its edges, where it is seen at a glance.
        var color = albedo * NEON_LIGHT;
        if kind == M_FORCEFIELD {
            alpha *= clamp(0.05 + 0.7 * pow(1.0 - seen, 3.0), 0.0, 1.0);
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
        );
        open = mix(SHADE_KEEPS, vec3<f32>(1.0), share);
        shade_share = share;
    }
    let direct = globals.light.rgb * (facing * share);

    // The light's glint off a rough face: broad, and drawn out into a streak where
    // the light and the eye are both low. Metal glints in its own colour.
    let half_way = normalize(towards_light + to_eye_unit);
    let roughness = select(shine.rough, globals.surface.w, shine.rough < 0.0);
    let rough = roughness * roughness;
    let spread = max(dot(normal, half_way), 0.0);
    let lobe = spread * spread * (rough - 1.0) + 1.0;
    let glance_light = pow(1.0 - max(dot(to_eye_unit, half_way), 0.0), 5.0);
    let hidden = facing * sqrt(seen * seen * (1.0 - rough) + rough)
        + seen * sqrt(facing * facing * (1.0 - rough) + rough);
    let glint = globals.light.rgb
        * mix(vec3<f32>(0.06 + 0.3 * glance_light), albedo, shine.metal)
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
    let plain = sky * ((globals.surface.y + globals.surface.z * glance) * shine.mirror)
        * mix(0.5, 1.0, above);
    // Metal mirrors sharply, which the sky's light, being a blur, cannot show: so
    // the sky's colour is deepened, and under the horizon it mirrors grey ground.
    let bright = dot(sky, vec3<f32>(0.2126, 0.7152, 0.0722));
    let deep = sky * pow(sky / max(bright, 0.0001), vec3<f32>(METAL_DEPTH));
    let metal = mix(vec3<f32>(bright * METAL_GROUND), deep, above)
        * mix(albedo, vec3<f32>(1.0), glance) * METAL_MIRROR;
    let mirrored = mix(plain, metal, shine.metal);

    var color = albedo * (1.0 - shine.metal)
        * (direct + (globals.ambient.rgb + in.sky * globals.surface.x) * open)
        + glint
        + mirrored * mix(SHADE_MIRRORS, 1.0, shade_share)
        + in.color.rgb * (made.glow * NEON_LIGHT);

    color = mix(haze, color, clear);
    color = tonemap(color * globals.eye.w);
    return vec4<f32>(to_target(color), alpha);
}
