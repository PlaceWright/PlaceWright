// Voxel terrain: the ground, and the water drawn over it.
//
// Every corner carries the materials of its triangle's three corners and which of the
// three it is, so a pixel knows how far it is from each and blends their images. Each
// image is laid along the three axes and blended by the way the ground faces.
//
// `globals.wgsl` and `lit.wgsl` are put before this file.

struct Terrain {
    // For each material: what its images are multiplied by, linear.
    tints: array<vec4<f32>, 62>,
    // For each material: its own colour, linear, which a face with no image to read is
    // drawn in.
    colors: array<vec4<f32>, 62>,
    // For each material: x, y and z the layers of the images of its sides, its top and
    // its bottom, or -1 for none there to read; w how smooth it is, 0 to 1.
    layers: array<vec4<f32>, 62>,
    // For each material: x, y and z how many studs one tile of each of the three spans;
    // w how many studs of height its relief spans from its image's darkest to its
    // brightest.
    tiles: array<vec4<f32>, 62>,
    // rgb: the water's colour, linear. w: how opaque it is.
    water: vec4<f32>,
    // x: how tall the waves are. y: how fast they move. z: the time in seconds. w:
    // how much of the sky the water mirrors.
    waves: vec4<f32>,
    // xyz: the wind, in studs a second. w: how long the grass is, 0.1 to 1, or 0 for
    // no grass.
    grass: vec4<f32>,
}

@group(1) @binding(0) var<uniform> terrain: Terrain;
@group(1) @binding(1) var images: texture_2d_array<f32>;
@group(1) @binding(2) var images_sampler: sampler;

struct CornerIn {
    @location(0) position: vec3<f32>,
    // xyz: the normal. w: how far the corner is outside its own chunk, as a share of
    // `OUTSIDE_STUDS`, or inside as a negative.
    @location(1) normal: vec4<f32>,
    // The three corners' materials, and which corner this is with the chunk's level
    // of detail over it.
    @location(2) materials: vec4<u32>,
}

struct CornerOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // How near the pixel is to each of the triangle's corners.
    @location(2) near: vec3<f32>,
    @location(3) @interpolate(flat) materials: vec3<u32>,
    // How far outside its own chunk the pixel is, in studs.
    @location(4) outside: f32,
}

// The studs the fourth part of a corner's normal stands for at its largest.
const OUTSIDE_STUDS: f32 = 64.0;

@vertex
fn vertex(in: CornerIn) -> CornerOut {
    var out: CornerOut;
    let which = in.materials.w & 3u;
    let level = in.materials.w >> 2u;
    out.outside = in.normal.w * OUTSIDE_STUDS;
    // A mesh with less detail laps over the chunks beside it, to cover any gap between
    // it and theirs. What laps over is drawn half a wide voxel further from the eye, in
    // the same place on the screen, so where theirs is drawn too, theirs shows.
    var shown = in.position;
    if out.outside > 0.0 {
        shown += normalize(in.position - globals.eye.xyz) * f32(2u << level);
    }
    out.clip = globals.view_projection * vec4<f32>(shown, 1.0);
    out.world = in.position;
    out.normal = in.normal.xyz;
    out.near = vec3<f32>(
        f32(which == 0u),
        f32(which == 1u),
        f32(which == 2u),
    );
    out.materials = in.materials.xyz;
    return out;
}

// How much smaller the image is laid for the copy that takes over with distance, how
// much of it shows close up and far off, and between which distances it takes over.
const FAR_SCALE: f32 = 0.27;
const FAR_NEAR_SHARE: f32 = 0.2;
const FAR_FAR_SHARE: f32 = 0.75;
const FAR_FROM: f32 = 20.0;
const FAR_TO: f32 = 140.0;

// How much smaller still the image is laid for its widest patches, and how much they
// brighten and darken it.
const MACRO_SCALE: f32 = 0.055;
const MACRO_SHARE: f32 = 0.4;

// What grass ground under its blades is times, near the eye.
const GRASS_SHADE: f32 = 0.6;

const LUMA = vec3<f32>(0.2126, 0.7152, 0.0722);

