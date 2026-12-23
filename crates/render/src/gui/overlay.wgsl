// The overlay: flat shapes in pixels, drawn over the finished picture.

struct Screen {
    // The picture's width and height in pixels.
    size: vec2<f32>,
    // x: 1 if the target encodes sRGB itself, so the shader writes linear colour.
    flags: vec2<f32>,
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // sRGB, alpha premultiplied.
    @location(1) colour: vec4<f32>,
}

@vertex
fn vertex(
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
) -> Corner {
    var out: Corner;
    out.position = vec4<f32>(
        position.x / screen.size.x * 2.0 - 1.0,
        1.0 - position.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
    out.uv = uv;
    out.colour = colour;
    return out;
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    // Both are sRGB with alpha premultiplied, and are multiplied as they are.
    var colour = in.colour * textureSample(image, image_sampler, in.uv);
    if screen.flags.x > 0.5 {
        let low = colour.rgb / 12.92;
        let high = pow((colour.rgb + 0.055) / 1.055, vec3<f32>(2.4));
        colour = vec4<f32>(select(high, low, colour.rgb <= vec3<f32>(0.04045)), colour.a);
    }
    return colour;
}
