// The interface: rectangles in a plane, in pixels, each with its corners, an outline,
// an image or a glyph and a gradient, worked out for each pixel of the picture.
//
// `srgb.wgsl` is put before this file.

struct View {
    // The layer's pixels to clip space.
    matrix: mat4x4<f32>,
    // rgb: what a colour is multiplied by, in linear light.
    light: vec4<f32>,
    // x: what the target takes: 0 sRGB numbers, 1 linear light, 2 sRGB numbers after
    // the light. y: how many of the layer's pixels a quad is drawn wider by for each
    // unit of clip w, which leaves room for an edge to fade.
    how: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var glyphs: texture_2d<f32>;
@group(1) @binding(1) var image: texture_2d<f32>;
@group(1) @binding(2) var smooth_sampler: sampler;
@group(1) @binding(3) var nearest_sampler: sampler;
// First three entries for each gradient: where u runs and its start, then how it tiles;
// its first colour stop and their count, its first alpha stop and their count; where v
// runs and its start, then its shape: 0 a line, -1 round, more a sweep of that share of
// a turn. Then the stops: t and a colour, or t and an alpha.
@group(2) @binding(0) var<storage, read> gradients: array<vec4<f32>>;

const SOLID: u32 = 0u;
const GLYPH: u32 = 1u;
const IMAGE: u32 = 2u;
const PIXELATED: u32 = 3u;
const GROUP: u32 = 4u;
// A viewport's picture, in sRGB numbers or in linear light.
const VIEW: u32 = 5u;
const LINEAR_VIEW: u32 = 6u;
// A blurred box: outside another box, or, in the quad's own, outside the blurred one.
const SHADOW: u32 = 7u;
const INSET: u32 = 8u;

const ROUND: u32 = 0u;
const BEVEL: u32 = 1u;

const NO_GRADIENT: u32 = 0xffffffffu;

struct Quad {
    // Its centre, and half its width and height.
    @location(0) place: vec4<f32>,
    @location(1) clip: vec4<f32>,
    @location(2) corners: vec4<f32>,
    @location(3) colour: vec4<f32>,
    // Where on its image or texture: of the whole for an image, else in texels. For a
    // shadow, the other box: its middle from the quad's, and half its sides, less than 0
    // for none.
    @location(4) uv: vec4<f32>,
    // How often that repeats, or for a group the layer's pixel its texture starts at, then
    // the cosine and sine of its turn. For a shadow, the first two corners of the other
    // box; the last two are the last two of `band`.
    @location(5) tile_turn: vec4<f32>,
    // The band between two distances outside the edge, then for a group the texels to a
    // pixel. For a shadow, first how far it is blurred: its standard deviation.
    @location(6) band: vec4<f32>,
    // Its paint, its join, 1 for a band, its gradient.
    @location(7) what: vec4<u32>,
}

struct Corner {
    @builtin(position) position: vec4<f32>,
    // In the layer, then from the quad's centre along its own axes.
    @location(0) at: vec4<f32>,
    @location(1) @interpolate(flat) half_band: vec4<f32>,
    @location(2) @interpolate(flat) clip: vec4<f32>,
    @location(3) @interpolate(flat) corners: vec4<f32>,
    @location(4) @interpolate(flat) colour: vec4<f32>,
    @location(5) @interpolate(flat) uv: vec4<f32>,
    @location(6) @interpolate(flat) tile: vec4<f32>,
    @location(7) @interpolate(flat) what: vec4<u32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, quad: Quad) -> Corner {
    // A strip of four corners: left top, right top, left bottom, right bottom.
    let side = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u)) * 2.0 - 1.0;
    let turn = quad.tile_turn.zw;
    var reach = quad.place.zw;
    if quad.what.z == 1u {
        reach += max(quad.band.y, 0.0);
    }
    if quad.what.x == SHADOW {
        reach += quad.band.x * 3.0;
    }
    // Room for the edge to fade, as wide as a pixel of the picture is here.
    let plain = side * reach;
    let there = quad.place.xy
        + vec2<f32>(plain.x * turn.x - plain.y * turn.y, plain.x * turn.y + plain.y * turn.x);
    let w = max((view.matrix * vec4<f32>(there, 0.0, 1.0)).w, 0.0);
    let local = side * (reach + view.how.y * w);
    let at = quad.place.xy
        + vec2<f32>(local.x * turn.x - local.y * turn.y, local.x * turn.y + local.y * turn.x);

    var out: Corner;
    out.position = view.matrix * vec4<f32>(at, 0.0, 1.0);
    out.at = vec4<f32>(at, local);
    out.half_band = vec4<f32>(quad.place.zw, quad.band.xy);
    out.clip = quad.clip;
    out.corners = quad.corners;
    out.colour = quad.colour;
    out.uv = quad.uv;
    out.tile = vec4<f32>(quad.tile_turn.xy, quad.band.zw);
    out.what = quad.what;
    return out;
}

