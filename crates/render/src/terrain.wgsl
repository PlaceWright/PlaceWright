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
    // its bottom, or -1 for none there to read; w unused.
    layers: array<vec4<f32>, 62>,
    // For each material: x, y and z how many studs one tile of each of the three spans;
    // w unused.
    tiles: array<vec4<f32>, 62>,
    // For each material: x, y and z the layers among the maps of the normal maps of the
    // images of its sides, its top and its bottom, or -1 for none; w the layer of its
    // sides' roughness map, or -1.
    maps: array<vec4<f32>, 62>,
    // For each material: x how rough it is where no roughness map is read, y how much
    // its image is varied across wide ground, z how brightly it glows where it is bright
    // red, w how far it reaches over another material where the two meet.
    surface: array<vec4<f32>, 62>,
    // rgb: the water's colour, linear. w: how opaque it is.
    water: vec4<f32>,
    // x: how tall the waves are. y: the waves' clock, in seconds that pass faster for a
    // larger `WaterWaveSpeed` and not at all for 0. z: the time in seconds. w: how much
    // of the sky the water mirrors.
    waves: vec4<f32>,
    // xyz: the wind, in studs a second. w: how long the grass is, 0.1 to 1, or 0 for
    // no grass.
    grass: vec4<f32>,
}

@group(1) @binding(0) var<uniform> terrain: Terrain;
@group(1) @binding(1) var images: texture_2d_array<f32>;
@group(1) @binding(2) var images_sampler: sampler;
// The maps of the material images, as numbers: a normal map's red and green the
// surface's lean along the image's width and up its height, a roughness map's red how
// rough it is.
@group(1) @binding(4) var maps: texture_2d_array<f32>;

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
    return corner(in);
}

