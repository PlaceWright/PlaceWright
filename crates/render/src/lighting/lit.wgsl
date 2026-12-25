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

// How far round a point the roofs over it are looked for, in studs, and how far off a
// floor and off a wall: a wall's outer side is in the open and its inner one is not.
const ROOF_ROUND: f32 = 5.0;
const ROOF_OFF: f32 = 1.0;
const ROOF_TAPS: i32 = 40;
// The first of the outer ring's taps, taken first as `lit_share` does.
const ROOF_RIM: i32 = 32;

fn roof_tap(tap: i32, uv: vec2<f32>, depth: f32) -> f32 {
    // The map's half width in studs is one over the matrix's first number.
    let off = disc_tap(tap, ROOF_TAPS) * (ROOF_ROUND * 0.5 * globals.roof_map[0].x);
    return textureSampleCompareLevel(shadow_map, shadow_sampler, uv + off, 3, depth);
}

// How much of the sky is open over a point: 1 in the open, 0 well under a roof.
fn open_above(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if globals.from_behind.w < 0.5 {
        return 1.0;
    }
    let off = normal * mix(ROOF_ROUND, ROOF_OFF, abs(normal.y));
    let at = globals.roof_map * vec4<f32>(world + off + vec3<f32>(0.0, 0.2, 0.0), 1.0);
    let far = max(abs(at.x), abs(at.y));
    if far >= 1.0 || at.z >= 1.0 {
        return 1.0;
    }
    let uv = vec2<f32>(at.x * 0.5 + 0.5, 0.5 - at.y * 0.5);
    var open = roof_tap(0, uv, at.z);
    for (var tap = ROOF_RIM; tap < ROOF_TAPS; tap++) {
        open += roof_tap(tap, uv, at.z);
    }
    let probes = f32(1 + ROOF_TAPS - ROOF_RIM);
    var share = open / probes;
    if open > 0.0 && open < probes {
        for (var tap = 1; tap < ROOF_RIM; tap++) {
            open += roof_tap(tap, uv, at.z);
        }
        share = open / f32(ROOF_TAPS);
    }
    // In the corner of a room some of the taps fall outside its walls: up to half of
    // them, which count for next to nothing.
    return mix(smoothstep(0.4, 1.0, share), 1.0, smoothstep(0.85, 1.0, far));
}

// The light that comes from all round on a face: rgb what every face gets where it
// stands, a how much of the sky's own light reaches it.
fn all_round(world: vec3<f32>, normal: vec3<f32>) -> vec4<f32> {
    let open = open_above(world, normal);
    let behind = globals.from_behind.rgb * max(-dot(normal, globals.towards_light.xyz), 0.0);
    return vec4<f32>(mix(globals.indoors.rgb, globals.ambient.rgb, open) + behind, open);
}

// How much of what is this many studs away shows through the haze. It thickens slowly at
// first and faster further off, as Studio's does. The older fog takes an even share of
// it for each stud.
fn through_haze(distance: f32) -> f32 {
    let through = max(distance - globals.air.x, 0.0);
    if globals.air.y > 0.0 {
        return 1.0 - min(through * globals.air.y, 1.0);
    }
    return exp(-pow(through * globals.haze.w, 1.55));
}

// The light the haze gives back on the way from the eye along `way`, of any length: the
// sky's light there, tinted, and round the sun the haze's own glow.
fn haze_light(way: vec3<f32>) -> vec3<f32> {
    if globals.air.y > 0.0 {
        return globals.haze.rgb;
    }
    let level = normalize(vec3<f32>(way.x, way.y * (1.0 - globals.air.w), way.z)
        + vec3<f32>(0.0, 0.0, 0.00001));
    let light = sky_light(level);
    if globals.air.z <= 0.0 {
        return light * globals.haze.rgb;
    }
    let sunward = dot(normalize(way), globals.sun.xyz);
    let hue = mix(globals.haze.rgb, globals.decay.rgb, globals.decay.w * smoothstep(-0.2, 0.9, 1.0 - sunward));
    let near_sun = max(sunward, 0.0);
    return light * hue + globals.glare.rgb * (0.25 * pow(near_sun, 6.0) + pow(near_sun, 60.0));
}

// The sky as the haze before it leaves it, `shown` being what it shows once exposed:
// thick at the horizon and under it, thin overhead.
fn sky_through_haze(shown: vec3<f32>, direction: vec3<f32>) -> vec3<f32> {
    if globals.air.z <= 0.0 {
        return shown;
    }
    let through = globals.air.z * 0.25 / (max(direction.y, 0.0) * 2.6 + 0.25);
    return mix(tonemap(haze_light(direction) * globals.eye.w), shown, exp(-through));
}

// Light of any strength brought into what a screen can show: the dim made a little
// dimmer, and the bright eased towards white.
fn tone_curve(color: vec3<f32>) -> vec3<f32> {
    let held = pow(max(color, vec3<f32>(0.0)), vec3<f32>(TONE_CONTRAST));
    return held / pow(1.0 + pow(held, vec3<f32>(TONE_BEND)), vec3<f32>(1.0 / TONE_BEND));
}

// The same, but for a picture that shows light as it is.
fn tonemap(color: vec3<f32>) -> vec3<f32> {
    if globals.glare.w > 0.5 {
        return color;
    }
    return tone_curve(color);
}

// The light that `tonemap` brings to a shown colour. White stands for light of any
// strength above it, so a colour near it gives the light of one a little below.
fn untonemap(shown: vec3<f32>) -> vec3<f32> {
    let bent = pow(clamp(shown, vec3<f32>(0.0), vec3<f32>(0.97)), vec3<f32>(TONE_BEND));
    return pow(bent / (1.0 - bent), vec3<f32>(1.0 / (TONE_BEND * TONE_CONTRAST)));
}

const TONE_CONTRAST: f32 = 1.332;
const TONE_BEND: f32 = 1.293;

// How much of the sky metal mirrors, how far its colour is deepened, and how bright
// the ground it mirrors is against the sky.
const METAL_MIRROR: f32 = 1.6;
const METAL_DEPTH: f32 = 1.2;
const METAL_GROUND: f32 = 1.0;

// How rough metal may be and still mirror sharply.
const SHARP_METAL: f32 = 0.1;

// The share of the sky's mirrored light a face under a roof keeps.
const ROOF_MIRRORS: f32 = 0.35;

// What smooth metal mirrors, in its own colour from any side: `sky` is the sky's light
// the way it mirrors, `above` how far that is over the horizon, and `glance` how
// slantwise it is seen. Metal mirrors sharply, which the sky's light, being a blur,
// cannot show: so the sky's colour is deepened, and under the horizon it mirrors grey
// ground.
fn metal_mirrors(albedo: vec3<f32>, sky: vec3<f32>, above: f32, glance: f32) -> vec3<f32> {
    let bright = dot(sky, vec3<f32>(0.2126, 0.7152, 0.0722));
    let deep = sky * pow(sky / max(bright, 0.0001), vec3<f32>(METAL_DEPTH));
    return mix(vec3<f32>(bright * METAL_GROUND), deep, above)
        * mix(albedo, vec3<f32>(1.0), glance) * METAL_MIRROR;
}
