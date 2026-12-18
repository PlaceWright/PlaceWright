// Blocks and the images on their faces.
//
// One mesh, a unit cube, drawn once for each instance. A block uses all of it under a
// white image; a surface uses one face under its own image. Both place their corners
// with the same arithmetic, so a surface lies at exactly the depth of its block.
//
// `globals.wgsl` is put before this file.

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
    // w: how much of plastic's grain its faces have.
    @location(5) position: vec4<f32>,
    // Linear colour, and how visible.
    @location(6) color: vec4<f32>,
    // Image coordinates from a point in studs about the block's centre.
    @location(7) uv_u: vec4<f32>,
    @location(8) uv_v: vec4<f32>,
    // For an image on a solid block: the block's own linear colour, and 1.
    @location(9) under: vec4<f32>,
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
    // xyz: the point in studs along the block's own axes. w: how much grain.
    @location(6) local: vec4<f32>,
    // The block's axes in the world.
    @location(7) @interpolate(flat) axis_x: vec3<f32>,
    @location(8) @interpolate(flat) axis_y: vec3<f32>,
    @location(9) @interpolate(flat) axis_z: vec3<f32>,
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
    let local = in.corner * vec3<f32>(instance.axis_x.w, instance.axis_y.w, instance.axis_z.w);
    let world = instance.position.xyz
        + instance.axis_x.xyz * local.x
        + instance.axis_y.xyz * local.y
        + instance.axis_z.xyz * local.z;
    let normal = normalize(instance.axis_x.xyz * in.normal.x
        + instance.axis_y.xyz * in.normal.y
        + instance.axis_z.xyz * in.normal.z);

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
    out.local = vec4<f32>(local, instance.position.w);
    out.axis_x = instance.axis_x.xyz;
    out.axis_y = instance.axis_y.xyz;
    out.axis_z = instance.axis_z.xyz;
    return out;
}

// Where the taps of a shadow lookup lie: evenly over a disc of radius 1, turned by
// `turn`.
fn disc_tap(index: i32, count: i32, turn: f32) -> vec2<f32> {
    let radius = sqrt((f32(index) + 0.5) / f32(count));
    let angle = f32(index) * 2.39996323 + turn;
    return vec2<f32>(cos(angle), sin(angle)) * radius;
}

// How much of the light reaches a point: 1 in the open, 0 in shadow. `ahead` is how
// far the point is from the eye along its look, and `pixel` where it is in the picture.
//
// A shadow's edge is as wide as the light's own width makes it: sharp where the thing
// that casts it touches the ground, and wider the farther the shadow has fallen.
fn lit_share(world: vec3<f32>, normal: vec3<f32>, facing: f32, ahead: f32, pixel: vec2<f32>) -> f32 {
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
    // Each pixel turns its taps its own way, which trades bands for a fine grain.
    let turn = 6.2831853 * fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));

    // How far towards the light, on average, what shades the point is. One unit of
    // depth is the whole of what the map sees.
    let studs_deep = texel * side + SHADOW_BEHIND;
    let search = min(SHADOW_WIDEST * 0.5 / texel, 48.0);
    var blocked = 0.0;
    var blockers = 0.0;
    for (var tap = 0; tap < 12; tap++) {
        let off = disc_tap(tap, 12, turn) * search;
        let cell = clamp(vec2<i32>(uv * side + off), vec2<i32>(0), vec2<i32>(i32(side) - 1));
        let found = textureLoad(shadow_map, cell, index, 0);
        if found < depth {
            blocked += found;
            blockers += 1.0;
        }
    }
    // No tap finding one does not mean there is none: the taps are few and far apart,
    // and a small shadow slips between them. Then the edge is at its sharpest.
    var fallen = 0.0;
    if blockers > 0.5 {
        fallen = max(depth - blocked / blockers, 0.0) * studs_deep;
    }
    // The edge's width in studs, and so the taps' reach in texels: never less than
    // enough to smooth the map's own steps.
    let width = min(fallen * globals.shadow_reach.w, SHADOW_WIDEST);
    let reach = max(width * 0.5 / texel, 1.25);

    var share = 0.0;
    for (var tap = 0; tap < 16; tap++) {
        let off = disc_tap(tap, 16, turn) * reach;
        share += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + off / side, index, depth);
    }
    share /= 16.0;
    // Shadows fade out over the last tenth of their reach.
    let fade = clamp((ahead / globals.shadow_reach.z - 0.9) * 10.0, 0.0, 1.0);
    return 1.0 - globals.towards_light.w * (1.0 - mix(share, 1.0, fade));
}

// The share of the sky's light that a point in the sun's shadow keeps, fitted to how
// dark and how blue Studio's shadows are.
const SHADE_KEEPS: vec3<f32> = vec3<f32>(0.70, 0.76, 0.88);

// The widest a shadow's edge gets, in studs.
const SHADOW_WIDEST: f32 = 3.0;

