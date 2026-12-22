// Blades of grass on the tops of the Grass material.
//
// Each blade is one instance: where its root is, and four bytes that make it unlike
// its neighbours. Its seven corners are a strip: two at each of three heights and the
// tip. It is coloured from the grass's colour, yellower, with the patches of the
// grass's top image under its root, and it leans its own way and bends with the wind
// over time. It is lit at its corners, not at each pixel: blades cover much of the
// picture many times over, and the light, with the sun's shadow, changes little
// across one.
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
    // The colour seen, lit, hazed and tonemapped.
    @location(0) color: vec3<f32>,
}

// How wide a blade is at its root, in studs, and its width at each of its heights as
// a share of that.
const BLADE_WIDTH: f32 = 0.4;
const BLADE_WIDTHS = array<f32, 4>(1.0, 0.66, 0.33, 0.0);
// The share of a blade's reach over which it shrinks into the ground.
const GRASS_FADE: f32 = 0.3;
// How many times wider a blade is at most far off, where fewer are drawn.
const FAR_WIDEN: f32 = 3.0;
// The wind's strength at which grass bends its furthest.
const WIND_FULL: f32 = 40.0;
// How large one gust is along the wind, in studs.
const GUST_STUDS: f32 = 24.0;
// What the grass's colour is times for its blades, linear: yellower than the ground,
// from the greenest blades to the yellowest.
const BLADE_GREEN = vec3<f32>(0.7, 0.62, 0.42);
const BLADE_YELLOW = vec3<f32>(0.86, 0.64, 0.36);

// The grass's widest patches at a root, from the top image's brightness against its
// mean, or 1 with no image.
fn grass_patches(root: vec3<f32>) -> f32 {
    let layers = terrain.layers[0];
    let tiles = terrain.tiles[0];
    var face = 1;
    if layers.y < 0.0 {
        face = 0;
    }
    if layers[face] < 0.0 {
        return 1.0;
    }
    let layer = i32(layers[face]);
    let at = root.xz / tiles[face];
    let big = textureSampleLevel(
        images,
        images_sampler,
        at * MACRO_SCALE + vec2<f32>(0.37, 0.71),
        layer,
        2.0,
    ).rgb;
    let near = textureSampleLevel(images, images_sampler, at, layer, 4.0).rgb;
    let mean = textureSampleLevel(images, images_sampler, vec2<f32>(0.5), layer, 12.0).rgb;
    let patches = clamp(dot(big, LUMA) / max(dot(mean, LUMA), 0.001), 0.6, 1.4);
    let spots = clamp(dot(near, LUMA) / max(dot(mean, LUMA), 0.001), 0.7, 1.3);
    return mix(1.0, patches, MACRO_SHARE) * mix(1.0, spots, 0.5);
}

@vertex
fn grass_vertex(in: BladeIn) -> BladeOut {
    var out: BladeOut;
    // Three more numbers from 0 to 1 of the blade's own, from the four it has.
    let lean_own = fract(in.own.y * 17.31 + in.own.z * 5.73);
    let way_own = fract(in.own.w * 11.71 + in.own.x * 3.37);
    let hue_own = fract(in.own.y * 9.73 + in.own.w * 3.31);

    let to_root = in.root - globals.eye.xyz;
    let distance = length(to_root);
    // Each blade has its own reach by its rank: the first ranked the furthest, so the
    // share drawn falls as the distance grows. It shrinks into the ground over the last
    // part of its reach, so the grass thins out with no edge.
    let rank = (in.own.x * 255.0 + 0.5) / 256.0;
    let reach = min(GRASS_FULL / rank, GRASS_REACH * mix(GRASS_THINS, 1.0, fract(in.own.w * 5.31 + in.own.z * 2.17)));
    let shown = 1.0 - smoothstep(reach * (1.0 - GRASS_FADE), reach, distance);
    let length_share = 0.4 + 0.6 * terrain.grass.w;
    let height = length_share * BLADE_STUDS * (0.35 + 0.65 * in.own.z) * shown;
    // Wider far off, where fewer blades are drawn, so the field still reads as grass.
    let widen = clamp(sqrt(distance / GRASS_FULL), 1.0, FAR_WIDEN);
    let width = BLADE_WIDTH * (0.7 + 0.6 * way_own) * widen * shown;

    let level = min(in.corner / 2u, 3u);
    let h = f32(level) / 3.0;
    let side = select(-0.5, 0.5, (in.corner & 1u) == 1u) * BLADE_WIDTHS[level];
    let turn = in.own.y * 6.2831853;
    let across = vec3<f32>(cos(turn), 0.0, sin(turn));
    let facing = vec3<f32>(-across.z, 0.0, across.x);

    // Each blade leans its own way, mostly over its face, some far; the wind leans it
    // the way it blows and gusts travel along it; with no wind, the blade only stirs a
    // little on its own.
    let way = (way_own - 0.5) * 2.4;
    let own_lean = (facing.xz * cos(way) + across.xz * sin(way)) * (0.2 + 1.1 * lean_own * lean_own);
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
    let stir = sin(time * 1.7 + in.own.y * 40.0) * 0.05;
    let bend = own_lean * (1.0 - 0.6 * strength) + along * strength * (0.9 + 0.9 * gust)
        + facing.xz * stir;
    // The tip moves furthest, and the blade keeps about its length as it bends.
    let keep = inverseSqrt(1.0 + dot(bend, bend));
    let sway = bend * mix(h, h * h, 0.6) * height * keep;
    let rise = h * height * keep;

    let world = in.root + across * (side * width) + vec3<f32>(sway.x, rise, sway.y);
    out.clip = globals.view_projection * vec4<f32>(world, 1.0);
    // Lit by the face turned to the light, as a thin blade lets it through, turned up a
    // little, so blades facing the light are lighter than those edge on to it, from
    // wherever they are seen.
    var normal = facing;
    if dot(normal, globals.towards_light.xyz) < 0.0 {
        normal = -normal;
    }
    normal = normalize(normal + vec3<f32>(0.0, 0.45, 0.0));
    let hue = mix(BLADE_GREEN, BLADE_YELLOW, hue_own);
    // Darker near the root, where the blades shade each other, lighter at the tip.
    let albedo = terrain.colors[0].rgb * hue * grass_patches(in.root)
        * (0.5 + 0.55 * in.own.w) * mix(0.55, 1.15, sqrt(h));
    let to_eye = globals.eye.xyz - world;
    let lit = lighting(world, normal, to_eye);
    let color = albedo * (lit.direct + (globals.ambient.rgb + sky_light(normal) * globals.surface.x) * lit.open);
    out.color = tonemap(hazed(color, to_eye) * globals.eye.w);
    return out;
}

@fragment
fn grass(in: BladeOut) -> @location(0) vec4<f32> {
    return vec4<f32>(to_target(in.color), 1.0);
}