// How much of a pixel `wide` wide at `x` lies between `low` and `high`.
fn between(x: f32, low: f32, high: f32, wide: f32) -> f32 {
    return clamp((high - x) / wide + 0.5, 0.0, 1.0) - clamp((low - x) / wide + 0.5, 0.0, 1.0);
}

// How far `p` is outside the rectangle's edge, less than 0 inside, then which way that
// grows, whose length is how fast. Beyond a square corner it follows `join`.
fn outside(p: vec2<f32>, extent: vec2<f32>, radius: f32, join: u32) -> vec3<f32> {
    let q = abs(p) - extent + radius;
    let way = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    if q.x > 0.0 && q.y > 0.0 {
        if radius > 0.0 || join == ROUND {
            let far = length(q);
            return vec3<f32>(far - radius, way * q / far);
        }
        if join == BEVEL {
            return vec3<f32>(q.x + q.y, way);
        }
    }
    if q.x > q.y {
        return vec3<f32>(q.x - radius, way.x, 0.0);
    }
    return vec3<f32>(q.y - radius, 0.0, way.y);
}

// The radius of the corner of the quarter a pixel is in.
fn radius_at(p: vec2<f32>, extent: vec2<f32>, corners: vec4<f32>) -> f32 {
    let by_side = select(corners.xw, corners.yz, p.x >= 0.0);
    return clamp(select(by_side.x, by_side.y, p.y >= 0.0), 0.0, min(extent.x, extent.y));
}

// The share of what is left of a place that a bell curve round it holds, twice over.
fn left_of(x: vec2<f32>) -> vec2<f32> {
    let a = abs(x);
    var under = 1.0 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
    under *= under;
    return 0.5 + 0.5 * sign(x) * (1.0 - 1.0 / (under * under));
}

// How much a box blurred by a bell curve `deep` wide covers `p`: exact along x, summed
// down y.
fn blurred(p: vec2<f32>, extent: vec2<f32>, corners: vec4<f32>, deep: f32) -> f32 {
    if extent.x <= 0.0 || extent.y <= 0.0 {
        return 0.0;
    }
    let radius = radius_at(p, extent, corners);
    let start = clamp(-3.0 * deep, p.y - extent.y, p.y + extent.y);
    let end = clamp(3.0 * deep, p.y - extent.y, p.y + extent.y);
    let step = (end - start) / 8.0;
    var sum = 0.0;
    for (var i = 0.5; i < 8.0; i += 1.0) {
        let y = start + step * i;
        let into = min(extent.y - radius - abs(p.y - y), 0.0);
        let half = extent.x - radius + sqrt(max(radius * radius - into * into, 0.0));
        let ends = left_of((p.x + vec2<f32>(-half, half)) * 0.70710678 / deep);
        sum += (ends.y - ends.x) * exp(-0.5 * y * y / (deep * deep));
    }
    return clamp(sum * step / (2.50662827 * deep), 0.0, 1.0);
}

// The share of the pixel a shadow covers.
fn shaded(in: Corner, local_dx: vec2<f32>, local_dy: vec2<f32>) -> f32 {
    let wide = max(length(local_dx), length(local_dy));
    let deep = max(in.half_band.z, wide * 0.35);
    let own = in.at.zw;
    let other = own - in.uv.xy;
    if in.what.x == INSET {
        return covered(own, in.half_band, in.corners, vec2<u32>(0u), local_dx, local_dy)
            * (1.0 - blurred(other, in.uv.zw, in.tile, deep));
    }
    var alpha = blurred(own, in.half_band.xy, in.corners, deep);
    if in.uv.z >= 0.0 {
        let box = vec4<f32>(in.uv.zw, 0.0, 0.0);
        alpha *= 1.0 - covered(other, box, in.tile, vec2<u32>(0u), local_dx, local_dy);
    }
    return alpha;
}