// A number from 0 to 1 for each corner of a grid of unit cells, the same on every
// device.
fn cell_value(cell: vec3<i32>) -> f32 {
    var n = bitcast<u32>(cell.x) * 0x8da6b343u
        ^ bitcast<u32>(cell.y) * 0xd8163841u
        ^ bitcast<u32>(cell.z) * 0xcb1ab31fu;
    n = (n ^ (n >> 15u)) * 0x2c1b3c6du;
    n = (n ^ (n >> 12u)) * 0x297a2d39u;
    n = n ^ (n >> 15u);
    return f32(n >> 8u) / 16777216.0;
}

// Those numbers joined smoothly through space.
fn smooth_value(at: vec3<f32>) -> f32 {
    let cell = vec3<i32>(floor(at));
    let f = fract(at);
    let w = f * f * (3.0 - 2.0 * f);
    let x00 = mix(cell_value(cell), cell_value(cell + vec3<i32>(1, 0, 0)), w.x);
    let x10 = mix(cell_value(cell + vec3<i32>(0, 1, 0)), cell_value(cell + vec3<i32>(1, 1, 0)), w.x);
    let x01 = mix(cell_value(cell + vec3<i32>(0, 0, 1)), cell_value(cell + vec3<i32>(1, 0, 1)), w.x);
    let x11 = mix(cell_value(cell + vec3<i32>(0, 1, 1)), cell_value(cell + vec3<i32>(1, 1, 1)), w.x);
    return mix(mix(x00, x10, w.y), mix(x01, x11, w.y), w.z);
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

// Light of any strength brought into what a screen can show: the dim made a little
// dimmer, and the bright eased towards white.
fn tonemap(color: vec3<f32>) -> vec3<f32> {
    let contrast = 1.332;
    let bend = 1.293;
    let held = pow(max(color, vec3<f32>(0.0)), vec3<f32>(contrast));
    return held / pow(1.0 + pow(held, vec3<f32>(bend)), vec3<f32>(1.0 / bend));
}

@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = textureSample(image, image_sampler, in.uv);
    var albedo = texel.rgb * in.color.rgb;
    var alpha = texel.a * in.color.a;
    if in.under.a > 0.5 {
        // An image on a solid block is mixed into the block's colour as a painter
        // would mix them, by the numbers a script writes, and the mix is then lit.
        albedo = decode_srgb(mix(encode_srgb(in.under.rgb), encode_srgb(albedo), alpha));
        alpha = step(0.001, alpha);
    }

    // The face as it lies, for shadows, and as its grain tips it, for light.
    let flat_normal = normalize(in.normal);
    let normal = grained(flat_normal, in.local, in.axis_x, in.axis_y, in.axis_z);
    let to_eye = globals.eye.xyz - in.world;
    let distance = length(to_eye);
    let ahead = dot(-to_eye, globals.eye_look.xyz);
    let towards_light = globals.towards_light.xyz;
    let facing = max(dot(normal, towards_light), 0.0);
    var share = 0.0;
    // How much of the sky's light the point keeps: what shades it from the sun hides
    // some of the sky too.
    var open = vec3<f32>(1.0);
    if facing > 0.0 {
        share = lit_share(
            in.world,
            flat_normal,
            max(dot(flat_normal, towards_light), 0.0),
            ahead,
            in.clip.xy,
        );
        open = mix(SHADE_KEEPS, vec3<f32>(1.0), share);
    }
    let direct = globals.light.rgb * (facing * share);

    // The light's glint off a rough face: broad, and drawn out into a streak where
    // the light and the eye are both low.
    let to_eye_unit = to_eye / distance;
    let seen = max(dot(normal, to_eye_unit), 0.0001);
    let half_way = normalize(towards_light + to_eye_unit);
    let rough = globals.surface.w * globals.surface.w;
    let spread = max(dot(normal, half_way), 0.0);
    let lobe = spread * spread * (rough - 1.0) + 1.0;
    let glance_light = pow(1.0 - max(dot(to_eye_unit, half_way), 0.0), 5.0);
    let hidden = facing * sqrt(seen * seen * (1.0 - rough) + rough)
        + seen * sqrt(facing * facing * (1.0 - rough) + rough);
    let glint = globals.light.rgb * (facing * share
        * rough / (3.14159265 * lobe * lobe)
        * (0.06 + 0.3 * glance_light)
        * 0.5 / max(hidden, 0.0001));

    // The sky mirrored in the face, blurred by its roughness: faint seen square on
    // and stronger at a glance.
    // What lies under the horizon is mostly the ground, darker than the sky's image.
    let towards = reflect(-to_eye_unit, normal);
    let mirror = (globals.surface.y + globals.surface.z * pow(1.0 - seen, 5.0))
        * mix(0.5, 1.0, smoothstep(-0.4, 0.1, towards.y));
    let mirrored = sky_light(towards) * mirror;

    var color = albedo * (direct + (globals.ambient.rgb + in.sky * globals.surface.x) * open)
        + glint
        + mirrored * open;

    // Haze takes a share of the light for every stud and gives back its own: the
    // sky's light from the way one looks, tinted.
    let level = normalize(vec3<f32>(-to_eye.x, 0.0, -to_eye.z) + vec3<f32>(0.0, 0.0, 0.00001));
    let clear = exp(-distance * globals.haze.w);
    color = mix(sky_light(level) * globals.haze.rgb, color, clear);

    color = tonemap(color * globals.eye.w);
    return vec4<f32>(to_target(color), alpha);
}
