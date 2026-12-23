// Particles, beams and trails.
//
// `globals.wgsl`, `lit.wgsl` and `local_lights.wgsl` are put before this file.

@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

struct EffectOut {
    @builtin(position) clip: vec4<f32>,
    // rgb: what the image's colour is multiplied by, light and all. a: how much shows.
    @location(0) tint: vec4<f32>,
    // Where in the image, for a particle in the frame shown and the next.
    @location(1) uv: vec4<f32>,
    // rgb: the haze before it. a: how much shows through that.
    @location(2) haze: vec4<f32>,
    // x: how much of what is behind it keeps showing. y: how far a particle is into
    // the next frame, for a ribbon how far across it is, in studs. z: how much of the
    // image's faint parts is worn away, for a ribbon half its width there.
    @location(3) more: vec3<f32>,
    // A frame's width and height in the image.
    @location(4) @interpolate(flat) cell: vec2<f32>,
    // The two frames' corners.
    @location(5) @interpolate(flat) corners: vec4<f32>,
}

// The light on something thin and see-through at a point, which lets light through
// and so takes it from every side.
fn light_through(world: vec3<f32>, ahead: f32) -> vec3<f32> {
    var share = 1.0;
    if globals.towards_light.w > 0.0 && ahead < globals.shadow_reach.z {
        var index = 0;
        if ahead > globals.shadow_reach.x {
            index = 1;
        }
        if ahead > globals.shadow_reach.y {
            index = 2;
        }
        let at = globals.shadow_maps[index] * vec4<f32>(world, 1.0);
        let uv = vec2<f32>(at.x * 0.5 + 0.5, 0.5 - at.y * 0.5);
        let open = textureSampleCompareLevel(shadow_map, shadow_sampler, uv, index, at.z - 0.00002);
        share = 1.0 - globals.towards_light.w * (1.0 - open);
    }
    let sky = (sky_light(vec3<f32>(0.0, 1.0, 0.0)) + sky_light(vec3<f32>(0.70710678, 0.0, 0.70710678))) * 0.5;
    return globals.light.rgb * (0.6 * share)
        + globals.ambient.rgb
        + sky * globals.surface.x
        + local_light_round(world);
}

// A point as the eye sees it, moved `nearer` studs towards the eye for what hides what
// alone, which leaves where it shows as it is.
fn placed(world: vec3<f32>, nearer: f32) -> vec4<f32> {
    var clip = globals.view_projection * vec4<f32>(world, 1.0);
    if nearer != 0.0 && clip.w > 0.0 {
        let to_eye = globals.eye.xyz - world;
        let distance = length(to_eye);
        let moved = world + to_eye * (min(nearer, distance - 0.6) / max(distance, 0.001));
        let there = globals.view_projection * vec4<f32>(moved, 1.0);
        clip.z = clamp(there.z / max(there.w, 0.001), 0.0, 1.0) * clip.w;
    }
    return clip;
}

// What an effect's own colour comes to under the light, `influence` of it taken from
// the light, and the haze before it.
fn tinted(color: vec3<f32>, brightness: f32, influence: f32, middle: vec3<f32>) -> vec3<f32> {
    let own = decode_srgb(color);
    var out = own * brightness;
    if influence > 0.0 {
        let ahead = dot(middle - globals.eye.xyz, globals.eye_look.xyz);
        out = mix(out, tonemap(own * light_through(middle, ahead) * globals.eye.w), influence);
    }
    return out;
}

fn haze_before(world: vec3<f32>) -> vec4<f32> {
    let to_eye = globals.eye.xyz - world;
    let clear = through_haze(length(to_eye));
    let level = normalize(vec3<f32>(-to_eye.x, 0.0, -to_eye.z) + vec3<f32>(0.0, 0.0, 0.00001));
    return vec4<f32>(tonemap(sky_light(level) * globals.haze.rgb * globals.eye.w), clear);
}

struct SpriteIn {
    // xyz: its middle. w: how much nearer the eye it counts as.
    @location(0) place: vec4<f32>,
    // xyz: from its middle to its right edge. w: how much light changes its colour.
    @location(1) right: vec4<f32>,
    // xyz: from its middle to its top edge. w: how much it adds to what is behind it.
    @location(2) up: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) brightness: f32,
    // The corners of the frame shown and of the next.
    @location(5) corners: vec4<f32>,
    // xy: a frame's size. z: how far it is into the next. w: how worn away it is.
    @location(6) frame: vec4<f32>,
}