fn corner(in: CornerIn) -> CornerOut {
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

// What grass ground under its blades is times, near the eye, and beyond where the
// farthest blades stop, where the field still reads as grass seen from afar.
const GRASS_SHADE: f32 = 0.6;
const GRASS_SHADE_FAR: f32 = 0.75;

const LUMA = vec3<f32>(0.2126, 0.7152, 0.0722);

// One material at a point: its colour, the slope of its relief, in studs of height for
// each stud along the world's axes, and how rough it is.
struct Sampled {
    color: vec3<f32>,
    slope: vec3<f32>,
    rough: f32,
}

// One material at a point: each face's image laid along its axis, the three blended by
// `planes`, mixed with a larger copy of itself by `far`, times its tint. Looking along Y
// it is the top's image where the ground faces up and the bottom's where it faces down;
// along X and Z the sides'. A face with no image to read is the material's own colour.
// The relief is the image's normal map, laid the same way, and its roughness its
// roughness map. `at` and its steps are in studs.
fn material_at(
    material: u32,
    planes: vec3<f32>,
    up: f32,
    at_studs: array<vec2<f32>, 3>,
    dx_studs: array<vec2<f32>, 3>,
    dy_studs: array<vec2<f32>, 3>,
    far_share: f32,
    detail: f32,
) -> Sampled {
    let tint = terrain.tints[material].rgb;
    let own = terrain.colors[material].rgb;
    let layers = terrain.layers[material];
    let tiles = terrain.tiles[material];
    let mapped = terrain.maps[material];
    let surface = terrain.surface[material];
    let far = far_share * surface.y;
    var color = vec3<f32>(0.0);
    var slope = vec3<f32>(0.0);
    var rough = 0.0;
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
            rough += planes[axis] * surface.x;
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

        // Roughness changes little across a pixel: read plainly, at the copy whose
        // pixels are as large as the pixel's longer side.
        if mapped.w >= 0.0 && detail > 0.0 {
            let level = log2(max(max(length(dx), length(dy)) * 256.0, 1.0));
            let read = textureSampleLevel(maps, images_sampler, at, i32(mapped.w), level).r;
            rough += planes[axis] * mix(surface.x, read, detail);
        } else {
            rough += planes[axis] * surface.x;
        }

        // The relief, from the normal map: none where there is none, as with a variant
        // with no normal map.
        var g = vec2<f32>(0.0);
        if mapped[face] >= 0.0 && detail > 0.0 {
            // The lean along the image's width and up its height, read plainly, without
            // the costly filtering across a slant, at the copy whose pixels are as large
            // as the pixel's longer side: at a slant, where that blurs it, the relief
            // shows little anyway. Smaller copies lean less, as their pixels' leans even
            // out, so the relief fades with distance as it should.
            let level = log2(max(max(length(dx), length(dy)) * 256.0, 1.0));
            let n = textureSampleLevel(maps, images_sampler, at, i32(mapped[face]), level).rg * 2.0 - 1.0;
            let out = sqrt(max(1.0 - dot(n, n), 0.09));
            // Rows run down the image, up its height.
            g = vec2<f32>(-n.x, n.y) / out;
        }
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
    return Sampled(color * mix(1.0, patches, MACRO_SHARE * surface.y), slope, rough);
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
const BLEND_EDGE: f32 = 0.3;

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

fn lighting(world: vec3<f32>, normal: vec3<f32>, to_eye: vec3<f32>, edges: bool) -> Lighting {
    let towards_light = globals.towards_light.xyz;
    let facing = max(dot(normal, towards_light), 0.0);
    var out = Lighting(vec3<f32>(0.0), vec3<f32>(1.0), 0.0);
    if facing > 0.0 {
        let ahead = dot(-to_eye, globals.eye_look.xyz);
        out.share = lit_share(world, normal, facing, ahead, edges);
        out.open = mix(SHADE_KEEPS, vec3<f32>(1.0), out.share);
    }
    out.direct = globals.light.rgb * (facing * out.share);
    return out;
}

@fragment
fn ground(in: CornerOut) -> @location(0) vec4<f32> {
    let normal = normalize(in.normal);

    // Each material's share: how near the pixel is to the corners that have it, raised
    // by how far it reaches, put out of line by a little noise and then sharpened, so
    // where two materials meet is a narrow, ragged edge, not a fade over the whole
    // triangle.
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
    // A triangle of one material has nothing to put out of line, and most are.
    var ragged = vec3<f32>(0.0);
    if m.x != m.y || m.x != m.z {
        ragged = vec3<f32>(
            noise(in.world * 0.6),
            noise(in.world * 0.6 + vec3<f32>(31.0, 17.0, 5.0)),
            noise(in.world * 0.6 + vec3<f32>(11.0, 43.0, 23.0)),
        );
    }
    let reach = vec3<f32>(terrain.surface[m.x].w, terrain.surface[m.y].w, terrain.surface[m.z].w);
    let raised = (near + reach + BLEND_RAGGED * ragged) * present;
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
    // How much of the relief and the roughness map show.
    // They fade out between two distances, past which neither is read: a pixel there
    // covers much of the relief, and the maps cost most where the most ground is seen.
    var detail = 0.0;
    if distance < globals.detail.z {
        detail = 1.0 - smoothstep(globals.detail.y, globals.detail.z, distance);
    }

    var albedo = vec3<f32>(0.0);
    var slope = vec3<f32>(0.0);
    var rough = 0.0;
    var glow = 0.0;
    for (var k = 0; k < 3; k++) {
        if near[k] > 0.004 {
            let sampled = material_at(m[k], planes, normal.y, uv, dx, dy, far, detail);
            albedo += near[k] * sampled.color;
            slope += near[k] * sampled.slope;
            rough += near[k] * sampled.rough;
            glow += near[k] * terrain.surface[m[k]].z;
        }
    }
    slope *= detail;
    // Grass ground is in the shade of its blades, and a little darker past them.
    if terrain.grass.w > 0.0 {
        let grassed = dot(near, vec3<f32>(m == vec3<u32>(0u))) * smoothstep(0.4, 0.6, normal.y);
        let blades_to = globals.detail_more.y;
        var shade = GRASS_SHADE_FAR;
        if distance < blades_to {
            shade = mix(GRASS_SHADE, GRASS_SHADE_FAR, smoothstep(GRASS_THINS * blades_to, blades_to, distance));
        }
        albedo *= mix(1.0, shade, grassed);
    }
    // The relief tips the normal against the way its height rises, along the ground.
    let bumped = normalize(normal - (slope - dot(slope, normal) * normal));

    let to_eye = globals.eye.xyz - in.world;
    let to_eye_unit = normalize(to_eye);
    let lit = lighting(in.world, normal, to_eye, shadow_edges());
    // The light on the relief: the sun's by how the bumped normal faces it, though
    // never where the ground itself is turned away, and the sky's by the same.
    let facing = dot(normal, globals.towards_light.xyz);
    let bump_facing = max(dot(bumped, globals.towards_light.xyz), 0.0);
    let direct = globals.light.rgb * (lit.share * bump_facing * step(0.0, facing));
    var color = albedo * (direct + (globals.ambient.rgb + sky_light(bumped) * globals.surface.x) * lit.open);

    // Every material glints in the light by how rough it is, on its relief: a smooth one
    // sharply, a rough one faintly and broadly. A smooth one mirrors a little of the sky.
    let towards_light = globals.towards_light.xyz;
    let half_way = normalize(towards_light + to_eye_unit);
    let r = clamp(rough, 0.05, 1.0);
    let a = r * r;
    let spread = max(dot(bumped, half_way), 0.0);
    let lobe = spread * spread * (a * a - 1.0) + 1.0;
    let spike = a * a / (3.14159265 * lobe * lobe);
    let seen = max(dot(bumped, to_eye_unit), 0.0001);
    let k = a * 0.5;
    let hidden = 0.25 / ((bump_facing * (1.0 - k) + k) * (seen * (1.0 - k) + k));
    let glance = pow(1.0 - max(dot(half_way, to_eye_unit), 0.0), 5.0);
    let fresnel = 0.04 + 0.96 * glance;
    color += direct * (spike * hidden * fresnel);
    let polish = (1.0 - r) * (1.0 - r);
    if polish > 0.01 {
        let edge = pow(1.0 - seen, 5.0);
        let mirrored = sky_light(reflect(-to_eye_unit, bumped)) * (0.04 + 0.5 * edge);
        color += polish * mirrored * mix(SHADE_MIRRORS, 1.0, lit.share);
    }

    // Cracked lava's cracks glow of themselves, as bright in shade as in the sun, in
    // their own colour made deeper, so the glow stays saturated: their light is mostly
    // their own, not the sun's.
    if glow > 0.0 {
        let hot = smoothstep(0.08, 0.3, albedo.r - 2.0 * albedo.g);
        let deep = albedo * albedo / max(max(albedo.r, max(albedo.g, albedo.b)), 0.001);
        color = color * (1.0 - 0.6 * hot) + deep * (glow * hot);
    }

    color = tonemap(hazed(color, to_eye) * globals.eye.w);
    return vec4<f32>(to_target(color), 1.0);
}

// The water's waves: slopes that tile, which `terrain.rs` makes.
@group(1) @binding(3) var wave_image: texture_2d<f32>;
// The picture's depth where the water is drawn: what lies behind it.
@group(3) @binding(0) var scene_depth: texture_depth_multisampled_2d;
// The picture of what is solid, as the target holds it: what the water mirrors and is
// seen through.
@group(3) @binding(1) var solid: texture_2d<f32>;

// What is solid at a pixel, as a linear colour.
fn solid_at(pixel: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(solid));
    let held = textureSampleLevel(solid, images_sampler, pixel / size, 0.0).rgb;
    if globals.ambient.w > 0.5 {
        return decode_srgb(held);
    }
    return held;
}

// How far along the look the solid picture's nearest point at a pixel is.
fn solid_ahead(pixel: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let at = clamp(vec2<i32>(pixel), vec2<i32>(0), size - 1);
    let stored = textureLoad(scene_depth, at, 0);
    return NEAR * FAR / ((FAR - NEAR) * stored + NEAR);
}

// Where a point falls on the screen, in pixels, and how far along the look it is; w
// below 0 when it is behind the eye.
fn on_screen(world: vec3<f32>) -> vec4<f32> {
    let clip = globals.view_projection * vec4<f32>(world, 1.0);
    let size = vec2<f32>(textureDimensions(solid));
    let ndc = clip.xy / max(clip.w, 0.0001);
    let pixel = vec2<f32>((ndc.x * 0.5 + 0.5) * size.x, (0.5 - ndc.y * 0.5) * size.y);
    return vec4<f32>(pixel, dot(world - globals.eye.xyz, globals.eye_look.xyz), clip.w);
}

// How long a mirrored ray's first step through the picture is in studs, and how much
// longer each is than the last. The globals say how many it takes.
const MIRROR_FIRST: f32 = 0.4;
const MIRROR_GROWTH: f32 = 1.3;

// What the water mirrors along a ray from a point, found in the picture of what is
// solid: rgb its colour, a how sure, 0 where the ray leaves the picture, meets nothing
// or meets what is below `level`, so the sky shows there instead.
fn mirrored(start: vec3<f32>, way: vec3<f32>, level: f32) -> vec4<f32> {
    var stride = MIRROR_FIRST;
    var last = start;
    var at = start;
    for (var i = 0; i < i32(globals.detail.w); i++) {
        at = last + way * stride;
        let seen = on_screen(at);
        let size = vec2<f32>(textureDimensions(solid));
        if seen.w <= 0.0 || any(seen.xy < vec2<f32>(0.0)) || any(seen.xy >= size) {
            return vec4<f32>(0.0);
        }
        let gap = seen.z - solid_ahead(seen.xy);
        if gap > 0.0 {
            // Halved back and forth to where it meets.
            var near = last;
            var far = at;
            for (var j = 0; j < 4; j++) {
                let mid = (near + far) * 0.5;
                let m = on_screen(mid);
                if m.z > solid_ahead(m.xy) {
                    far = mid;
                } else {
                    near = mid;
                }
            }
            let hit = on_screen(far);
            // What it meets must be above the water's still level: the picture holds
            // the ground under the water too, where a ray that runs into a higher
            // wave would find it.
            if hit.z - solid_ahead(hit.xy) > 0.5 + 0.02 * hit.z || far.y < level {
                // Passed behind something in front of where it goes, not into it.
                return vec4<f32>(0.0);
            }
            // Fades out towards the picture's sides.
            let inside = min(min(hit.x, size.x - hit.x), min(hit.y, size.y - hit.y)) / (0.08 * size.y);
            return vec4<f32>(solid_at(hit.xy), clamp(inside, 0.0, 1.0));
        }
        last = at;
        stride *= MIRROR_GROWTH;
    }
    return vec4<f32>(0.0);
}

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

// The long waves that move the surface itself up and down: for each train, its length
// in studs, the way it runs over X and Z, and how often it passes a point each second
// of the waves' clock. `terrain.rs` holds the same numbers in `SWELL`.
const SWELL_LENGTH = array<f32, 3>(40.0, 55.0, 70.0);
const SWELL_WAY = array<vec2<f32>, 3>(vec2<f32>(0.8, 0.6), vec2<f32>(-0.28, 0.96), vec2<f32>(-0.6, -0.8));
const SWELL_OFTEN = array<f32, 3>(0.36, 0.31, 0.27);
// How tall each train is, in studs, for each step of `WaterWaveSize`.
const SWELL_HEIGHT: f32 = 0.6;

// How far the swell lifts the surface at a point, x, and its slope along X and Z, yz.
fn swell(at: vec2<f32>, size: f32, clock: f32) -> vec3<f32> {
    let tau = 6.2831853;
    var out = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        let way = SWELL_WAY[i];
        let phase = tau * (dot(at, way) / SWELL_LENGTH[i] - SWELL_OFTEN[i] * clock);
        out += vec3<f32>(sin(phase), way * (cos(phase) * tau / SWELL_LENGTH[i]));
    }
    return out * SWELL_HEIGHT * size;
}