// One material at a point: its colour, and the slope of its relief, in studs of height
// for each stud along the world's axes.
struct Sampled {
    color: vec3<f32>,
    slope: vec3<f32>,
}

// One material at a point: each face's image laid along its axis, the three blended by
// `planes`, mixed with a larger copy of itself by `far`, times its tint. Looking along Y
// it is the top's image where the ground faces up and the bottom's where it faces down;
// along X and Z the sides'. A face with no image to read is the material's own colour.
// The relief is the image's brightness taken as height, across a step no smaller than
// what a pixel covers, so it evens out as the image does. `at` and its steps are in
// studs.
fn material_at(
    material: u32,
    planes: vec3<f32>,
    up: f32,
    at_studs: array<vec2<f32>, 3>,
    dx_studs: array<vec2<f32>, 3>,
    dy_studs: array<vec2<f32>, 3>,
    far: f32,
) -> Sampled {
    let tint = terrain.tints[material].rgb;
    let own = terrain.colors[material].rgb;
    let layers = terrain.layers[material];
    let tiles = terrain.tiles[material];
    let relief = tiles.w;
    var color = vec3<f32>(0.0);
    var slope = vec3<f32>(0.0);
    for (var axis = 0; axis < 3; axis++) {
        if planes[axis] <= 0.01 {
            continue;
        }
        // Which face's image: 0 the sides, 1 the top, 2 the bottom.
        var face = 0;
        if axis == 1 {
            face = select(2, 1, up >= 0.0);
        }
        let found = layers[face];
        if found < 0.0 {
            color += planes[axis] * own;
            continue;
        }
        let layer = i32(found);
        let span = tiles[face];
        let at = at_studs[axis] / span;
        let dx = dx_studs[axis] / span;
        let dy = dy_studs[axis] / span;
        let near = textureSampleGrad(images, images_sampler, at, layer, dx, dy).rgb;
        // The larger copy is read plainly, at the copy whose pixels are as large as the
        // pixel's longer side: filtering it across the slant costs much and shows
        // little, as it is mostly seen far off.
        let wide = textureSampleLevel(
            images,
            images_sampler,
            at * FAR_SCALE + vec2<f32>(0.31, 0.57),
            layer,
            log2(max(max(length(dx), length(dy)) * FAR_SCALE * 512.0, 1.0)),
        ).rgb;
        color += planes[axis] * mix(near, wide, far) * tint;

        // Read plainly, without the costly filtering across a slant, at the copy whose
        // pixels are as large as the step.
        let footprint = max(length(dx), length(dy));
        let step = max(footprint, 2.0 / 512.0);
        let level = log2(step * 512.0);
        let h = dot(textureSampleLevel(images, images_sampler, at, layer, level).rgb, LUMA);
        let hu = dot(textureSampleLevel(images, images_sampler, at + vec2<f32>(step, 0.0), layer, level).rgb, LUMA);
        let hv = dot(textureSampleLevel(images, images_sampler, at + vec2<f32>(0.0, step), layer, level).rgb, LUMA);
        // Brightness for each tile, then studs of height for each stud.
        let g = vec2<f32>(hu - h, hv - h) / (step * span) * relief;
        // Back from the image's sides to the world's, as `at` laid them.
        var along: vec3<f32>;
        if axis == 0 {
            along = vec3<f32>(0.0, -g.y, g.x);
        } else if axis == 1 {
            along = vec3<f32>(g.x, 0.0, g.y);
        } else {
            along = vec3<f32>(g.x, -g.y, 0.0);
        }
        slope += planes[axis] * along;
    }
    // The widest patches, seen from above, against the image's mean, the smallest copy,
    // so the image's own colour stays as it is on the whole: from the top's or the
    // bottom's image as the ground faces, else the sides'.
    var patches = 1.0;
    var face = select(2, 1, up >= 0.0);
    if layers[face] < 0.0 {
        face = 0;
    }
    if layers[face] >= 0.0 {
        let layer = i32(layers[face]);
        let span = tiles[face];
        let big = textureSampleGrad(
            images,
            images_sampler,
            at_studs[1] / span * MACRO_SCALE + vec2<f32>(0.37, 0.71),
            layer,
            dx_studs[1] / span * MACRO_SCALE,
            dy_studs[1] / span * MACRO_SCALE,
        ).rgb;
        let mean = textureSampleLevel(images, images_sampler, vec2<f32>(0.5), layer, 12.0).rgb;
        patches = clamp(dot(big, LUMA) / max(dot(mean, LUMA), 0.001), 0.6, 1.4);
    }
    return Sampled(color * mix(1.0, patches, MACRO_SHARE), slope);
}

