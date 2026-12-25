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
    // w which are not as the sides' is, 2 for the top's and 4 for the bottom's.
    tiles: array<vec4<f32>, 62>,
    // For each material: x, y and z the layers among the maps of the normal maps of the
    // images of its sides, its top and its bottom, or -1 for none; w unused.
    normal_maps: array<vec4<f32>, 62>,
    // The same of their roughness maps.
    rough_maps: array<vec4<f32>, 62>,
    // The same of the maps of how far they are metal.
    metal_maps: array<vec4<f32>, 62>,
    // The same of the maps of how much light they give off.
    glow_maps: array<vec4<f32>, 62>,
    // For each material: x, y and z how much each of the three images is varied across
    // wide ground, or -1 for one moved about so its copies do not show; w unused.
    varied: array<vec4<f32>, 62>,
    // For each material: x how rough it is where no roughness map is read, y how
    // brightly it glows where it is bright red, z how far it reaches over another
    // material where the two meet; w unused.
    surface: array<vec4<f32>, 62>,
    // For each material: the light its sides' image gives off where its glow map is
    // white, as a share of its colour, then its top's, then its bottom's.
    side_light: array<vec4<f32>, 62>,
    top_light: array<vec4<f32>, 62>,
    bottom_light: array<vec4<f32>, 62>,
    // rgb: the water's colour, linear. w: how opaque it is.
    water: vec4<f32>,
    // The water's waves, as `terrain/mod.rs` has them. x: how high the swell rises, in
    // studs. y: how many of its crests there are to a stud. z: how far it has run, in
    // crests. w: how far the ripples are through their loop, 0 to 1.
    waves: vec4<f32>,
    // x: the time in seconds. y: how much the water mirrors. zw: 0.
    moment: vec4<f32>,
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
    // The three corners' materials, each with which of its images the corner shows in
    // its top two bits: 0 the sides', 1 the top's, 2 the bottom's. Then which corner
    // this is with the chunk's level of detail over it.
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
        shown += normalize(-way_to_eye(in.position)) * f32(2u << level);
    }
    out.clip = globals.view_projection * vec4<f32>(shown, 1.0);
    out.world = in.position;
    out.normal = in.normal.xyz;
    out.near = vec3<f32>(
        f32(which == 0u),
        f32(which == 1u),
        f32(which == 2u),
    );
    out.materials = vec3<u32>(
        face_read(in.materials.x),
        face_read(in.materials.y),
        face_read(in.materials.z),
    );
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
const GRASS_SHADE: f32 = 0.45;
const GRASS_SHADE_FAR: f32 = 0.75;

const LUMA = vec3<f32>(0.2126, 0.7152, 0.0722);

// One material at a point: its colour, the slope of its relief, in studs of height for
// each stud along the world's axes, and how rough it is.
struct Sampled {
    color: vec3<f32>,
    slope: vec3<f32>,
    rough: f32,
    // How far it is metal, and the light it gives off.
    metal: f32,
    glow: vec3<f32>,
}

// A corner's material and the face whose image it reads, over it: the sides' where the
// two are alike, so a material with one image all round has nothing to blend.
fn face_read(corner: u32) -> u32 {
    let material = corner & 63u;
    let face = corner >> 6u;
    if ((u32(terrain.tiles[material].w) >> face) & 1u) == 0u {
        return material;
    }
    return corner;
}

// The light one of a material's faces gives off where its glow map is white.
fn face_light(material: u32, face: u32) -> vec3<f32> {
    switch face {
        case 0u { return terrain.side_light[material].rgb; }
        case 1u { return terrain.top_light[material].rgb; }
        default { return terrain.bottom_light[material].rgb; }
    }
}

// Where an image is read at a point: once, or where its copies are moved about, at two
// places, `share` of the second, which change from patch to patch.
struct Spots {
    a: vec2<f32>,
    b: vec2<f32>,
    share: f32,
}