// The water's corners, lifted by the swell. Every corner moves straight up or down by
// the same rule of where it is, so the surface stays whole and the shore moves as the
// water rises and falls against the ground.
@vertex
fn water_vertex(in: CornerIn) -> CornerOut {
    var lifted = in;
    lifted.position.y += swell(in.position.xz, terrain.waves.x, terrain.waves.y).x;
    return corner(lifted);
}

// How many studs deep a water of `WaterTransparency` t lets 1 - t of the light through:
// thinner is clearer, deeper is darker.
const WATER_DEPTH: f32 = 5.0;
// How many studs deep the water must be before its edge stops fading.
const SHORE: f32 = 0.6;
// How far the ripples bend what is seen through the water, as a share of the
// picture's height for each unit of their tilt.
const REFRACTION: f32 = 0.08;
// How much of the ripples' tilt bends the mirrored ray.
const MIRROR_WAVER: f32 = 0.2;
// How much of the sky the water mirrors looked at square on.
const MIRROR_SQUARE: f32 = 0.35;

// The sun caught by the steep sides of small ripples, as points of light that come
// and go: how much of each pixel shines. A cell of the surface `GLITTER_CELL` studs
// across holds at most one point, and it shines in turn, as often as the share of the
// surface tipped to send the sun to the eye allows: few where the sun's mirror image
// is far off, many near it. Where a pixel covers more than a point, the points are
// evened out into their mean, so far water does not flicker.
const GLITTER_CELL: f32 = 2.0;
// How steep the ripples that catch the sun are, as the spread of their slopes.
const GLITTER_SLOPE: f32 = 0.6;
// How many cells shine at once, at most, and how wide a point is, in studs.
const GLITTER_SHARE: f32 = 0.9;
const GLITTER_RADIUS: f32 = 0.25;
// How many times longer than wide a point is.
const GLITTER_LONG: f32 = 2.5;
// How many pixels wide a point is at most, half way across.
const GLITTER_PIXELS: f32 = 4.0;
// How bright a point is, for each unit of the sun's light.
const GLITTER_BRIGHT: f32 = 3.0;

