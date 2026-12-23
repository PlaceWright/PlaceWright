// The sky's images. `sky/mod.rs` states where each image lies; this does the same
// arithmetic.
//
// `globals.wgsl` and `lit.wgsl` are put into the same shader.

@group(2) @binding(0) var sky_right: texture_2d<f32>;
@group(2) @binding(1) var sky_up: texture_2d<f32>;
@group(2) @binding(2) var sky_back: texture_2d<f32>;
@group(2) @binding(3) var sky_left: texture_2d<f32>;
@group(2) @binding(4) var sky_down: texture_2d<f32>;
@group(2) @binding(5) var sky_front: texture_2d<f32>;
@group(2) @binding(6) var sun_image: texture_2d<f32>;
@group(2) @binding(7) var moon_image: texture_2d<f32>;
@group(2) @binding(8) var sky_sampler: sampler;

// Where a direction falls in the image seen along `normal`, which runs right along
// `across` and down along `down`.
fn face_uv(direction: vec3<f32>, normal: vec3<f32>, across: vec3<f32>, down: vec3<f32>) -> vec2<f32> {
    let along = max(dot(direction, normal), 0.0001);
    return 0.5 + 0.5 * vec2<f32>(dot(direction, across), dot(direction, down)) / along;
}

// A direction in the world as the sky's images, turned as the place asks, have it.
fn sky_turned(direction: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(direction, globals.sky_turn[0].xyz),
        dot(direction, globals.sky_turn[1].xyz),
        dot(direction, globals.sky_turn[2].xyz),
    );
}

// What an image of the sky shows, as the time of day leaves it. `has` is 1 if the
// image is there.
fn sky_shown(image: vec3<f32>, has: f32) -> vec3<f32> {
    let lit = mix(globals.night.rgb, image, globals.clear.w);
    return mix(globals.clear.rgb, lit, has);
}

// Which side of the cube round the eye a direction falls in, in z, and where in it, in
// x and y from 0 to 1.
fn sky_cell(direction: vec3<f32>) -> vec3<f32> {
    let x = vec3<f32>(1.0, 0.0, 0.0);
    let y = vec3<f32>(0.0, 1.0, 0.0);
    let z = vec3<f32>(0.0, 0.0, 1.0);
    let size = abs(direction);
    if size.x >= size.y && size.x >= size.z {
        if direction.x > 0.0 {
            return vec3<f32>(face_uv(direction, x, z, -y), 0.0);
        }
        return vec3<f32>(face_uv(direction, -x, -z, -y), 3.0);
    }
    if size.y >= size.z {
        if direction.y > 0.0 {
            return vec3<f32>(face_uv(direction, y, x, -z), 1.0);
        }
        return vec3<f32>(face_uv(direction, -y, x, z), 4.0);
    }
    if direction.z > 0.0 {
        return vec3<f32>(face_uv(direction, z, -x, -y), 2.0);
    }
    return vec3<f32>(face_uv(direction, -z, x, -y), 5.0);
}

// The sky's images as seen along a direction, each made so many halvings smaller and so
// blurred, without the sun, the moon and the stars.
fn sky_blurred(direction: vec3<f32>, level: f32) -> vec3<f32> {
    let at = sky_cell(sky_turned(direction));
    switch u32(at.z) {
        case 0u {
            let shown = textureSampleLevel(sky_right, sky_sampler, at.xy, level).rgb;
            return sky_shown(shown, globals.sky_faces_plus.x);
        }
        case 1u {
            let shown = textureSampleLevel(sky_up, sky_sampler, at.xy, level).rgb;
            return sky_shown(shown, globals.sky_faces_plus.y);
        }
        case 2u {
            let shown = textureSampleLevel(sky_back, sky_sampler, at.xy, level).rgb;
            return sky_shown(shown, globals.sky_faces_plus.z);
        }
        case 3u {
            let shown = textureSampleLevel(sky_left, sky_sampler, at.xy, level).rgb;
            return sky_shown(shown, globals.sky_faces_minus.x);
        }
        case 4u {
            let shown = textureSampleLevel(sky_down, sky_sampler, at.xy, level).rgb;
            return sky_shown(shown, globals.sky_faces_minus.y);
        }
        default {
            let shown = textureSampleLevel(sky_front, sky_sampler, at.xy, level).rgb;
            return sky_shown(shown, globals.sky_faces_minus.z);
        }
    }
}

// The same with the haze before it: what a face mirrors of the sky.
fn sky_seen(way: vec3<f32>, level: f32) -> vec3<f32> {
    return sky_through_haze(sky_blurred(way, level) * globals.eye.w, way) / globals.eye.w;
}