fn spots(at: vec2<f32>, axis: i32, moved: bool) -> Spots {
    if !moved {
        return Spots(at, at, 0.0);
    }
    let which = noise(vec3<f32>(at * 0.7, f32(axis) * 9.0)) * 8.0;
    let low = floor(which);
    let step = vec2<f32>(0.379, 0.617);
    return Spots(
        at + fract(low * step),
        at + fract((low + 1.0) * step),
        smoothstep(0.2, 0.8, fract(which)),
    );
}

fn image_at(layer: i32, at: Spots, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let a = textureSampleGrad(images, images_sampler, at.a, layer, dx, dy).rgb;
    if at.share <= 0.0 {
        return a;
    }
    return mix(a, textureSampleGrad(images, images_sampler, at.b, layer, dx, dy).rgb, at.share);
}

// Maps are read plainly, at the copy whose pixels are as large as the pixel's longer
// side, without the costly filtering across a slant.
fn map_at(layer: f32, at: Spots, level: f32) -> vec2<f32> {
    let a = textureSampleLevel(maps, images_sampler, at.a, i32(layer), level).rg;
    if at.share <= 0.0 {
        return a;
    }
    return mix(a, textureSampleLevel(maps, images_sampler, at.b, i32(layer), level).rg, at.share);
}

