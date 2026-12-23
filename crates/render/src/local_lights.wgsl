// The lights in the world: points, spots and glowing faces. `local_lights.rs` fills in
// what the shaders are told of them.
//
// `globals.wgsl` is put before this file, with the constants LIGHTS, LIGHT_LAYERS,
// TILES_ACROSS, TILES_DOWN and TILE_VECTORS.

struct LocalLight {
    // xyz: where it is. w: how far it reaches.
    place: vec4<f32>,
    // rgb: its light beside it. w: the first of its shadow maps, or -1 for none.
    light: vec4<f32>,
    // xyz: the way it shines. w: the cosine of the angle from that at which it ends.
    towards: vec4<f32>,
    // xyz: half of its face across, for a face that shines. w: the cosine of the angle
    // at which it begins to fade.
    across: vec4<f32>,
    // xyz: half of its face up. w: 0 for a point, 1 for a spot, 2 for a face.
    up: vec4<f32>,
}

struct LocalLights {
    // x: how many there are. y and z: tiles to a pixel. w: the shadow maps' side.
    told: vec4<f32>,
    lights: array<LocalLight, LIGHTS>,
    maps: array<mat4x4<f32>, LIGHT_LAYERS>,
    // For each tile of the picture, a bit for each light that can reach what it shows:
    // two numbers a tile.
    tiles: array<vec4<u32>, TILE_VECTORS>,
}

@group(0) @binding(3) var<uniform> local: LocalLights;
@group(0) @binding(4) var local_shadow_map: texture_depth_2d_array;

struct LocalLit {
    // The light on a face, and how much of it glints.
    light: vec3<f32>,
    glint: vec3<f32>,
}

// The lights that can reach a pixel of the picture.
fn lights_at(pixel: vec2<f32>) -> vec2<u32> {
    let tile = vec2<u32>(clamp(
        pixel * local.told.yz,
        vec2<f32>(0.0),
        vec2<f32>(f32(TILES_ACROSS) - 1.0, f32(TILES_DOWN) - 1.0),
    ));
    let at = tile.y * TILES_ACROSS + tile.x;
    let pair = local.tiles[at / 2u];
    if (at & 1u) == 0u {
        return pair.xy;
    }
    return pair.zw;
}

// How much of a light a shadow map lets through to a point.
fn local_shadow(first: i32, kind: f32, from_light: vec3<f32>, world: vec3<f32>) -> f32 {
    var layer = first;
    if kind < 0.5 {
        // A point's six maps look along +X, -X, +Y, -Y, +Z and -Z.
        let far = abs(from_light);
        if far.x >= far.y && far.x >= far.z {
            layer += select(1, 0, from_light.x > 0.0);
        } else if far.y >= far.z {
            layer += select(3, 2, from_light.y > 0.0);
        } else {
            layer += select(5, 4, from_light.z > 0.0);
        }
    }
    let at = local.maps[layer] * vec4<f32>(world, 1.0);
    if at.w <= 0.0 {
        return 1.0;
    }
    let seen = at.xyz / at.w;
    let uv = vec2<f32>(seen.x * 0.5 + 0.5, 0.5 - seen.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return 1.0;
    }
    let step = 1.1 / local.told.w;
    let depth = seen.z - 0.0002;
    var open = 0.0;
    open += textureSampleCompareLevel(local_shadow_map, shadow_sampler, uv + vec2<f32>(step, 0.4 * step), layer, depth);
    open += textureSampleCompareLevel(local_shadow_map, shadow_sampler, uv + vec2<f32>(-0.4 * step, step), layer, depth);
    open += textureSampleCompareLevel(local_shadow_map, shadow_sampler, uv + vec2<f32>(-step, -0.4 * step), layer, depth);
    open += textureSampleCompareLevel(local_shadow_map, shadow_sampler, uv + vec2<f32>(0.4 * step, -step), layer, depth);
    return open * 0.25;
}

// One light at a point facing `normal`. With no way to face, as smoke has none, the
// point takes the light from every side.
fn one_light(index: u32, world: vec3<f32>, normal: vec3<f32>, to_eye: vec3<f32>, rough: f32, faces: bool) -> LocalLit {
    let light = local.lights[index];
    let kind = light.up.w;
    var source = light.place.xyz;
    if kind > 1.5 {
        // A face shines from the place on it nearest the point.
        let off = world - source;
        let across = light.across.xyz;
        let up = light.up.xyz;
        source += across * clamp(dot(off, across) / max(dot(across, across), 0.0001), -1.0, 1.0);
        source += up * clamp(dot(off, up) / max(dot(up, up), 0.0001), -1.0, 1.0);
    }
    let from_light = world - source;
    let distance = length(from_light);
    let share = distance / light.place.w;
    if share >= 1.0 {
        return LocalLit(vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let way = from_light / max(distance, 0.0001);
    // Full beside the light, and none where its range ends.
    let left = 1.0 - share * share;
    var reaches = left * left / (1.0 + 3.0 * share * share);
    if kind > 0.5 {
        reaches *= smoothstep(light.towards.w, light.across.w, dot(way, light.towards.xyz));
    }
    var facing = 0.6;
    if faces {
        facing = max(dot(normal, -way), 0.0);
    }
    reaches *= facing;
    if reaches <= 0.0005 {
        return LocalLit(vec3<f32>(0.0), vec3<f32>(0.0));
    }
    if light.light.w >= 0.0 {
        reaches *= local_shadow(
            i32(light.light.w),
            kind,
            world - light.place.xyz,
            world + normal * (0.03 + 0.012 * distance),
        );
    }
    let lit = light.light.rgb * reaches;
    let half_way = normalize(to_eye - way);
    let spread = max(dot(normal, half_way), 0.0);
    let r = max(rough * rough, 0.01);
    let lobe = spread * spread * (r - 1.0) + 1.0;
    return LocalLit(lit, lit * (0.04 * min(r / (3.14159265 * lobe * lobe), 12.0)));
}

// The light of the lights in the world on a point facing `normal`, seen at `pixel` of
// the picture from the way `to_eye`. `rough` is how rough the face is, from 0 to 1.
fn local_light(world: vec3<f32>, normal: vec3<f32>, to_eye: vec3<f32>, rough: f32, pixel: vec2<f32>) -> LocalLit {
    var out = LocalLit(vec3<f32>(0.0), vec3<f32>(0.0));
    if local.told.x < 0.5 {
        return out;
    }
    let near = lights_at(pixel);
    for (var half = 0u; half < 2u; half++) {
        var bits = near.x;
        if half == 1u {
            bits = near.y;
        }
        // At most one turn for each light: a bit is cleared each time round.
        for (var turn = 0u; turn < 32u && bits != 0u; turn++) {
            let bit = firstTrailingBit(bits);
            bits &= bits - 1u;
            let one = one_light(half * 32u + bit, world, normal, to_eye, rough, true);
            out.light += one.light;
            out.glint += one.glint;
        }
    }
    return out;
}

// The light of the nearest few lights on something that faces no one way.
fn local_light_round(world: vec3<f32>) -> vec3<f32> {
    var out = vec3<f32>(0.0);
    let count = min(u32(local.told.x), 12u);
    for (var index = 0u; index < count; index++) {
        out += one_light(index, world, vec3<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0), 1.0, false).light;
    }
    return out;
}