// A number from 0 to 1 for each whole point of space, the same each time.
fn hash(cell: vec3<i32>) -> f32 {
    var h = (u32(cell.x) * 73856093u) ^ (u32(cell.y) * 19349663u) ^ (u32(cell.z) * 83492791u);
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = h ^ (h >> 16u);
    return f32(h & 0xffffu) / 65535.0;
}

// Smooth noise from 0 to 1, one bump to each unit.
fn noise(at: vec3<f32>) -> f32 {
    let base = floor(at);
    let f = at - base;
    let s = f * f * (3.0 - 2.0 * f);
    let c = vec3<i32>(base);
    let x00 = mix(hash(c), hash(c + vec3<i32>(1, 0, 0)), s.x);
    let x10 = mix(hash(c + vec3<i32>(0, 1, 0)), hash(c + vec3<i32>(1, 1, 0)), s.x);
    let x01 = mix(hash(c + vec3<i32>(0, 0, 1)), hash(c + vec3<i32>(1, 0, 1)), s.x);
    let x11 = mix(hash(c + vec3<i32>(0, 1, 1)), hash(c + vec3<i32>(1, 1, 1)), s.x);
    return mix(mix(x00, x10, s.y), mix(x01, x11, s.y), s.z);
}

// How far the noise moves where two materials meet, and how wide the blend there is,
// both as shares of the way across a triangle.
const BLEND_RAGGED: f32 = 0.45;
const BLEND_EDGE: f32 = 0.18;

// The haze between the eye and a point, and how much of the point shows through it.
fn hazed(color: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    let level = normalize(vec3<f32>(-to_eye.x, 0.0, -to_eye.z) + vec3<f32>(0.0, 0.0, 0.00001));
    let clear = exp(-length(to_eye) * globals.haze.w);
    return mix(sky_light(level) * globals.haze.rgb, color, clear);
}

// The light of the sun or moon that reaches a point facing `normal`, and how much of
// the sky's light it keeps.
struct Lighting {
    direct: vec3<f32>,
    open: vec3<f32>,
    share: f32,
}

fn lighting(world: vec3<f32>, normal: vec3<f32>, to_eye: vec3<f32>) -> Lighting {
    let towards_light = globals.towards_light.xyz;
    let facing = max(dot(normal, towards_light), 0.0);
    var out = Lighting(vec3<f32>(0.0), vec3<f32>(1.0), 0.0);
    if facing > 0.0 {
        let ahead = dot(-to_eye, globals.eye_look.xyz);
        out.share = lit_share(world, normal, facing, ahead);
        out.open = mix(SHADE_KEEPS, vec3<f32>(1.0), out.share);
    }
    out.direct = globals.light.rgb * (facing * out.share);
    return out;
}

