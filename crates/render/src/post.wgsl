// What is done to the whole picture once the world is drawn: depth of field and blur,
// sun rays, bloom, and the correction of its colours.
//
// `globals.wgsl` and `lit.wgsl` are put before this file, whose bindings begin past
// theirs.

struct Post {
    // xy: one pixel of the picture, as a share of it. z: its width over its height.
    // w: 1 if the picture holds sRGB numbers rather than light.
    picture: vec4<f32>,
    // x: how much of the picture is blurred everywhere. y: how far a blur reaches, in
    // pixels of the half-size picture. z: 1 for the older, plainer tones. w: how far a
    // bloom reaches, in pixels of the quarter-size one.
    blur: vec4<f32>,
    // x: how far off what is sharpest is. y: how far before and behind it is sharp as
    // well. z: how blurred what is nearer gets. w: what is farther.
    focus: vec4<f32>,
    // x: how much a bloom adds. y: how bright a thing must be to have one. z: how much
    // the sun's rays add. w: how far they reach.
    glow: vec4<f32>,
    // xy: where the sun is in the picture. z: how much of it can count: 0 behind the
    // eye. w: the near plane.
    sun: vec4<f32>,
    // xy: half the picture's width and height one stud ahead. z: 1 if it is sharp by
    // distance.
    eye: vec4<f32>,
    // Red, green and blue out of red, green, blue and 1.
    grade: array<vec4<f32>, 3>,
}

@group(0) @binding(10) var<uniform> post: Post;
@group(0) @binding(11) var smooth_sampler: sampler;
@group(0) @binding(12) var source: texture_2d<f32>;
@group(0) @binding(13) var depths: texture_depth_multisampled_2d;
@group(0) @binding(14) var soft: texture_2d<f32>;
@group(0) @binding(15) var glow: texture_2d<f32>;
@group(0) @binding(16) var rays: texture_2d<f32>;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Corner {
    // One triangle that covers the target.
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: Corner;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

// The picture's light at a point.
fn light_at(uv: vec2<f32>) -> vec3<f32> {
    let color = textureSampleLevel(source, smooth_sampler, uv, 0.0).rgb;
    if post.picture.w > 0.5 {
        return decode_srgb(color);
    }
    return color;
}

// The mean of the pixels round a point, `apart` pixels from it.
fn mean(uv: vec2<f32>, apart: f32) -> vec3<f32> {
    let step = post.picture.xy * apart;
    return 0.25 * (light_at(uv + step * vec2<f32>(-1.0, -1.0))
        + light_at(uv + step * vec2<f32>(1.0, -1.0))
        + light_at(uv + step * vec2<f32>(-1.0, 1.0))
        + light_at(uv + step * vec2<f32>(1.0, 1.0)));
}

@fragment
fn halved(in: Corner) -> @location(0) vec4<f32> {
    return vec4<f32>(mean(in.uv, 0.5), 1.0);
}

// How bright what is shown is taken to be, for a bloom: white stands for all light
// above it, and counts as a little more than twice as bright as middling light.
fn brightness_of(shown: vec3<f32>) -> vec3<f32> {
    return shown / (1.0 - 0.55 * shown);
}

// What is brighter than a bloom's threshold, a quarter the size.
@fragment
fn bright(in: Corner) -> @location(0) vec4<f32> {
    let light = brightness_of(min(mean(in.uv, 1.0), vec3<f32>(1.0)));
    let most = max(light.r, max(light.g, light.b));
    let over = max(most - post.glow.y, 0.0) / max(most, 0.001);
    return vec4<f32>(light * over, 1.0);
}

// The mean of a line of points, those near the middle counting for more.
fn spread(uv: vec2<f32>, way: vec2<f32>, reach: f32) -> vec4<f32> {
    let count = i32(clamp(ceil(reach / 1.5), 1.0, 20.0));
    let apart = way * (reach / f32(count)) / vec2<f32>(textureDimensions(source));
    var sum = textureSampleLevel(source, smooth_sampler, uv, 0.0).rgb;
    var weight = 1.0;
    for (var index = 1; index <= count; index++) {
        let at = f32(index) / f32(count);
        let share = exp(-3.2 * at * at);
        let off = apart * f32(index);
        sum += share * (textureSampleLevel(source, smooth_sampler, uv + off, 0.0).rgb
            + textureSampleLevel(source, smooth_sampler, uv - off, 0.0).rgb);
        weight += 2.0 * share;
    }
    return vec4<f32>(sum / weight, 1.0);
}

@fragment
fn blur_across(in: Corner) -> @location(0) vec4<f32> {
    return spread(in.uv, vec2<f32>(1.0, 0.0), post.blur.y);
}

@fragment
fn blur_down(in: Corner) -> @location(0) vec4<f32> {
    return spread(in.uv, vec2<f32>(0.0, 1.0), post.blur.y);
}

@fragment
fn glow_across(in: Corner) -> @location(0) vec4<f32> {
    return spread(in.uv, vec2<f32>(1.0, 0.0), post.blur.w);
}

@fragment
fn glow_down(in: Corner) -> @location(0) vec4<f32> {
    return spread(in.uv, vec2<f32>(0.0, 1.0), post.blur.w);
}

fn depth_at(uv: vec2<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(depths));
    let at = clamp(uv * size, vec2<f32>(0.0), size - 1.0);
    return textureLoad(depths, vec2<i32>(at), 0);
}