// One material at a point: the image of one of its faces, 0 the sides, 1 the top, 2 the
// bottom, laid along each axis, the three blended by `planes`, mixed with a larger copy
// of itself by `far`, times its tint. A face with no image to read is the material's own
// colour. The relief is the image's normal map, laid the same way, and its roughness,
// how far it is metal and the light it gives off its other maps. `at` and its steps are
// in studs.
fn material_at(
    material: u32,
    face: u32,
    planes: vec3<f32>,
    at_studs: array<vec2<f32>, 3>,
    dx_studs: array<vec2<f32>, 3>,
    dy_studs: array<vec2<f32>, 3>,
    far_share: f32,
    detail: f32,
) -> Sampled {
    let surface = terrain.surface[material];
    let layer = i32(terrain.layers[material][face]);
    let relief = terrain.normal_maps[material][face];
    let roughness = terrain.rough_maps[material][face];
    let metalness = terrain.metal_maps[material][face];
    let glows = terrain.glow_maps[material][face];
    let own = terrain.colors[material].rgb;
    if layer < 0 && max(max(relief, roughness), max(metalness, glows)) < 0.0 {
        return Sampled(own, vec3<f32>(0.0), surface.x, 0.0, vec3<f32>(0.0));
    }
    let tint = terrain.tints[material].rgb;
    let span = terrain.tiles[material][face];
    let varied = terrain.varied[material][face];
    let far = far_share * max(varied, 0.0);
    // The relief and the roughness map are not read far off, but the roughness of metal
    // is, as it changes all that metal shows.
    let smoothed = select(detail, 1.0, metalness >= 0.0);
    var color = vec3<f32>(0.0);
    var slope = vec3<f32>(0.0);
    var rough = 0.0;
    var metal = 0.0;
    var glow = 0.0;
    for (var axis = 0; axis < 3; axis++) {
        if planes[axis] <= 0.01 {
            continue;
        }
        let at = at_studs[axis] / span;
        let dx = dx_studs[axis] / span;
        let dy = dy_studs[axis] / span;
        let laid = spots(at, axis, varied < 0.0);
        let level = log2(max(max(length(dx), length(dy)) * 256.0, 1.0));
        var shown = own;
        if layer >= 0 {
            shown = image_at(layer, laid, dx, dy);
            if far > 0.0 {
                // The larger copy is read plainly, at the copy whose pixels are as large
                // as the pixel's longer side: filtering it across the slant costs much
                // and shows little, as it is mostly seen far off.
                let wide = textureSampleLevel(
                    images,
                    images_sampler,
                    at * FAR_SCALE + vec2<f32>(0.31, 0.57),
                    layer,
                    log2(max(max(length(dx), length(dy)) * FAR_SCALE * 512.0, 1.0)),
                ).rgb;
                shown = mix(shown, wide, far);
            }
            shown *= tint;
        }
        color += planes[axis] * shown;

        if metalness >= 0.0 {
            metal += planes[axis] * map_at(metalness, laid, level).r;
        }
        if glows >= 0.0 {
            glow += planes[axis] * map_at(glows, laid, level).r;
        }
        if roughness >= 0.0 && smoothed > 0.0 {
            rough += planes[axis] * mix(surface.x, map_at(roughness, laid, level).r, smoothed);
        } else {
            rough += planes[axis] * surface.x;
        }

        // The relief, from the normal map: none where there is none, as with a variant
        // with no normal map.
        var g = vec2<f32>(0.0);
        if relief >= 0.0 && detail > 0.0 {
            // The lean along the image's width and up its height. At a slant, where
            // reading it plainly blurs it, the relief shows little anyway. Smaller copies
            // lean less, as their pixels' leans even out, so the relief fades with
            // distance as it should.
            let n = map_at(relief, laid, level) * 2.0 - 1.0;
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
    // so the image's own colour stays as it is on the whole. Less the steeper the ground,
    // where seen from above they would draw out into streaks down it.
    let light = face_light(material, face) * glow;
    if planes.y <= 0.01 || varied <= 0.0 || layer < 0 {
        return Sampled(color, slope, rough, metal, color * light);
    }
    let big = textureSampleGrad(
        images,
        images_sampler,
        at_studs[1] / span * MACRO_SCALE + vec2<f32>(0.37, 0.71),
        layer,
        dx_studs[1] / span * MACRO_SCALE,
        dy_studs[1] / span * MACRO_SCALE,
    ).rgb;
    let mean = textureSampleLevel(images, images_sampler, vec2<f32>(0.5), layer, 12.0).rgb;
    let patches = clamp(dot(big, LUMA) / max(dot(mean, LUMA), 0.001), 0.6, 1.4);
    color *= mix(1.0, patches, MACRO_SHARE * varied * planes.y);
    return Sampled(color, slope, rough, metal, color * light);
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
    return mix(haze_light(-to_eye), color, through_haze(length(to_eye)));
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
    // triangle. Two images of one material meet as two materials do.
    let shown = in.materials;
    let m = shown & vec3<u32>(63u);
    var near = in.near;
    let xy = shown.y == shown.x;
    let xz = shown.z == shown.x;
    if xy {
        near.x += near.y;
        near.y = 0.0;
    }
    if xz {
        near.x += near.z;
        near.z = 0.0;
    } else if shown.z == shown.y {
        near.y += near.z;
        near.z = 0.0;
    }
    let present = step(vec3<f32>(0.0001), near);
    // A triangle of one material has nothing to put out of line, and most are.
    var ragged = vec3<f32>(0.0);
    if !xy || !xz {
        ragged = vec3<f32>(
            noise(in.world * 0.6),
            noise(in.world * 0.6 + vec3<f32>(31.0, 17.0, 5.0)),
            noise(in.world * 0.6 + vec3<f32>(11.0, 43.0, 23.0)),
        );
    }
    let reach = vec3<f32>(terrain.surface[m.x].z, terrain.surface[m.y].z, terrain.surface[m.z].z);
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
    let distance = length(way_to_eye(in.world));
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
    var metal = 0.0;
    var given = vec3<f32>(0.0);
    for (var k = 0; k < 3; k++) {
        if near[k] > 0.004 {
            let sampled = material_at(m[k], shown[k] >> 6u, planes, uv, dx, dy, far, detail);
            albedo += near[k] * sampled.color;
            slope += near[k] * sampled.slope;
            rough += near[k] * sampled.rough;
            glow += near[k] * terrain.surface[m[k]].y;
            metal += near[k] * sampled.metal;
            given += near[k] * sampled.glow;
        }
    }
    slope *= detail;
    // Metal shows by what it mirrors: with no mirrored light it is not metal.
    metal *= globals.detail_more.w;
    // Grass ground is in the shade of its blades, which stand on slopes up to 45 degrees,
    // and a little darker past them.
    if terrain.grass.w > 0.0 {
        let grassed = dot(near, vec3<f32>(m == vec3<u32>(0u))) * smoothstep(0.66, 0.76, normal.y);
        let blades_to = globals.detail_more.y;
        var shade = GRASS_SHADE_FAR;
        if distance < blades_to {
            shade = mix(GRASS_SHADE, GRASS_SHADE_FAR, smoothstep(GRASS_THINS * blades_to, blades_to, distance));
        }
        albedo *= mix(1.0, shade, grassed);
    }
    // The relief tips the normal against the way its height rises, along the ground.
    let bumped = normalize(normal - (slope - dot(slope, normal) * normal));

    let to_eye = way_to_eye(in.world);
    let to_eye_unit = normalize(to_eye);
    let lit = lighting(in.world, normal, to_eye, shadow_edges());
    // The light on the relief: the sun's by how the bumped normal faces it, though
    // never where the ground itself is turned away, and the sky's by the same.
    let facing = dot(normal, globals.towards_light.xyz);
    let bump_facing = max(dot(bumped, globals.towards_light.xyz), 0.0);
    let direct = globals.light.rgb * (lit.share * bump_facing * step(0.0, facing));
    let around = all_round(in.world, normal);
    let everywhere = around.rgb + sky_light(bumped) * (globals.surface.x * around.a);
    var color = albedo * (1.0 - metal) * (direct + everywhere * lit.open) + given;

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
    // Metal glints in its own colour.
    let square_on = mix(vec3<f32>(0.04), albedo, metal);
    let fresnel = square_on + (1.0 - square_on) * glance;
    color += direct * (spike * hidden * fresnel);
    let polish = (1.0 - r) * (1.0 - r);
    if polish > 0.01 {
        let edge = pow(1.0 - seen, 5.0);
        let mirrored = sky_light(reflect(-to_eye_unit, bumped)) * (0.04 + 0.5 * edge);
        color += (1.0 - metal) * polish * mirrored * mix(SHADE_MIRRORS, 1.0, lit.share);
    }
    // Metal mirrors the sky in its own colour from any side, as a metal part does; rough
    // metal mirrors so wide a view that it is lit as any other ground is.
    if metal > 0.0 {
        let towards = reflect(-to_eye_unit, bumped);
        let sharp = metal_mirrors(
            albedo,
            sky_light(towards),
            smoothstep(-0.4, 0.1, towards.y),
            pow(1.0 - seen, 5.0),
        );
        let mirrored = mix(sharp, albedo * everywhere, smoothstep(SHARP_METAL, 1.0, a));
        color += metal * mirrored
            * (mix(SHADE_MIRRORS, 1.0, lit.share) * mix(ROOF_MIRRORS, 1.0, around.a));
    }

    // Cracked lava's cracks glow of themselves, as bright in shade as in the sun, in
    // their own colour made deeper, so the glow stays saturated: their light is mostly
    // their own, not the sun's.
    if glow > 0.0 {
        let hot = smoothstep(0.08, 0.3, albedo.r - 2.0 * albedo.g);
        let deep = albedo * albedo / max(max(albedo.r, max(albedo.g, albedo.b)), 0.001);
        color = color * (1.0 - 0.6 * hot) + deep * (glow * hot);
    }

    let local_lit = local_light(in.world, bumped, to_eye_unit, r, in.clip.xy);
    color += albedo * (1.0 - metal) * local_lit.light
        + local_lit.glint * mix(vec3<f32>(1.0), albedo * 12.0, metal);

    color = tonemap(hazed(color, to_eye) * globals.eye.w);
    return vec4<f32>(to_target(color), 1.0);
}

// The water's ripples: images of slopes that tile, which `terrain/mod.rs` makes.
@group(1) @binding(3) var ripple_images: texture_2d_array<f32>;
// The picture's depth where the water is drawn: what lies behind it.
@group(3) @binding(0) var scene_depth: texture_depth_multisampled_2d;
// The picture of what is solid, as the target holds it: what the water mirrors and is
// seen through.
@group(3) @binding(1) var solid: texture_2d<f32>;

// What is solid at a pixel, as a linear colour.
fn solid_at(pixel: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(solid));
    let within = clamp(pixel, vec2<f32>(0.5), size - 0.5);
    let held = textureSampleLevel(solid, images_sampler, within / size, 0.0).rgb;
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
    return ahead_by_depth(stored);
}

// Where a point falls on the screen, in pixels, and how far along the look it is; w
// below 0 when it is behind the eye.
fn on_screen(world: vec3<f32>) -> vec4<f32> {
    let clip = globals.view_projection * vec4<f32>(world, 1.0);
    let size = vec2<f32>(textureDimensions(solid));
    let ndc = clip.xy / max(clip.w, 0.0001);
    let pixel = vec2<f32>((ndc.x * 0.5 + 0.5) * size.x, (0.5 - ndc.y * 0.5) * size.y);
    return vec4<f32>(pixel, ahead_of_eye(world), clip.w);
}

// How long a mirrored ray's first step through the picture is in studs, and how much
// longer each is than the last. The globals say how many it takes.
const MIRROR_FIRST: f32 = 0.4;
const MIRROR_GROWTH: f32 = 1.3;
// How far on the other side of the water's still level a mirrored ray may meet something,
// in studs, so none slips through at the shore.
const MIRROR_LEVEL: f32 = 0.5;

// What the water mirrors along a ray from a point, found in the picture of what is
// solid: rgb its colour, a 1, or 0 where the ray leaves the picture's top, meets nothing or meets what is on the other side of the water's still `level`, so the sky shows
// there instead. `side` is 1 from above the water and -1 from below.
fn mirrored(start: vec3<f32>, way: vec3<f32>, level: f32, side: f32) -> vec4<f32> {
    var stride = MIRROR_FIRST;
    var last = start;
    var at = start;
    for (var i = 0; i < i32(globals.detail.w); i++) {
        at = last + way * stride;
        let seen = on_screen(at);
        if seen.w <= 0.0 || seen.y < 0.0 {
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
            // What it meets must be on the ray's own side of the water's still level:
            // the picture holds the ground under the water too, where a ray that runs
            // into a higher wave would find it.
            if hit.z - solid_ahead(hit.xy) > 0.5 + 0.02 * hit.z || (far.y - level) * side < -MIRROR_LEVEL {
                // Passed behind something in front of where it goes, not into it.
                return vec4<f32>(0.0);
            }
            return vec4<f32>(solid_at(hit.xy), 1.0);
        }
        last = at;
        stride *= MIRROR_GROWTH;
    }
    return vec4<f32>(0.0);
}

// The ripples: for each of their images, how many studs one tile of it spans, which way
// it is turned, in radians, and how steep its slopes are spread, along each side. The
// first image's waves pass a point once in the ripples' loop, the second's twice, and
// so on, so each layer is of shorter waves than the last.
const RIPPLE_LAYERS: i32 = 4;
const RIPPLE_REACH: f32 = 4.0;
const RIPPLE_TILE = array<f32, 4>(46.0, 25.0, 14.3, 7.7);
const RIPPLE_TURN = array<f32, 4>(-0.4, -0.7, -0.3, -0.6);
// How many times each image's waves pass a point while the ripples play once.
const RIPPLE_PASSES = array<f32, 4>(1.0, 2.0, 3.0, 5.0);
const RIPPLE_STEEP = array<f32, 4>(0.105, 0.1, 0.085, 0.06);

// How the ripples tip the water's top at a point, as the slope along X and Z. They play
// in place: none drifts. Each image's smaller copies even it out where a pixel covers
// more than its waves.
fn ripple_slope(at: vec2<f32>) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < RIPPLE_LAYERS; i++) {
        let c = cos(RIPPLE_TURN[i]);
        let s = sin(RIPPLE_TURN[i]);
        let turned = vec2<f32>(c * at.x - s * at.y, s * at.x + c * at.y);
        let held = textureSample(ripple_images, images_sampler, turned / RIPPLE_TILE[i], i) * 2.0 - 1.0;
        let time = 6.2831853 * RIPPLE_PASSES[i] * terrain.waves.w;
        let tilt = held.xy * cos(time) + held.zw * sin(time);
        // Back from the turned layer to the world.
        let back = vec2<f32>(c * tilt.x + s * tilt.y, -s * tilt.x + c * tilt.y);
        slope += back * (RIPPLE_REACH * RIPPLE_STEEP[i]);
    }
    return slope;
}