@fragment
fn ground(in: CornerOut) -> @location(0) vec4<f32> {
    let normal = normalize(in.normal);

    // Each material's share: how near the pixel is to the corners that have it, put
    // out of line by a little noise and then sharpened, so where two materials meet is
    // a narrow, ragged edge, not a fade over the whole triangle.
    let m = in.materials;
    var near = in.near;
    if m.y == m.x {
        near.x += near.y;
        near.y = 0.0;
    }
    if m.z == m.x {
        near.x += near.z;
        near.z = 0.0;
    } else if m.z == m.y {
        near.y += near.z;
        near.z = 0.0;
    }
    let present = step(vec3<f32>(0.0001), near);
    let ragged = vec3<f32>(
        noise(in.world * 0.6),
        noise(in.world * 0.6 + vec3<f32>(31.0, 17.0, 5.0)),
        noise(in.world * 0.6 + vec3<f32>(11.0, 43.0, 23.0)),
    );
    let raised = (near + BLEND_RAGGED * ragged) * present;
    let top = max(raised.x, max(raised.y, raised.z));
    near = max(raised - (top - BLEND_EDGE), vec3<f32>(0.0)) * present;
    near /= max(near.x + near.y + near.z, 0.0001);

    // Each image is laid along each axis, as seen looking along it, upright on the
    // sides; here in studs, which each material divides by its tile.
    let w = in.world;
    let wdx = dpdx(in.world);
    let wdy = dpdy(in.world);
    let uv = array<vec2<f32>, 3>(vec2<f32>(w.z, -w.y), vec2<f32>(w.x, w.z), vec2<f32>(w.x, -w.y));
    let dx = array<vec2<f32>, 3>(vec2<f32>(wdx.z, -wdx.y), vec2<f32>(wdx.x, wdx.z), vec2<f32>(wdx.x, -wdx.y));
    let dy = array<vec2<f32>, 3>(vec2<f32>(wdy.z, -wdy.y), vec2<f32>(wdy.x, wdy.z), vec2<f32>(wdy.x, -wdy.y));
    var planes = pow(abs(normal), vec3<f32>(4.0));
    planes /= planes.x + planes.y + planes.z;
    let distance = length(globals.eye.xyz - in.world);
    let far = mix(FAR_NEAR_SHARE, FAR_FAR_SHARE, smoothstep(FAR_FROM, FAR_TO, distance));

    var albedo = vec3<f32>(0.0);
    var slope = vec3<f32>(0.0);
    var gloss = 0.0;
    for (var k = 0; k < 3; k++) {
        if near[k] > 0.004 {
            let sampled = material_at(m[k], planes, normal.y, uv, dx, dy, far);
            albedo += near[k] * sampled.color;
            slope += near[k] * sampled.slope;
            gloss += near[k] * terrain.layers[m[k]].w;
        }
    }
    // Grass ground is in the shade of its blades, as far as they reach.
    if terrain.grass.w > 0.0 {
        let grassed = dot(near, vec3<f32>(m == vec3<u32>(0u))) * smoothstep(0.4, 0.6, normal.y);
        albedo *= mix(1.0, GRASS_SHADE, grassed * (1.0 - smoothstep(GRASS_THINS * GRASS_REACH, GRASS_REACH, distance)));
    }
    // The relief tips the normal against the way its height rises, along the ground.
    let bumped = normalize(normal - (slope - dot(slope, normal) * normal));

    let to_eye = globals.eye.xyz - in.world;
    let to_eye_unit = normalize(to_eye);
    let lit = lighting(in.world, normal, to_eye);
    // The light on the relief: the sun's by how the bumped normal faces it, though
    // never where the ground itself is turned away, and the sky's by the same.
    let facing = dot(normal, globals.towards_light.xyz);
    let bump_facing = max(dot(bumped, globals.towards_light.xyz), 0.0);
    let direct = globals.light.rgb * (lit.share * bump_facing * step(0.0, facing));
    var color = albedo * (direct + (globals.ambient.rgb + sky_light(bumped) * globals.surface.x) * lit.open);

    // A smooth material glints in the light and mirrors a little of the sky.
    if gloss > 0.0 {
        let towards_light = globals.towards_light.xyz;
        let half_way = normalize(towards_light + to_eye_unit);
        let rough = mix(0.6, 0.08, gloss);
        let a = rough * rough;
        let spread = max(dot(normal, half_way), 0.0);
        let lobe = spread * spread * (a - 1.0) + 1.0;
        let seen = max(dot(normal, to_eye_unit), 0.0001);
        let facing = max(dot(normal, towards_light), 0.0);
        let glint = globals.light.rgb * (facing * lit.share * a / (3.14159265 * lobe * lobe)
            * 0.25 / max(seen * facing + 0.05, 0.05));
        let glance = pow(1.0 - seen, 5.0);
        let mirrored = sky_light(reflect(-to_eye_unit, normal)) * (0.04 + 0.5 * glance);
        color += gloss * (glint * 0.04 + mirrored * mix(SHADE_MIRRORS, 1.0, lit.share));
    }

    color = tonemap(hazed(color, to_eye) * globals.eye.w);
    return vec4<f32>(to_target(color), 1.0);
}

