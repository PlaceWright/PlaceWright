// Adornments: boxes, balls, lines and images drawn into the world to point something
// out, in the colour they are given and not as the light has it unless they ask.
//
// `globals.wgsl` and `lit.wgsl` are put before this file.

@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

struct AdornIn {
    @location(0) at: vec3<f32>,
    // The way the surface points; of a line, where its other end is.
    @location(1) other: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // sRGB, and how visible.
    @location(3) color: vec4<f32>,
    // x: for a line, half its width as a share of the picture's height, below 0 on the
    // side of it that is the right seen from this end; else 0. y: 1 if the light falls
    // on it. z: how much of it shows where something stands before it.
    @location(4) more: vec3<f32>,
}

struct AdornOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) world: vec3<f32>,
    @location(3) normal: vec3<f32>,
    @location(4) @interpolate(flat) more: vec3<f32>,
}

// How near the eye a line is cut off, in studs.
const LINE_NEAR: f32 = 0.05;

@vertex
fn vertex(in: AdornIn) -> AdornOut {
    var out: AdornOut;
    out.clip = globals.view_projection * vec4<f32>(in.at, 1.0);
    out.uv = in.uv;
    out.color = vec4<f32>(decode_srgb(in.color.rgb), in.color.a);
    out.world = in.at;
    out.normal = in.other;
    out.more = in.more;
    if in.more.x != 0.0 {
        var other = globals.view_projection * vec4<f32>(in.other, 1.0);
        let here = out.clip;
        if here.w < LINE_NEAR && other.w > LINE_NEAR {
            out.clip = mix(here, other, (LINE_NEAR - here.w) / (other.w - here.w));
        } else if other.w < LINE_NEAR && here.w > LINE_NEAR {
            other = mix(other, here, (LINE_NEAR - other.w) / (here.w - other.w));
        }
        // Across the line, in halves of the picture's height.
        let aspect = length(globals.eye_right.xyz) / length(globals.eye_up.xyz);
        let way = (other.xy / other.w - out.clip.xy / out.clip.w) * vec2<f32>(aspect, 1.0);
        let long = length(way);
        if long > 0.000001 {
            let across = vec2<f32>(-way.y, way.x) / long * (in.more.x * 2.0);
            let shifted = out.clip.xy + across / vec2<f32>(aspect, 1.0) * out.clip.w;
            out.clip = vec4<f32>(shifted, out.clip.zw);
        }
    }
    return out;
}

fn shown(in: AdornOut) -> vec4<f32> {
    let texel = textureSample(image, image_sampler, in.uv);
    var color = in.color.rgb * texel.rgb;
    if in.more.y > 0.5 {
        let normal = normalize(in.normal);
        let around = all_round(in.world, normal);
        let light = around.rgb + sky_light(normal) * (globals.surface.x * around.a)
            + globals.light.rgb * max(dot(normal, globals.towards_light.xyz), 0.0);
        color = tonemap(color * light * globals.eye.w);
    }
    return vec4<f32>(to_target(color), in.color.a * texel.a);
}

@fragment
fn fragment(in: AdornOut) -> @location(0) vec4<f32> {
    return shown(in);
}

// Where something stands before it.
@fragment
fn fragment_behind(in: AdornOut) -> @location(0) vec4<f32> {
    let color = shown(in);
    return vec4<f32>(color.rgb, color.a * in.more.z);
}
