// Voxel terrain: the ground, and the water drawn over it.
//
// Every corner carries the materials of its triangle's three corners and which of the
// three it is, so a pixel knows how far it is from each and blends their images. Each
// image is laid along the three axes and blended by the way the ground faces.
//
// `globals.wgsl` and `lit.wgsl` are put before this file.

struct Terrain {
    // For each material: what its image is multiplied by, linear; w is 1 if its image
    // is there to read, and 0 if the material is drawn in that colour alone.
    tints: array<vec4<f32>, 21>,
    // rgb: the water's colour, linear. w: how opaque it is.
    water: vec4<f32>,
    // x: how tall the waves are. y: how fast they move. z: the time in seconds. w:
    // how much of the sky the water mirrors.
    waves: vec4<f32>,
    // x: how many studs one tile of a material's image spans.
    tile: vec4<f32>,
}

@group(1) @binding(0) var<uniform> terrain: Terrain;
@group(1) @binding(1) var images: texture_2d_array<f32>;
@group(1) @binding(2) var images_sampler: sampler;

struct CornerIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    // The three corners' materials, and which corner this is.
    @location(2) materials: vec4<u32>,
}

struct CornerOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // How near the pixel is to each of the triangle's corners.
    @location(2) near: vec3<f32>,
    @location(3) @interpolate(flat) materials: vec3<u32>,
}

@vertex
fn vertex(in: CornerIn) -> CornerOut {
    var out: CornerOut;
    out.clip = globals.view_projection * vec4<f32>(in.position, 1.0);
    out.world = in.position;
    out.normal = in.normal.xyz;
    out.near = vec3<f32>(
        f32(in.materials.w == 0u),
        f32(in.materials.w == 1u),
        f32(in.materials.w == 2u),
    );
    out.materials = in.materials.xyz;
    return out;
}

// One material's colour at a point: its image laid along each axis, the three blended
// by `planes`, times its tint.
fn material_color(
    material: u32,
    planes: vec3<f32>,
    uv: array<vec2<f32>, 3>,
    dx: array<vec2<f32>, 3>,
    dy: array<vec2<f32>, 3>,
) -> vec3<f32> {
    let tint = terrain.tints[material];
    if tint.w < 0.5 {
        return tint.rgb;
    }
    var color = vec3<f32>(0.0);
    for (var axis = 0; axis < 3; axis++) {
        if planes[axis] > 0.01 {
            color += planes[axis] * textureSampleGrad(
                images,
                images_sampler,
                uv[axis],
                i32(material),
                dx[axis],
                dy[axis],
            ).rgb;
        }
    }
    // The same image far larger, seen from above, brightens and darkens it a little
    // over wide patches, so its tiles do not show as a grid from afar. Its mean, the
    // smallest copy, leaves the image's own colour as it is on the whole.
    let big = textureSampleGrad(
        images,
        images_sampler,
        uv[1] * MACRO_SCALE + vec2<f32>(0.37, 0.71),
        i32(material),
        dx[1] * MACRO_SCALE,
        dy[1] * MACRO_SCALE,
    ).rgb;
    let mean = textureSampleLevel(images, images_sampler, vec2<f32>(0.5), i32(material), 12.0).rgb;
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    let wide = clamp(dot(big, luma) / max(dot(mean, luma), 0.001), 0.6, 1.4);
    return color * tint.rgb * mix(1.0, wide, MACRO_SHARE);
}

// How much smaller the image is laid for its wide patches, and how much they show.
const MACRO_SCALE: f32 = 0.19;
const MACRO_SHARE: f32 = 0.5;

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