// The water's waves: slopes that tile, which `terrain.rs` makes.
@group(1) @binding(3) var wave_image: texture_2d<f32>;
// The picture's depth where the water is drawn: what lies behind it.
@group(3) @binding(0) var scene_depth: texture_depth_multisampled_2d;

// The sky's images as seen along a direction, a little blurred, as the time of day
// leaves them: what still water mirrors.
fn sky_seen(direction: vec3<f32>) -> vec3<f32> {
    let x = vec3<f32>(1.0, 0.0, 0.0);
    let y = vec3<f32>(0.0, 1.0, 0.0);
    let z = vec3<f32>(0.0, 0.0, 1.0);
    let size = abs(direction);
    let blur = 2.0;
    var color: vec3<f32>;
    var has: f32;
    if size.x >= size.y && size.x >= size.z {
        if direction.x > 0.0 {
            color = textureSampleLevel(face_right, sky_sampler, face_uv(direction, x, z, -y), blur).rgb;
            has = globals.sky_faces_plus.x;
        } else {
            color = textureSampleLevel(face_left, sky_sampler, face_uv(direction, -x, -z, -y), blur).rgb;
            has = globals.sky_faces_minus.x;
        }
    } else if size.y >= size.z {
        if direction.y > 0.0 {
            color = textureSampleLevel(face_up, sky_sampler, face_uv(direction, y, x, -z), blur).rgb;
            has = globals.sky_faces_plus.y;
        } else {
            color = textureSampleLevel(face_down, sky_sampler, face_uv(direction, -y, x, z), blur).rgb;
            has = globals.sky_faces_minus.y;
        }
    } else {
        if direction.z > 0.0 {
            color = textureSampleLevel(face_back, sky_sampler, face_uv(direction, z, -x, -y), blur).rgb;
            has = globals.sky_faces_plus.z;
        } else {
            color = textureSampleLevel(face_front, sky_sampler, face_uv(direction, -z, x, -y), blur).rgb;
            has = globals.sky_faces_minus.z;
        }
    }
    return sky_shown(color, has);
}

// The layers of waves laid over the water: for each, how many studs one tile of the
// wave image spans, which way it is turned, in radians, which way it drifts, and how
// steep it is.
const WAVE_LAYERS: i32 = 4;
const WAVE_TILE = array<f32, 4>(71.0, 29.0, 11.7, 4.3);
const WAVE_TURN = array<f32, 4>(0.0, 2.1, 4.0, 5.3);
const WAVE_DRIFT = array<vec2<f32>, 4>(
    vec2<f32>(1.3, 0.4),
    vec2<f32>(-0.6, 1.0),
    vec2<f32>(0.5, -0.7),
    vec2<f32>(-0.35, -0.3),
);
const WAVE_STEEP = array<f32, 4>(1.0, 0.85, 0.7, 0.55);

// How the waves tip the water's top at a point, as the slope along X and Z. Each
// layer's smaller copies even it out where a pixel covers more than its waves.
fn wave_slope(at: vec2<f32>, time: f32) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < WAVE_LAYERS; i++) {
        let c = cos(WAVE_TURN[i]);
        let s = sin(WAVE_TURN[i]);
        let turned = vec2<f32>(c * at.x - s * at.y, s * at.x + c * at.y);
        let uv = (turned + WAVE_DRIFT[i] * time) / WAVE_TILE[i];
        let tilt = textureSample(wave_image, images_sampler, uv).xy * 2.0 - 1.0;
        // Back from the turned layer to the world.
        let back = vec2<f32>(c * tilt.x + s * tilt.y, -s * tilt.x + c * tilt.y);
        slope += back * WAVE_STEEP[i];
    }
    return slope;
}

// How many studs deep a water of `WaterTransparency` t lets 1 - t of the light through:
// thinner is clearer, deeper is darker.
const WATER_DEPTH: f32 = 5.0;
// How many studs deep the water must be before its edge stops fading.
const SHORE: f32 = 0.6;