// The share of the pixel at `p` that a shape covers: half its sides and its band, its
// corners, and its join and whether it is only its band.
fn covered(p: vec2<f32>, half_band: vec4<f32>, corners: vec4<f32>, join_band: vec2<u32>,
    local_dx: vec2<f32>, local_dy: vec2<f32>) -> f32 {
    let extent = half_band.xy;
    let wide = max(vec2<f32>(length(vec2<f32>(local_dx.x, local_dy.x)),
        length(vec2<f32>(local_dx.y, local_dy.y))), vec2<f32>(1e-6));
    let radius = radius_at(p, extent, corners);
    let banded = join_band.y == 1u;
    if !banded && radius == 0.0 {
        return between(p.x, -extent.x, extent.x, wide.x) * between(p.y, -extent.y, extent.y, wide.y);
    }
    let edge = outside(p, extent, radius, join_band.x);
    let span = max(length(vec2<f32>(dot(edge.yz, local_dx), dot(edge.yz, local_dy))), 1e-6);
    if banded {
        let band = half_band.zw;
        return max(between(edge.x, band.x, band.y, span), 0.0);
    }
    // A shape thinner than the pixel covers no more of it than its own width.
    let thin = min(2.0 * extent / wide, vec2<f32>(1.0));
    return clamp(0.5 - edge.x / span, 0.0, 1.0) * thin.x * thin.y;
}

// A texture with no smaller copies read at a texel, over the whole of the pixel's
// footprint where that covers several.
fn tapped(what: texture_2d<f32>, uv: vec4<f32>, t: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let size = uv.zw - uv.xy;
    let low = min(min(uv.xy, uv.zw) + 0.5, (uv.xy + uv.zw) * 0.5);
    let high = max(max(uv.xy, uv.zw) - 0.5, (uv.xy + uv.zw) * 0.5);
    let texels = vec2<f32>(textureDimensions(what));
    let across = dx * size;
    let down = dy * size;
    let taps = clamp(ceil(max(length(across), length(down)) - 0.05), 1.0, 4.0);
    var sum = vec4<f32>(0.0);
    for (var y = 0.5; y < taps; y += 1.0) {
        for (var x = 0.5; x < taps; x += 1.0) {
            let at = uv.xy + t * size + across * (x / taps - 0.5) + down * (y / taps - 0.5);
            sum += textureSampleLevel(what, smooth_sampler, clamp(at, low, high) / texels, 0.0);
        }
    }
    return sum / (taps * taps);
}

// The image, repeated, in sRGB with straight alpha. The derivatives are those of the
// place before it wraps, so no seam shows where it does.
fn image_at(in: Corner, t: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let size = in.uv.zw - in.uv.xy;
    let tile = in.tile.xy;
    let texels = max(abs(size) * vec2<f32>(textureDimensions(image)), vec2<f32>(1e-3));
    let run_dx = dx * tile;
    let run_dy = dy * tile;
    let pixelated = in.what.x == PIXELATED;
    // Half a texel of the copy that is read, so nothing beside its part shows.
    var foot = max(abs(run_dx), abs(run_dy)) * texels;
    if pixelated {
        foot = vec2<f32>(1.0);
    }
    let inset = min(0.5 * max(foot, vec2<f32>(1.0)) / texels, vec2<f32>(0.5));
    let run = clamp(t * tile, min(inset, tile * 0.5), max(tile - inset, tile * 0.5));
    let cell = min(floor(run), max(ceil(tile) - 1.0, vec2<f32>(0.0)));
    var part = run - cell;
    // A whole image that repeats runs on into its next copy.
    let whole = abs(size) == vec2<f32>(1.0);
    part = select(clamp(part, inset, 1.0 - inset), part, whole);
    let uv = in.uv.xy + part * size;
    if pixelated {
        return encoded(textureSampleLevel(image, nearest_sampler, uv, 0.0));
    }
    return encoded(textureSampleGrad(image, smooth_sampler, uv, run_dx * size, run_dy * size));
}