// Whether water has waves, a mirror and glints, by the detail drawn.
fn water_waves() -> bool {
    return globals.detail_more.z > 0.5;
}

// The swell: one train of waves that runs along -X. How far it lifts the surface at a
// place along X, x, and its slope there, y.
fn swell(x: f32) -> vec2<f32> {
    let tau = 6.2831853;
    let phase = tau * (fract(x * terrain.waves.y) + terrain.waves.z);
    return terrain.waves.x * vec2<f32>(sin(phase), cos(phase) * tau * terrain.waves.y);
}

// The water's corners, lifted by the swell. Every corner moves straight up or down by
// the same rule of where it is, so the surface stays whole and the shore moves as the
// water rises and falls against the ground.
@vertex
fn water_vertex(in: CornerIn) -> CornerOut {
    var lifted = in;
    if water_waves() {
        lifted.position.y += swell(in.position.x).x;
    }
    return corner(lifted);
}

// How much brighter the water's own colour is than ground of that colour.
const WATER_GAIN: f32 = 1.34;
// How much of what is behind gets through water that is wholly clear.
const WATER_CLEAR: f32 = 0.92;
// How far the ripples bend what is seen through the water, in studs for each unit of
// their slope, and how deep it must be to bend it so far.
const REFRACTION: f32 = 8.0;
const REFRACTION_DEPTH: f32 = 4.0;
// How much the water mirrors looked at square on.
const MIRROR_SQUARE: f32 = 0.26;
const MIRROR_SQUARE_BELOW: f32 = 0.15;
// How much of the ripples' slope turns what is mirrored.
const MIRROR_WAVER: f32 = 0.3;
// How sharp the sun's glints are, and how bright where the sun is behind the eye; they
// are up to 50 times as bright where it is ahead, as light that grazes water is.
const GLINT_SHARP: f32 = 1000.0;
// How much steeper the ripples are to the sun than to the eye, and how much more so
// the steeper they are, so glints reach far from the sun's own mirror point.
const GLINT_STEEP: f32 = 1.15;
const GLINT_CREST: f32 = 2.0;
const GLINT: f32 = 3.0;