@vertex
fn sprite(@builtin(vertex_index) index: u32, in: SpriteIn) -> EffectOut {
    let across = f32(index & 1u);
    let down = f32(index >> 1u);
    let world = in.place.xyz
        + in.right.xyz * (across * 2.0 - 1.0)
        + in.up.xyz * (1.0 - down * 2.0);
    var out: EffectOut;
    out.clip = placed(world, in.place.w);
    out.tint = vec4<f32>(tinted(in.color.rgb, in.brightness, in.right.w, in.place.xyz), in.color.a);
    let at = vec2<f32>(across, down) * in.frame.xy;
    out.uv = vec4<f32>(in.corners.xy + at, in.corners.zw + at);
    out.haze = haze_before(in.place.xyz);
    out.more = vec3<f32>(1.0 - in.up.w, in.frame.zw);
    out.cell = in.frame.xy;
    out.corners = in.corners;
    return out;
}

// What an effect shows over what is behind it: its colour takes the place of what is
// there, but for the share it adds.
fn over(shown: vec4<f32>, tint: vec4<f32>, haze: vec4<f32>, hides: f32) -> vec4<f32> {
    let alpha = shown.a * tint.a;
    let color = mix(haze.rgb * hides, shown.rgb * tint.rgb, haze.a);
    return vec4<f32>(to_target(color) * alpha, alpha * hides);
}

@fragment
fn sprite_shown(in: EffectOut) -> @location(0) vec4<f32> {
    // Held half a texel inside its frame, so the ones beside it do not show.
    let edge = 0.5 / vec2<f32>(textureDimensions(image));
    let last = in.cell - edge;
    var shown = textureSample(image, image_sampler, in.corners.xy + clamp(in.uv.xy - in.corners.xy, edge, last));
    if in.more.y > 0.0 {
        let next = textureSample(image, image_sampler, in.corners.zw + clamp(in.uv.zw - in.corners.zw, edge, last));
        shown = mix(shown, next, in.more.y);
    }
    if in.more.z > 0.0 {
        shown.a = clamp((shown.a - in.more.z) / max(1.0 - in.more.z, 0.004), 0.0, 1.0);
    }
    return over(shown, in.tint, in.haze, in.more.x);
}

struct RibbonIn {
    // Each end: xyz its middle and from that to its top edge, w how far along the image.
    @location(0) from_place: vec4<f32>,
    @location(1) from_edge: vec4<f32>,
    @location(2) to_place: vec4<f32>,
    @location(3) to_edge: vec4<f32>,
    @location(4) from_color: vec4<f32>,
    @location(5) to_color: vec4<f32>,
    // How much it adds, its brightness, how much light changes it, how much nearer the
    // eye it counts as.
    @location(6) look: vec4<f32>,
}

@vertex
fn ribbon(@builtin(vertex_index) index: u32, in: RibbonIn) -> EffectOut {
    let last = (index & 1u) == 1u;
    let side = 1.0 - 2.0 * f32(index >> 1u);
    var middle = in.from_place;
    var edge = in.from_edge;
    var color = in.from_color;
    if last {
        middle = in.to_place;
        edge = in.to_edge;
        color = in.to_color;
    }
    let world = middle.xyz + edge.xyz * side;
    let wide = max(length(edge.xyz), 0.00001);
    var out: EffectOut;
    out.clip = placed(world, in.look.w);
    out.tint = vec4<f32>(tinted(color.rgb, in.look.y, in.look.z, middle.xyz), color.a);
    out.uv = vec4<f32>(middle.w, 0.0, 0.0, 0.0);
    out.haze = haze_before(middle.xyz);
    out.more = vec3<f32>(1.0 - in.look.x, side * wide, wide);
    out.cell = vec2<f32>(1.0);
    out.corners = vec4<f32>(0.0);
    return out;
}

@fragment
fn ribbon_shown(in: EffectOut) -> @location(0) vec4<f32> {
    // How far across is worked out for each pixel, so the image is not bent where a
    // piece is wider at one end.
    let edge = 0.5 / f32(textureDimensions(image).y);
    let down = clamp(0.5 - 0.5 * in.more.y / max(in.more.z, 0.00001), edge, 1.0 - edge);
    let shown = textureSample(image, image_sampler, vec2<f32>(in.uv.x, down));
    return over(shown, in.tint, in.haze, in.more.x);
}
