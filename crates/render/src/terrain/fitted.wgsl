// An image drawn at another size, for a layer of terrain's images.
//
// `srgb.wgsl` and `cover.wgsl` are put before this file.

// One copy of the image: the smallest that is no smaller than what is drawn.
@group(0) @binding(0) var image: texture_2d<f32>;

// Each pixel is the mean of the four round its centre, weighed by nearness, as the image
// holds them, in sRGB. It tiles: a pixel by an edge reads the far edge too.
fn held(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(image));
    let at = uv * vec2<f32>(size) - 0.5;
    let low = vec2<i32>(floor(at));
    let share = at - floor(at);
    var four: array<vec4<f32>, 4>;
    for (var i = 0; i < 4; i++) {
        let texel = textureLoad(image, (low + vec2<i32>(i & 1, i >> 1u) + size) % size, 0);
        four[i] = vec4<f32>(encode_srgb(texel.rgb), texel.a);
    }
    return mix(mix(four[0], four[1], share.x), mix(four[2], four[3], share.x), share.y);
}

// For a target that encodes sRGB itself.
@fragment
fn colour(in: Corner) -> @location(0) vec4<f32> {
    let held = held(in.uv);
    return vec4<f32>(decode_srgb(held.rgb), held.a);
}

// For a target of numbers.
@fragment
fn numbers(in: Corner) -> @location(0) vec4<f32> {
    return held(in.uv);
}