@fragment
fn water(in: CornerOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Water a mesh with less detail laps over the chunks beside it is not drawn: it
    // would show twice where theirs is drawn too.
    if in.outside > 0.0 {
        discard;
    }
    let to_eye = globals.eye.xyz - in.world;
    let to_eye_unit = normalize(to_eye);
    // The side the eye is on.
    var flat_normal = normalize(in.normal);
    if !front {
        flat_normal = -flat_normal;
    }

    // How much water the eye looks through to what is behind it.
    let ahead = dot(-to_eye, globals.eye_look.xyz);
    let stored = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0);
    let behind = NEAR * FAR / ((FAR - NEAR) * stored + NEAR);
    let through = max(behind - ahead, 0.0) * length(to_eye) / max(ahead, 0.001);

    // Waves tip the top, more for a larger `WaterWaveSize`, moving faster for a larger
    // `WaterWaveSpeed`.
    var normal = flat_normal;
    if abs(flat_normal.y) > 0.5 {
        let time = terrain.waves.z * (0.2 + 0.08 * terrain.waves.y);
        let slope = wave_slope(in.world.xz, time) * (0.1 + 0.6 * terrain.waves.x);
        normal = normalize(vec3<f32>(-slope.x, 1.0, -slope.y) * sign(flat_normal.y));
    }

    // The water's own colour, lit as the ground is.
    let lit = lighting(in.world, vec3<f32>(0.0, 1.0, 0.0), to_eye);
    let body = terrain.water.rgb
        * (lit.direct + (globals.ambient.rgb + sky_light(vec3<f32>(0.0, 1.0, 0.0)) * globals.surface.x) * lit.open);
    let seen = clamp(dot(normal, to_eye_unit), 0.0, 1.0);

    if !front {
        // Seen from below: the water's colour, and the sky through the top where it
        // is looked at nearly square on.
        let window = smoothstep(0.65, 0.85, seen);
        let lit_body = tonemap(body * globals.eye.w);
        let sky = sky_seen(-to_eye_unit) * globals.eye.w;
        let color = mix(lit_body, sky, window * 0.7);
        return vec4<f32>(to_target(color), mix(terrain.water.w, 1.0, 0.5));
    }

    // How much of the water's colour shows: none at the water's edge, more the more
    // water lies between, all of it where it is deep.
    let clear = 1.0 - terrain.water.w;
    let share = 1.0 - pow(clear, through / WATER_DEPTH);
    // Where the water is barely deep, its mirror fades too, so its edge is soft.
    let edge = smoothstep(0.0, SHORE, through * seen);

    // The sky mirrored, little looked at square on and nearly all at a glance, and
    // the sun's glint off each wave. Neither shows where the water is in shadow.
    let mirror = terrain.waves.w * edge * (0.02 + 0.98 * pow(1.0 - seen, 5.0));
    var towards = reflect(-to_eye_unit, normal);
    towards.y = abs(towards.y);
    let sky = sky_seen(towards) * mix(SHADE_MIRRORS, 1.0, lit.share);
    let half_way = normalize(globals.towards_light.xyz + to_eye_unit);
    let spread = max(dot(normal, half_way), 0.0);
    let sharp = 3000.0;
    let glint = globals.light.rgb * (lit.share * terrain.waves.w * edge
        * (pow(spread, sharp) * (sharp + 8.0) / 25.13 * 0.006 + pow(spread, 200.0) * 0.03));

    // Mixed as the picture shows it: the water's lit colour brought to the screen as
    // the ground is, and the sky as the sky is drawn.
    let water_color = tonemap(hazed(body, to_eye) * globals.eye.w);
    let alpha = clamp(share + (1.0 - share) * mirror, 0.0, 1.0);
    let light = water_color * share * (1.0 - mirror)
        + sky * globals.eye.w * mirror
        + tonemap(glint * globals.eye.w);
    let color = light / max(alpha, 0.0001);
    return vec4<f32>(to_target(color), clamp(alpha + dot(tonemap(glint), LUMA), 0.0, 1.0));
}
