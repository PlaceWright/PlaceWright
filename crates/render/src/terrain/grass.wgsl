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
// How far the wind leans a blade from upright at most, in radians, and the wind
// speed, in studs a second, that leans it all but 1/e of the way there. The same
// numbers are in `grass.rs`, whose test holds the rule.
const LEAN_MOST: f32 = 0.95;
const LEAN_EASE: f32 = 7.0;
// How far a blade sways on its own with no wind, in radians, and how often, per
// second, from the slowest blade to the fastest.
const CALM_SWAY: f32 = 0.16;
const CALM_RATE = vec2<f32>(0.6, 0.85);
// How far a blade flutters about its lean in full wind, in radians, and how often,
// per second, in light wind and in full wind.
const FLUTTER: f32 = 0.25;
const FLUTTER_RATE = vec2<f32>(0.75, 2.5);
// In wind, neighbouring blades flutter more and more in step, at most this share of
// it, in ripples this many studs long running downwind.
const RIPPLE_SHARE: f32 = 0.75;
const RIPPLE_STUDS: f32 = 16.0;
// The most a blade leans, so it never lies flat.
const LEAN_LAST: f32 = 1.4;
// What the grass's colour is times for its blades, linear: yellower than the ground,
// from the greenest blades to the yellowest.
const BLADE_GREEN = vec3<f32>(0.66, 0.76, 0.68);
const BLADE_YELLOW = vec3<f32>(0.86, 0.8, 0.6);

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
    let full = globals.detail_more.x;
    let reach = min(full / rank, globals.detail_more.y * mix(GRASS_THINS, 1.0, fract(in.own.w * 5.31 + in.own.z * 2.17)));
    let shown = 1.0 - smoothstep(reach * (1.0 - GRASS_FADE), reach, distance);
    let length_share = 0.3 + 0.7 * terrain.grass.w;
    let height = length_share * BLADE_STUDS * (0.35 + 0.65 * in.own.z) * shown;
    // Wider far off, where fewer blades are drawn, so the field still reads as grass.
    let widen = clamp(sqrt(distance / full), 1.0, FAR_WIDEN);
    let width = BLADE_WIDTH * (0.7 + 0.6 * way_own) * widen * shown;

    let level = min(in.corner / 2u, 3u);
    let h = f32(level) / 3.0;
    let side = select(-0.5, 0.5, (in.corner & 1u) == 1u) * BLADE_WIDTHS[level];
    let turn = in.own.y * 6.2831853;
    let across = vec3<f32>(cos(turn), 0.0, sin(turn));
    let facing = vec3<f32>(-across.z, 0.0, across.x);

    // Each blade leans its own way, mostly over its face, some far, and with no wind
    // sways slowly on its own, out of step with the others. The wind leans every blade
    // its way, nearly all the way by a moderate wind, and the blade flutters about that
    // lean, faster as the wind grows and more in step with its neighbours, in short
    // ripples that run downwind. A change of wind shows at once.
    let way = (way_own - 0.5) * 2.4;
    let own_lean = (facing.xz * cos(way) + across.xz * sin(way)) * (0.2 + 1.1 * lean_own * lean_own);
    let time = terrain.moment.x;
    let wind = terrain.grass.xyz;
    let flat_wind = vec2<f32>(wind.x, wind.z);
    let speed = length(flat_wind);
    let strength = 1.0 - exp(-speed / LEAN_EASE);
    var along = facing.xz;
    if speed > 0.0001 {
        along = flat_wind / speed;
    }
    let phase = fract(in.own.w * 7.13 + in.own.y * 3.71) * 6.2831853;
    let pace = fract(in.own.z * 13.7 + in.own.x * 5.9);
    let calm_rate = mix(CALM_RATE.x, CALM_RATE.y, pace);
    let calm = CALM_SWAY * sin(6.2831853 * calm_rate * time + phase);
    let flutter_rate = mix(FLUTTER_RATE.x, FLUTTER_RATE.y, strength);
    let own_at = 6.2831853 * flutter_rate * (0.85 + 0.3 * pace) * time + phase;
    let ripple_at = 6.2831853 * (flutter_rate * time - dot(in.root.xz, along) / RIPPLE_STUDS);
    let in_step = RIPPLE_SHARE * strength * strength * strength;
    let flutter = FLUTTER * strength * mix(
        (sin(own_at) + 0.5 * sin(2.3 * own_at + 1.7)) / 1.5,
        sin(ripple_at) + 0.15 * sin(own_at),
        in_step,
    );
    let lean = min(LEAN_MOST * strength + flutter, LEAN_LAST);
    let sway_way = facing.xz * cos(phase) + across.xz * sin(phase);
    let bend = (own_lean + sway_way * calm) * (1.0 - strength) + along * tan(lean);
    // The tip moves furthest, and the blade keeps about its length as it bends.
    let keep = inverseSqrt(1.0 + dot(bend, bend));
    let sway = bend * mix(h, h * h, 0.3) * height * keep;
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
        * (0.5 + 0.55 * in.own.w) * mix(0.32, 1.22, sqrt(h));
    let to_eye = globals.eye.xyz - world;
    // Always with every tap: the choice alone makes blades take some devices half as
    // long again.
    let lit = lighting(world, normal, to_eye, true);
    let picture = vec2<f32>(f32(TILES_ACROSS), f32(TILES_DOWN)) / max(local.told.yz, vec2<f32>(0.0001));
    let pixel = (out.clip.xy / max(out.clip.w, 0.001) * vec2<f32>(0.5, -0.5) + 0.5) * picture;
    let local_lit = local_light(world, normal, normalize(to_eye), 1.0, pixel);
    let around = all_round(world, vec3<f32>(0.0, 1.0, 0.0));
    let color = albedo * (local_lit.light + lit.direct + (around.rgb + sky_light(normal) * (globals.surface.x * around.a)) * lit.open);
    out.color = tonemap(hazed(color, to_eye) * globals.eye.w);
    return out;
}

@fragment
fn grass(in: BladeOut) -> @location(0) vec4<f32> {
    return vec4<f32>(to_target(in.color), 1.0);
}
