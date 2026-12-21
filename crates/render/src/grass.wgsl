// Blades of grass on the tops of the Grass material, near the eye.
//
// Each blade is one instance: where its root is, and four bytes that make it unlike
// its neighbours. Its seven corners are a strip: two at each of three heights and the
// tip. It is coloured from the grass's own top image under its root, so it matches
// the ground it grows from, and it bends with the wind over time.
//
// `terrain.wgsl` is put before this file.

struct BladeIn {
    @builtin(vertex_index) corner: u32,
    @location(0) root: vec3<f32>,
    // x: its rank, which sets how far off it is still drawn. y: which way it turns.
    // z: how tall it is. w: how light it is.
    @location(1) own: vec4<f32>,
}

struct BladeOut {
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
    // How far up the blade the pixel is, 0 at the root and 1 at the tip.
    @location(3) up: f32,
}

// How wide a blade is at its root, in studs, and its width at each of its heights as
// a share of that.
const BLADE_WIDTH: f32 = 0.16;
const BLADE_WIDTHS = array<f32, 4>(1.0, 0.85, 0.55, 0.0);
// The share of a blade's reach over which it shrinks into the ground.
const GRASS_FADE: f32 = 0.3;
// The wind's strength at which grass bends its furthest.
const WIND_FULL: f32 = 40.0;
// How large one gust is along the wind, in studs.
const GUST_STUDS: f32 = 24.0;

// The grass's colour at a root: its top image read coarsely, with the ground's widest
// patches, times its tint; or its own colour with no image.
fn grass_color(root: vec3<f32>) -> vec3<f32> {
    let layers = terrain.layers[0];
    let tiles = terrain.tiles[0];
    var face = 1;
    if layers.y < 0.0 {
        face = 0;
    }
    if layers[face] < 0.0 {
        return terrain.colors[0].rgb;
    }
    let layer = i32(layers[face]);
    let span = tiles[face];
    let at = root.xz / span;
    let color = textureSampleLevel(images, images_sampler, at, layer, 3.0).rgb;
    let big = textureSampleLevel(
        images,
        images_sampler,
        at * MACRO_SCALE + vec2<f32>(0.37, 0.71),
        layer,
        2.0,
    ).rgb;
    let mean = textureSampleLevel(images, images_sampler, vec2<f32>(0.5), layer, 12.0).rgb;
    let patches = clamp(dot(big, LUMA) / max(dot(mean, LUMA), 0.001), 0.6, 1.4);
    return color * mix(1.0, patches, MACRO_SHARE) * terrain.tints[0].rgb;
}

@vertex
fn grass_vertex(in: BladeIn) -> BladeOut {
    var out: BladeOut;
    let length_share = terrain.grass.w;
    let to_root = in.root - globals.eye.xyz;
    let distance = length(to_root);
    // Each blade has its own reach, the first ranked the furthest, and shrinks into the
    // ground over the last part of it, so the grass thins out with no edge.
    let reach = GRASS_REACH * (1.0 - REACH_FALLS * in.own.x);
    let shown = 1.0 - smoothstep(reach * (1.0 - GRASS_FADE), reach, distance);
    let height = length_share * BLADE_STUDS * (0.45 + 0.75 * in.own.z) * shown;

    let level = min(in.corner / 2u, 3u);
    let h = f32(level) / 3.0;
    let side = select(-0.5, 0.5, (in.corner & 1u) == 1u) * BLADE_WIDTHS[level];
    let turn = in.own.y * 6.2831853;
    let across = vec3<f32>(cos(turn), 0.0, sin(turn));
    let facing = vec3<f32>(-across.z, 0.0, across.x);

    // The wind leans the blade steadily and gusts travel along it; with no wind, the
    // blade only stirs a little on its own.
    let time = terrain.waves.z;
    let wind = terrain.grass.xyz;
    let flat_wind = vec2<f32>(wind.x, wind.z);
    let strength = clamp(length(flat_wind) / WIND_FULL, 0.0, 1.0);
    var along = facing.xz;
    if length(flat_wind) > 0.0001 {
        along = normalize(flat_wind);
    }
    let travel = dot(in.root.xz, along) / GUST_STUDS;
    let gust = 0.5 + 0.5 * sin(6.2831853 * (travel - time * (0.25 + 0.6 * strength)) + in.own.w);
    let stir = sin(time * 1.7 + in.own.y * 40.0) * 0.06;
    let lean = strength * (0.25 + 0.45 * gust);
    let bend = vec2<f32>(along * lean + facing.xz * (stir + 0.12 * (in.own.z - 0.5)));
    // The tip moves furthest, and the blade keeps about its length as it bends.
    let sway = bend * (h * h) * height;
    let rise = h * height * (1.0 - 0.45 * min(dot(bend, bend), 1.0));

    let world = in.root + across * (side * BLADE_WIDTH * shown)
        + vec3<f32>(sway.x, rise, sway.y);
    out.world = world;
    out.clip = globals.view_projection * vec4<f32>(world, 1.0);
    // Lit much as the ground under it, turned a little the way the blade faces.
    var normal = facing;
    if dot(normal, globals.eye.xyz - world) < 0.0 {
        normal = -normal;
    }
    out.normal = normalize(vec3<f32>(0.0, 1.0, 0.0) + 0.6 * normal);
    out.color = grass_color(in.root) * (0.8 + 0.4 * in.own.w);
    out.up = h;
    return out;
}

@fragment
fn grass(in: BladeOut) -> @location(0) vec4<f32> {
    let normal = normalize(in.normal);
    let to_eye = globals.eye.xyz - in.world;
    let lit = lighting(in.world, normal, to_eye);
    // Darker near the root, where the blades shade each other.
    let albedo = in.color * mix(0.7, 1.1, in.up);
    var color = albedo * (lit.direct + (globals.ambient.rgb + sky_light(normal) * globals.surface.x) * lit.open);
    color = tonemap(hazed(color, to_eye) * globals.eye.w);
    return vec4<f32>(to_target(color), 1.0);
}
