// The sky's images. `sky/mod.rs` states where each image lies; this does the same
// arithmetic.
//
// `globals.wgsl` is put before this file.

@group(2) @binding(0) var face_right: texture_2d<f32>;
@group(2) @binding(1) var face_up: texture_2d<f32>;
@group(2) @binding(2) var face_back: texture_2d<f32>;
@group(2) @binding(3) var face_left: texture_2d<f32>;
@group(2) @binding(4) var face_down: texture_2d<f32>;
@group(2) @binding(5) var face_front: texture_2d<f32>;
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
