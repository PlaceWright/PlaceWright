// The clouds: a layer of air high over the world, walked through along each ray that
// meets nothing nearer.
//
// `globals.wgsl` and `lit.wgsl` are put before this file.

struct Clouds {
    // rgb: their colour. w: how much of the sky they cover.
    color: vec4<f32>,
    // xy: how far the wind has carried them, in studs. z: how thick they are. w: how
    // many steps a ray takes through them.
    more: vec4<f32>,
}

@group(1) @binding(0) var<uniform> clouds: Clouds;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> VertexOut {
    let at = vec2<f32>(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    var out: VertexOut;
    // Depth 0 is the far plane.
    out.clip = vec4<f32>(at, 0.0, 1.0);
    out.at = at;
    return out;
}

// How high the layer begins and how deep it is, in studs.
const BASE: f32 = 1800.0;
const DEEP: f32 = 700.0;
// How wide the largest lumps are.
const LUMP: f32 = 1500.0;

fn mixed(cell: vec3<f32>) -> f32 {
    var p = fract(cell * vec3<f32>(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

fn noise(at: vec3<f32>) -> f32 {
    let cell = floor(at);
    let f = at - cell;
    let u = f * f * (3.0 - 2.0 * f);
    let o = vec2<f32>(0.0, 1.0);
    let low = mix(
        mix(mixed(cell), mixed(cell + o.yxx), u.x),
        mix(mixed(cell + o.xyx), mixed(cell + o.yyx), u.x),
        u.y,
    );
    let high = mix(
        mix(mixed(cell + o.xxy), mixed(cell + o.yxy), u.x),
        mix(mixed(cell + o.xyy), mixed(cell + o.yyy), u.x),
        u.y,
    );
    return mix(low, high, u.z);
}

// How much cloud there is at a point `up` of the way through the layer.
fn cloud(at: vec3<f32>, up: f32) -> f32 {
    let p = (at + vec3<f32>(clouds.more.x, 0.0, clouds.more.y)) / LUMP;
    let lumps = noise(p) * 0.52 + noise(p * 2.3 + 7.1) * 0.27 + noise(p * 5.1 + 3.7) * 0.14
        + noise(p * 11.3 + 1.9) * 0.07;
    // Flat below and rounded above.
    let shape = smoothstep(0.0, 0.12, up) * (1.0 - smoothstep(0.35, 1.0, up) * 0.7);
    let least = mix(0.74, 0.24, clouds.color.w);
    return smoothstep(least, least + 0.16, lumps * (0.55 + 0.45 * shape)) * shape;
}

@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    let direction = normalize(globals.eye_look.xyz
        + in.at.x * globals.eye_right.xyz
        + in.at.y * globals.eye_up.xyz);
    // They thin out towards the horizon, where the layer would be endlessly far.
    let shown = smoothstep(0.02, 0.16, direction.y);
    let begins = (BASE - globals.eye.y) / max(direction.y, 0.02);
    if shown <= 0.0 || begins <= 0.0 || clouds.color.w <= 0.0 {
        discard;
    }
    let steps = i32(clouds.more.w);
    let stride = min(DEEP / max(direction.y, 0.02), DEEP * 3.0) / f32(steps);
    let start = fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715))));
    let thick = mix(0.0008, 0.009, clouds.more.z);
    let towards = globals.towards_light.xyz;
    let sky = sky_light(vec3<f32>(0.0, 1.0, 0.0));
    let glint = 1.0 + 1.5 * pow(max(dot(direction, towards), 0.0), 12.0);
    var left = 1.0;
    var light = vec3<f32>(0.0);
    for (var index = 0; index < steps; index++) {
        let along = begins + stride * (f32(index) + start);
        let at = globals.eye.xyz + direction * along;
        let up = (at.y - BASE) / DEEP;
        let here = cloud(at, up);
        if here <= 0.0 {
            continue;
        }
        let lit = exp(-1.6 * cloud(at + towards * 220.0, up + towards.y * 0.3));
        let share = 1.0 - exp(-here * thick * stride);
        let shone = globals.light.rgb * (0.55 * lit * glint)
            + (sky * 0.75 + globals.ambient.rgb * 0.25) * (0.55 + 0.45 * up);
        light += left * share * shone;
        left *= 1.0 - share;
        if left < 0.02 {
            break;
        }
    }
    let covered = (1.0 - left) * shown;
    if covered <= 0.002 {
        discard;
    }
    let color = tonemap(light / max(1.0 - left, 0.001) * clouds.color.rgb * globals.eye.w);
    return vec4<f32>(to_target(color) * covered, covered);
}
