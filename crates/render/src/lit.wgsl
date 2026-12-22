// Light and shadow that every lit surface shares: blocks and terrain.
//
// `globals.wgsl` is put before this file, with SHADOW_BEHIND and SHADOW_GAP.

// The sky's light on a face with this normal: the light on a face square to each of
// the six directions, shared out by how far the face is turned to each.
fn sky_light(normal: vec3<f32>) -> vec3<f32> {
    let share = normal * normal;
    return mix(globals.sky_light[3].rgb, globals.sky_light[0].rgb, step(0.0, normal.x)) * share.x
        + mix(globals.sky_light[4].rgb, globals.sky_light[1].rgb, step(0.0, normal.y)) * share.y
        + mix(globals.sky_light[5].rgb, globals.sky_light[2].rgb, step(0.0, normal.z)) * share.z;
}

// Where the taps of a shadow lookup lie: evenly over a disc of radius 1.
fn disc_tap(index: i32, count: i32) -> vec2<f32> {
    let radius = sqrt((f32(index) + 0.5) / f32(count));
    let angle = f32(index) * 2.39996323;
    return vec2<f32>(cos(angle), sin(angle)) * radius;
}

// One tap of a shadow lookup: whether the point at `uv` in map `index` is lit, asked
// at the tap's own place on the disc and its own gap in front.
fn shadow_tap(
    tap: i32,
    uv: vec2<f32>,
    index: i32,
    depth: f32,
    reach: f32,
    side: f32,
    studs_deep: f32,
) -> f32 {
    let off = disc_tap(tap, SHADOW_TAPS) * reach;
    let gap = SHADOW_GAP * (f32(tap % 3) + 0.5) / 3.0;
    return textureSampleCompareLevel(
        shadow_map,
        shadow_sampler,
        uv + off / side,
        index,
        depth - gap / studs_deep,
    );
}

// Whether shadow lookups near an edge take all their taps, by the detail drawn.
fn shadow_edges() -> bool {
    return globals.detail.x > 0.5;
}

// How much of the light reaches a point: 1 in the open, 0 in shadow. `ahead` is how
// far the point is from the eye along its look. `edges` is whether the taps near a
// shadow's edge are all taken: `shadow_edges()`, or a plain `true` where the choice
// costs more than the taps.
fn lit_share(world: vec3<f32>, normal: vec3<f32>, facing: f32, ahead: f32, edges: bool) -> f32 {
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
    //
    // The middle tap and the outer ring's, from `RIM_FROM` on, are taken first: they
    // lie all the way round the disc's edge and ask at each of the three gaps. Where
    // they all agree the point is wholly lit or wholly shaded, as most points are, and
    // the rest are not taken; only near a shadow's edge are they. A shadow narrower
    // than the disc, as of a thin pole, may fall between the probes, and is then taken
    // as lit where all 48 taps would shade it a little. With less detail drawn the rest
    // are never taken. A choice of how many of them to take, which would be a loop of a
    // length the compiler does not know, takes some devices half as long again.
    var lit = shadow_tap(0, uv, index, depth, reach, side, studs_deep);
    for (var tap = RIM_FROM; tap < SHADOW_TAPS; tap++) {
        lit += shadow_tap(tap, uv, index, depth, reach, side, studs_deep);
    }
    let probes = f32(1 + SHADOW_TAPS - RIM_FROM);
    var share = lit / probes;
    if lit > 0.0 && lit < probes && edges {
        for (var tap = 1; tap < RIM_FROM; tap++) {
            lit += shadow_tap(tap, uv, index, depth, reach, side, studs_deep);
        }
        share = lit / f32(SHADOW_TAPS);
    }
    // Shadows fade out over the last tenth of their reach.
    let fade = clamp((ahead / globals.shadow_reach.z - 0.9) * 10.0, 0.0, 1.0);
    return 1.0 - globals.towards_light.w * (1.0 - mix(share, 1.0, fade));
}

// The share of the sky's light that a point in the sun's shadow keeps, fitted to how
// dark and how blue Studio's shadows are.
const SHADE_KEEPS: vec3<f32> = vec3<f32>(1.13, 1.09, 1.05);
// The share of the sky's mirrored light such a point keeps.
const SHADE_MIRRORS: f32 = 0.5;

// How many taps a shadow lookup takes, and the first of the outer ring's eight, which
// with the middle one are taken first to see whether the rest are needed.
const SHADOW_TAPS: i32 = 48;
const RIM_FROM: i32 = 40;

// How much of what is this many studs away shows through the haze. It thickens slowly at
// first and faster further off, as Studio's does.
fn through_haze(distance: f32) -> f32 {
    return exp(-pow(distance * globals.haze.w, 1.55));
}

// Light of any strength brought into what a screen can show: the dim made a little
// dimmer, and the bright eased towards white.
fn tonemap(color: vec3<f32>) -> vec3<f32> {
    let held = pow(max(color, vec3<f32>(0.0)), vec3<f32>(TONE_CONTRAST));
    return held / pow(1.0 + pow(held, vec3<f32>(TONE_BEND)), vec3<f32>(1.0 / TONE_BEND));
}

// The light that `tonemap` brings to a shown colour. White stands for light of any
// strength above it, so a colour near it gives the light of one a little below.
fn untonemap(shown: vec3<f32>) -> vec3<f32> {
    let bent = pow(clamp(shown, vec3<f32>(0.0), vec3<f32>(0.97)), vec3<f32>(TONE_BEND));
    return pow(bent / (1.0 - bent), vec3<f32>(1.0 / (TONE_BEND * TONE_CONTRAST)));
}

const TONE_CONTRAST: f32 = 1.332;
const TONE_BEND: f32 = 1.293;