fn encoded(colour: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(encode_srgb(colour.rgb), colour.a);
}

// The stop values round `t` mixed, of `count` stops from `first`.
fn between_stops(first: u32, count: u32, t: f32) -> vec3<f32> {
    var before = gradients[first];
    if t < before.x {
        return before.yzw;
    }
    for (var i = first + 1u; i < first + count; i += 1u) {
        let next = gradients[i];
        if t < next.x {
            return mix(before.yzw, next.yzw, (t - before.x) / (next.x - before.x));
        }
        before = next;
    }
    return before.yzw;
}

fn gradient_at(index: u32, at: vec2<f32>) -> vec4<f32> {
    let run = gradients[index * 3u];
    let stops = vec4<u32>(gradients[index * 3u + 1u]);
    let across = gradients[index * 3u + 2u];
    var t = dot(run.xy, at) + run.z;
    if across.w != 0.0 {
        let v = dot(across.xy, at) + across.z;
        if across.w < 0.0 {
            t = length(vec2<f32>(t, v));
        } else if t != 0.0 || v != 0.0 {
            t = fract(atan2(v, t) / 6.2831853) / across.w;
        }
    }
    if run.w == 1.0 {
        t = fract(t);
    } else if run.w == 2.0 {
        t = 1.0 - abs(1.0 - 2.0 * fract(t * 0.5));
    }
    return vec4<f32>(between_stops(stops.x, stops.y, t), between_stops(stops.z, stops.w, t).x);
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    // Taken here, where every pixel comes, and never inside a branch.
    let dx = dpdx(in.at);
    let dy = dpdy(in.at);

    let wide = max(vec2<f32>(length(vec2<f32>(dx.x, dy.x)), length(vec2<f32>(dx.y, dy.y))),
        vec2<f32>(1e-6));
    var cover = 0.0;
    if in.what.x == SHADOW || in.what.x == INSET {
        cover = shaded(in, dx.zw, dy.zw);
    } else {
        cover = covered(in.at.zw, in.half_band, in.corners, in.what.yz, dx.zw, dy.zw);
    }
    var alpha = cover
        * between(in.at.x, in.clip.x, in.clip.z, wide.x)
        * between(in.at.y, in.clip.y, in.clip.w, wide.y);
    if !(alpha > 0.0) {
        discard;
    }

    var colour = in.colour;
    let paint = in.what.x;
    if paint != SOLID && paint != SHADOW && paint != INSET {
        let whole = max(in.half_band.xy * 2.0, vec2<f32>(1e-6));
        let t = in.at.zw / whole + 0.5;
        let t_dx = dx.zw / whole;
        let t_dy = dy.zw / whole;
        if paint == GLYPH {
            colour.a *= tapped(glyphs, in.uv, t, t_dx, t_dy).r;
        } else if paint == GROUP {
            // By where the pixel is in the layer, however the rectangle is turned.
            let size = max(in.uv.zw - in.uv.xy, vec2<f32>(1e-6));
            let there = ((in.at.xy - in.tile.xy) * in.tile.z - in.uv.xy) / size;
            let by = in.tile.z / size;
            let drawn = tapped(image, in.uv, there, dx.xy * by, dy.xy * by);
            colour *= vec4<f32>(drawn.rgb / max(drawn.a, 1e-4), drawn.a);
        } else if paint == VIEW || paint == LINEAR_VIEW {
            let texels = vec2<f32>(textureDimensions(image));
            var drawn = tapped(image, vec4<f32>(0.0, 0.0, texels), t, t_dx, t_dy);
            drawn = vec4<f32>(drawn.rgb / max(drawn.a, 1e-4), drawn.a);
            if paint == LINEAR_VIEW {
                drawn = encoded(drawn);
            }
            colour *= drawn;
        } else {
            colour *= image_at(in, t, t_dx, t_dy);
        }
    }
    if in.what.w != NO_GRADIENT {
        colour *= gradient_at(in.what.w, in.at.xy);
    }
    alpha *= colour.a;
    var rgb = colour.rgb;
    if view.how.x > 0.5 {
        rgb = clamp(decode_srgb(rgb) * view.light.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        if view.how.x > 1.5 {
            rgb = encode_srgb(rgb);
        }
    }
    return vec4<f32>(rgb * alpha, alpha);
}