fn glitter(at: vec2<f32>, across: vec2<f32>, tilt: f32, clock: f32, footprint: f32) -> f32 {
    // Close by, a point is a few pixels across, not larger.
    let radius = min(GLITTER_RADIUS, footprint * GLITTER_PIXELS);
    let chance = exp(-tilt * tilt / (GLITTER_SLOPE * GLITTER_SLOPE)) * GLITTER_SHARE;
    let scaled = at / GLITTER_CELL;
    let cell = floor(scaled);
    let c = vec3<i32>(i32(cell.x), 0, i32(cell.y));
    let spot = vec2<f32>(hash(c + vec3<i32>(0, 1, 0)), hash(c + vec3<i32>(0, 2, 0))) * 0.6 + 0.2;
    let phase = hash(c + vec3<i32>(0, 3, 0));
    let pulse = pow(max(sin(6.2831853 * (clock * 0.8 + phase)), 0.0), 2.0);
    let lit = step(hash(c), chance);
    // A point is a short dash, the length of a ripple's crest, lying across the look.
    let off = (scaled - cell - spot) * GLITTER_CELL;
    let r = length(vec2<f32>(dot(off, across) / GLITTER_LONG, dot(off, vec2<f32>(-across.y, across.x))));
    // Each point as bright as its own, from a third to all.
    let bright = 0.35 + 0.65 * hash(c + vec3<i32>(0, 4, 0));
    let point = (1.0 - smoothstep(radius * 0.2, radius, r)) * lit * pulse * bright;
    // The mean over many cells: the share lit, the share of a cell a point covers, and
    // the mean of the pulse.
    let mean = chance * 3.14159 * GLITTER_RADIUS * GLITTER_RADIUS * GLITTER_LONG * 0.55
        / (GLITTER_CELL * GLITTER_CELL) * 0.25 * 0.675;
    return mix(point, mean, smoothstep(0.7, 2.0, footprint / GLITTER_RADIUS));
}

