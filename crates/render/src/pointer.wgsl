// The mouse pointer: one image drawn flat over the finished picture.

struct Pointer {
    // Its left, top, right and bottom edges in clip space.
    rect: vec4<f32>,
    // x: 1 if the target does not encode sRGB itself.
    flags: vec4<f32>,
}

@group(0) @binding(0) var<uniform> pointer: Pointer;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Corner {
    // A strip of four corners: left top, right top, left bottom, right bottom.
    let uv = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u));
    var out: Corner;
    out.position = vec4<f32>(mix(pointer.rect.xy, pointer.rect.zw, uv), 0.5, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    let texel = textureSampleLevel(image, image_sampler, in.uv, 0.0);
    var colour = texel.rgb;
    if pointer.flags.x > 0.5 {
        let low = colour * 12.92;
        let high = 1.055 * pow(colour, vec3<f32>(1.0 / 2.4)) - 0.055;
        colour = select(high, low, colour <= vec3<f32>(0.0031308));
    }
    return vec4<f32>(colour, texel.a);
}