// How smooth a material is, 0 to 1: ice is glassy, glacier a little less, and every
// other material matte.
fn smoothness(material: u32) -> f32 {
    if material == 16u {
        return 0.85;
    }
    if material == 7u {
        return 0.6;
    }
    return 0.0;
}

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

    // The image laid along each axis, as seen looking along it, upright on the sides.
    let span = terrain.tile.x;
    let w = in.world / span;
    let wdx = dpdx(in.world) / span;
    let wdy = dpdy(in.world) / span;
    let uv = array<vec2<f32>, 3>(vec2<f32>(w.z, -w.y), vec2<f32>(w.x, w.z), vec2<f32>(w.x, -w.y));
    let dx = array<vec2<f32>, 3>(vec2<f32>(wdx.z, -wdx.y), vec2<f32>(wdx.x, wdx.z), vec2<f32>(wdx.x, -wdx.y));
    let dy = array<vec2<f32>, 3>(vec2<f32>(wdy.z, -wdy.y), vec2<f32>(wdy.x, wdy.z), vec2<f32>(wdy.x, -wdy.y));
    var planes = pow(abs(normal), vec3<f32>(4.0));
    planes /= planes.x + planes.y + planes.z;

    var albedo = vec3<f32>(0.0);
    var gloss = 0.0;
    for (var k = 0; k < 3; k++) {
        if near[k] > 0.004 {
            albedo += near[k] * material_color(m[k], planes, uv, dx, dy);
            gloss += near[k] * smoothness(m[k]);
        }
    }

    let to_eye = globals.eye.xyz - in.world;
    let to_eye_unit = normalize(to_eye);
    let lit = lighting(in.world, normal, to_eye);
    var color = albedo * (lit.direct + (globals.ambient.rgb + sky_light(normal) * globals.surface.x) * lit.open);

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

// How the waves tip the water's top at a point, as the slope along X and Z.
fn wave_slope(at: vec2<f32>, time: f32) -> vec2<f32> {
    // Eight trains of waves, of different lengths, running different ways, so that
    // together they show no lines.
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let angle = f32(i) * 2.39996323 + 0.4;
        let direction = vec2<f32>(cos(angle), sin(angle));
        let wave_length = 7.0 * pow(0.78, f32(i));
        let k = 6.2831853 / wave_length;
        // Longer waves run faster, as on water.
        let phase = dot(direction, at) * k - time * sqrt(k) * 1.6 + f32(i) * 1.7;
        // A wave's slope is the same for every length: its height grows with it.
        slope += direction * cos(phase);
    }
    return slope * 0.14;
}

@fragment
fn water(in: CornerOut) -> @location(0) vec4<f32> {
    let flat_normal = normalize(in.normal);
    let to_eye = globals.eye.xyz - in.world;
    let to_eye_unit = normalize(to_eye);

    // Waves move over the top and fade out where a pixel covers more than the
    // shortest of them.
    var normal = flat_normal;
    let pixel = max(length(dpdx(in.world)), length(dpdy(in.world)));
    let shown = 1.0 - smoothstep(0.3, 1.5, pixel);
    if flat_normal.y > 0.5 && shown > 0.0 {
        let time = terrain.waves.z * (0.2 + 0.08 * terrain.waves.y);
        let slope = wave_slope(in.world.xz, time) * (terrain.waves.x * 2.0 * shown);
        normal = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    }

    let lit = lighting(in.world, flat_normal, to_eye);
    let body = terrain.water.rgb
        * (lit.direct + (globals.ambient.rgb + sky_light(flat_normal) * globals.surface.x) * lit.open);

    // The sky mirrored, more of it at a glance, and the light's glint.
    let seen = max(dot(normal, to_eye_unit), 0.0);
    let mirror = terrain.waves.w * (0.02 + 0.98 * pow(1.0 - seen, 5.0));
    let towards = reflect(-to_eye_unit, normal);
    let sky = sky_light(vec3<f32>(towards.x, abs(towards.y), towards.z));
    let glint = globals.light.rgb * (lit.share * terrain.waves.w
        * pow(max(dot(towards, globals.towards_light.xyz), 0.0), 400.0) * 40.0);

    // What is behind the water shows through the share of it that is clear and not
    // mirrored. The rest is the water's own colour, the sky mirrored and the glint.
    let opaque = terrain.water.w;
    let alpha = clamp(opaque + (1.0 - opaque) * mirror, 0.0, 1.0);
    let light = body * opaque * (1.0 - mirror) + sky * mirror + glint;
    var color = light / max(alpha, 0.0001);
    color = tonemap(hazed(color, to_eye) * globals.eye.w);
    return vec4<f32>(to_target(color), alpha);
}
