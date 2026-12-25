// What every shader of a frame is told. `globals.rs` fills it in this order.
//
// `srgb.wgsl` is put before this file.

struct Globals {
    view_projection: mat4x4<f32>,
    // xyz: where the eye is. w: what the picture is multiplied by.
    eye: vec4<f32>,
    // The eye's right, up and look, the first two as long as the picture's half width
    // and half height one stud ahead. w: how near and how far the eye sees, and 1 if its
    // lines of sight run side by side, whose picture is as large everywhere.
    eye_right: vec4<f32>,
    eye_up: vec4<f32>,
    eye_look: vec4<f32>,
    // xyz: towards the sun or moon, whichever lights the scene. w: the share of its
    // light a shadow takes away, or 0 if it casts none.
    towards_light: vec4<f32>,
    // rgb: its light on a face square to it. w: how many times as wide as it is tall the
    // picture is.
    light: vec4<f32>,
    // rgb: the light every face gets. w: 1 if the target does not encode sRGB itself.
    ambient: vec4<f32>,
    // The sky's light on a face turned to +X, +Y, +Z, -X, -Y, -Z, as the sky shows it.
    sky_light: array<vec4<f32>, 6>,
    // x: how much of that light a face takes. y: how much of it a face mirrors seen
    // square on. z: how much more it mirrors seen at a glance. w: how rough a face
    // is, which spreads the light's glint.
    surface: vec4<f32>,
    // rgb: what the sky's light is multiplied by to give the haze's colour. w: how
    // thick the haze is in one stud: `through_haze` is what it leaves.
    haze: vec4<f32>,
    // rgb: what shows where the sky has no image. w: how much of the day is in the
    // sky: 1 by day, when its images show as they are, 0 at night.
    clear: vec4<f32>,
    // rgb: the colour of the sky at night.
    night: vec4<f32>,
    // xyz: towards the sun. w: how many image widths one unit off its middle is, or 0
    // if it is not drawn.
    sun: vec4<f32>,
    // The same for the moon.
    moon: vec4<f32>,
    // x: how bright the sun's image is. y: the moon's. z: the share of sky cells that
    // hold a star. w: how bright the stars are.
    bodies: vec4<f32>,
    // 1 for each sky image there is: +X, +Y, +Z in the first, -X, -Y, -Z in the second.
    sky_faces_plus: vec4<f32>,
    sky_faces_minus: vec4<f32>,
    // World space to each shadow map.
    shadow_maps: array<mat4x4<f32>, 3>,
    // xyz: how far from the eye each map reaches. w: how many studs wide a shadow's
    // edge is.
    shadow_reach: vec4<f32>,
    // xyz: the studs one texel of each map covers. w: the maps' side in texels.
    shadow_texel: vec4<f32>,
    // How much detail is drawn. x: 1 if a shadow lookup near an edge takes all its
    // taps, 0 if only the first nine. y and z: between which distances the ground's
    // relief and roughness maps fade out. w: how many steps a mirrored ray takes in
    // water.
    detail: vec4<f32>,
    // x: within how many studs every blade of grass shows. y: how far the farthest
    // blades show, or 0 for no blades. z: 1 if water has waves, a
    // mirror and glints, 0 if it is a flat colour. w: how much of what is mirrored a
    // mesh's metal shows, the place's `EnvironmentSpecularScale`.
    detail_more: vec4<f32>,
    // x: how far from the eye the haze begins, in studs. y: the share of what is seen
    // that the older fog takes in one stud, or 0 where the haze is an `Atmosphere`'s.
    // z: how hazy the sky is. w: how much of the height one looks at the haze leaves
    // out of account: 1 takes the sky's light at the horizon, 0 where one looks.
    air: vec4<f32>,
    // rgb: as the haze's, for the haze away from the sun. w: how much of it there is.
    decay: vec4<f32>,
    // rgb: the glow of the haze round the sun. w: 1 if the picture shows light as it is,
    // with no tone curve.
    glare: vec4<f32>,
    // rgb: the light on a face turned square away from the sun. w: 1 if what stands
    // under a roof is lit by `indoors`.
    from_behind: vec4<f32>,
    // rgb: the light every face under a roof gets, in place of `ambient`.
    indoors: vec4<f32>,
    // The rows of the turn from the world to the sky's images.
    sky_turn: array<vec4<f32>, 3>,
    // World space to the map of what stands under a roof, the last of `shadow_map`.
    roof_map: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

// A linear colour as the target wants it.
fn to_target(linear: vec3<f32>) -> vec3<f32> {
    let held = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    if globals.ambient.w > 0.5 {
        return encode_srgb(held);
    }
    return held;
}

// The way from a point to the eye, as long as it is far.
fn way_to_eye(world: vec3<f32>) -> vec3<f32> {
    let way = globals.eye.xyz - world;
    if globals.eye_look.w > 0.5 {
        return globals.eye_look.xyz * min(dot(way, globals.eye_look.xyz), -0.0001);
    }
    return way;
}

// How far along the look a point is.
fn ahead_of_eye(world: vec3<f32>) -> f32 {
    return dot(world - globals.eye.xyz, globals.eye_look.xyz);
}

// How far along the look what the depth holds is.
fn ahead_by_depth(stored: f32) -> f32 {
    let near = globals.eye_right.w;
    let far = globals.eye_up.w;
    if globals.eye_look.w > 0.5 {
        return far - (far - near) * stored;
    }
    return near * far / ((far - near) * stored + near);
}

// The way the eye looks through a place in the picture, from -1 to 1 right and up.
fn looking(at: vec2<f32>) -> vec3<f32> {
    if globals.eye_look.w > 0.5 {
        return globals.eye_look.xyz;
    }
    return normalize(globals.eye_look.xyz + at.x * globals.eye_right.xyz + at.y * globals.eye_up.xyz);
}