@fragment
fn water(in: CornerOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // How many studs of the surface a pixel spans, the shorter way.
    let footprint = min(length(dpdx(in.world.xz)), length(dpdy(in.world.xz)));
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
        let clock = terrain.waves.y;
        let slope = wave_slope(in.world.xz, clock) * (0.05 + 0.35 * terrain.waves.x)
            + swell(in.world.xz, terrain.waves.x, clock).yz;
        normal = normalize(vec3<f32>(-slope.x, 1.0, -slope.y) * sign(flat_normal.y));
    }

    // The water's own colour, lit as the ground is.
    let lit = lighting(in.world, vec3<f32>(0.0, 1.0, 0.0), to_eye, shadow_edges());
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

    // What is mirrored: the sky's blue looked at from any way, and more at a glance,
    // where what stands round the water is mirrored too; and the sun's glint off each
    // wave. None shows where the water is in shadow.
    let glance = terrain.waves.w * edge * (1.0 - MIRROR_SQUARE) * pow(1.0 - seen, 5.0);
    let mirror = terrain.waves.w * edge * MIRROR_SQUARE + glance;
    // The mirrored ray is bent less than the ripples tip the light, so what it finds
    // wavers rather than breaks up.
    var towards = reflect(-to_eye_unit, normalize(mix(flat_normal, normal, MIRROR_WAVER)));
    towards.y = abs(towards.y);
    let sky = sky_seen(towards) * mix(SHADE_MIRRORS, 1.0, lit.share) * globals.eye.w;
    var seen_round = sky;
    if glance > 0.004 && globals.detail.w > 0.0 {
        let level = in.world.y - swell(in.world.xz, terrain.waves.x, terrain.waves.y).x;
        let found = mirrored(in.world, towards, level);
        seen_round = mix(sky, found.rgb, found.a);
    }
    let half_way = normalize(globals.towards_light.xyz + to_eye_unit);
    let spread = max(dot(normal, half_way), 0.0);
    let sharp = 3000.0;
    // How far the surface, without its ripples, must tip to send the sun to the eye.
    let calm = max(dot(half_way, flat_normal), 0.01);
    let tilt = sqrt(max(1.0 - calm * calm, 0.0)) / calm;
    let across = normalize(vec2<f32>(-to_eye_unit.z, to_eye_unit.x) + vec2<f32>(0.0001, 0.0));
    let points = glitter(in.world.xz, across, tilt, terrain.waves.y, footprint);
    let glint = globals.light.rgb * (lit.share * terrain.waves.w * edge
        * (pow(spread, sharp) * (sharp + 8.0) / 25.13 * 0.006 + pow(spread, 200.0) * 0.03
            + points * GLITTER_BRIGHT));

    // Mixed as the picture shows it: the water's lit colour brought to the screen as
    // the ground is, and the sky as the sky is drawn.
    let water_color = tonemap(hazed(body, to_eye) * globals.eye.w);
    let alpha = clamp(share + (1.0 - share) * mirror, 0.0, 1.0);
    let light = water_color * share * (1.0 - mirror)
        + sky * (mirror - glance) + seen_round * glance
        + tonemap(glint * globals.eye.w);
    // What is behind shows through the rest, bent by the ripples where the water is
    // deep enough, though never to show what stands in front of the water.
    let pixel = in.clip.xy;
    var bent = pixel + (normal.xz - flat_normal.xz) * REFRACTION
        * f32(textureDimensions(solid).y) * clamp(through / 4.0, 0.0, 1.0);
    if solid_ahead(bent) < ahead {
        bent = pixel;
    }
    let seen_through = solid_at(bent);
    return vec4<f32>(to_target(light + (1.0 - alpha) * seen_through), 1.0);
}