const RAY_STEPS: i32 = 28;

// Light drawn out from the open sky round the sun, away from it.
@fragment
fn sun_rays(in: Corner) -> @location(0) vec4<f32> {
    let way = post.sun.xy - in.uv;
    // Begun a part of a step on, by the pixel, so the steps do not show as rings.
    let start = fract(52.9829189 * fract(dot(in.position.xy, vec2<f32>(0.06711056, 0.00583715))));
    var sum = vec3<f32>(0.0);
    for (var index = 0; index < RAY_STEPS; index++) {
        let uv = in.uv + way * ((f32(index) + start) / f32(RAY_STEPS));
        if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || depth_at(uv) > 0.0 {
            continue;
        }
        let off = (uv - post.sun.xy) * vec2<f32>(post.picture.z, 1.0);
        sum += light_at(uv) * exp(-dot(off, off) * 60.0);
    }
    let far = length(way * vec2<f32>(post.picture.z, 1.0));
    let fade = 1.0 - smoothstep(0.0, post.glow.w, far);
    return vec4<f32>(sum * (4.0 / f32(RAY_STEPS)) * fade * fade * post.sun.z, 1.0);
}

// How blurred a point is by how far off it is.
fn unfocused(uv: vec2<f32>) -> f32 {
    let at = (uv * 2.0 - 1.0) * post.eye.xy;
    let away = post.sun.w / max(depth_at(uv), 0.000005) * length(vec3<f32>(at, 1.0));
    let near = post.focus.x - post.focus.y - away;
    let far = away - post.focus.x - post.focus.y;
    if near > 0.0 {
        return post.focus.z * smoothstep(0.0, max(post.focus.x - post.focus.y, 1.0), near);
    }
    return post.focus.w * smoothstep(0.0, max(post.focus.x + post.focus.y, 20.0) * 2.0, far);
}

@fragment
fn finished(in: Corner) -> @location(0) vec4<f32> {
    var color = light_at(in.uv);
    var blurred = post.blur.x;
    if post.eye.z > 0.5 {
        blurred = max(blurred, unfocused(in.uv));
    }
    if blurred > 0.0 {
        color = mix(color, textureSampleLevel(soft, smooth_sampler, in.uv, 0.0).rgb, min(blurred, 1.0));
    }
    // What glows is laid over the picture so that what is white stays white.
    if post.glow.z > 0.0 {
        // The mean of sixteen of their pixels, over which where each began evens out.
        let step = 1.0 / vec2<f32>(textureDimensions(rays));
        var added = vec3<f32>(0.0);
        for (var index = 0; index < 4; index++) {
            let off = vec2<f32>(f32(index & 1) * 2.0 - 1.0, f32(index >> 1u) * 2.0 - 1.0);
            added += textureSampleLevel(rays, smooth_sampler, in.uv + off * step, 0.0).rgb;
        }
        added *= post.glow.z / 4.0;
        color += min(added, vec3<f32>(1.0)) * (1.0 - color);
    }
    if post.glow.x > 0.0 {
        let added = textureSampleLevel(glow, smooth_sampler, in.uv, 0.0).rgb * post.glow.x;
        color += tonemap(added) * (1.0 - color);
    }
    if post.blur.z > 0.5 {
        color = min(untonemap(color), vec3<f32>(1.0));
    }
    var shown = encode_srgb(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)));
    let all = vec4<f32>(shown, 1.0);
    shown = clamp(
        vec3<f32>(dot(post.grade[0], all), dot(post.grade[1], all), dot(post.grade[2], all)),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    if post.picture.w > 0.5 {
        return vec4<f32>(shown, 1.0);
    }
    return vec4<f32>(decode_srgb(shown), 1.0);
}