@fragment
fn water(in: CornerOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Water a mesh with less detail laps over the chunks beside it is not drawn: it
    // would show twice where theirs is drawn too.
    if in.outside > 0.0 {
        discard;
    }
    let to_eye = way_to_eye(in.world);
    let to_eye_unit = normalize(to_eye);
    // The side the eye is on. The water's top is seen from above by an eye that is above
    // it, though the far slope of a wave is turned away from it.
    var flat_normal = normalize(in.normal);
    let top = abs(flat_normal.y) > 0.5;
    let outside = select(front, to_eye.y >= 0.0, top);
    if top {
        flat_normal.y = abs(flat_normal.y);
    }
    let side = select(-1.0, 1.0, outside);
    flat_normal *= side;

    // What is behind, how much water the eye looks through to it, and the water's own
    // colour, lit as the ground is.
    let pixel = in.clip.xy;
    let ahead = dot(-to_eye, globals.eye_look.xyz);
    let lit = lighting(in.world, vec3<f32>(0.0, 1.0, 0.0), to_eye, shadow_edges());
    let around = all_round(in.world, vec3<f32>(0.0, 1.0, 0.0));
    let body = hazed(terrain.water.rgb * WATER_GAIN
        * (lit.direct + (around.rgb + sky_light(vec3<f32>(0.0, 1.0, 0.0)) * (globals.surface.x * around.a)) * lit.open), to_eye);
    let opaque = terrain.water.w;

    // With the least detail, the water is a flat colour over what is behind it.
    if !water_waves() {
        let behind = untonemap(solid_at(pixel));
        return vec4<f32>(to_target(tonemap(mix(behind * WATER_CLEAR, body * globals.eye.w, opaque))), 1.0);
    }

    var normal = flat_normal;
    var calm = flat_normal;
    var lift = 0.0;
    var slope = vec2<f32>(0.0);
    if top {
        let long = swell(in.world.x);
        lift = long.x;
        slope = ripple_slope(in.world.xz);
        normal = normalize(vec3<f32>(-slope.x - long.y, 1.0, -slope.y)) * side;
        calm = normalize(vec3<f32>(-slope.x * MIRROR_WAVER - long.y, 1.0, -slope.y * MIRROR_WAVER)) * side;
    }

    // What is behind the water, bent by the ripples, more where it is deeper, though
    // never to show what stands in front of the water. From below the sky is not seen
    // through the top.
    var bent = pixel;
    if globals.detail.w > 0.0 {
        let through = max(solid_ahead(pixel) - ahead, 0.0) * length(to_eye) / max(ahead, 0.001);
        let moved = slope * (-REFRACTION * min(through / REFRACTION_DEPTH, 1.0));
        bent = on_screen(in.world + vec3<f32>(moved.x, 0.0, moved.y)).xy;
        if solid_ahead(bent) < ahead {
            bent = pixel;
        }
    }
    var behind = untonemap(solid_at(bent));
    if !outside && solid_ahead(bent) > 0.5 * globals.eye_up.w {
        behind = vec3<f32>(0.0);
    }

    // What is mirrored: what stands round the water where the picture holds it, else the
    // sky; a little of it looked at square on and more at a glance.
    let seen = clamp(dot(calm, to_eye_unit), 0.0, 1.0);
    let square = select(MIRROR_SQUARE_BELOW, MIRROR_SQUARE, outside);
    let mirror = terrain.moment.y * (square + (1.0 - square) * pow(1.0 - seen, 5.0));
    var light = body * (opaque * globals.eye.w * (1.0 - 0.7 * mirror))
        + behind * (WATER_CLEAR * (1.0 - opaque) * (1.0 - mirror));
    if mirror > 0.002 {
        var towards = reflect(-to_eye_unit, calm);
        towards.y = abs(towards.y) * side;
        var found = vec4<f32>(0.0);
        if globals.detail.w > 0.0 {
            found = mirrored(in.world, towards, in.world.y - lift, side);
        }
        var round = found.rgb;
        if found.a < 1.0 {
            let sky = sky_seen(towards, 2.0) * mix(SHADE_MIRRORS, 1.0, lit.share) * globals.eye.w;
            round = mix(sky, found.rgb, found.a);
        }
        light += untonemap(round) * mirror;
    }

    // The sun glints off each ripple that is turned to throw it at the eye.
    if outside && lit.share > 0.0 {
        let half_way = normalize(globals.towards_light.xyz + to_eye_unit);
        let tilt = normal.xz * (GLINT_STEEP * (1.0 + GLINT_CREST * length(normal.xz)));
        let steep = normalize(vec3<f32>(tilt.x, normal.y, tilt.y));
        let spread = max(dot(steep, half_way), 0.0);
        let glance = 1.0 + 49.0 * pow(1.0 - max(dot(half_way, to_eye_unit), 0.0), 5.0);
        light += globals.light.rgb * (lit.share * GLINT * glance * pow(spread, GLINT_SHARP) * globals.eye.w);
    }
    return vec4<f32>(to_target(tonemap(light)), 1.0);
}
