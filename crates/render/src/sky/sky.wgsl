// The sky: six images round the eye, then the sun, the moon and the stars added.
//
// Drawn as one triangle over the whole picture, behind everything.
//
// `globals.wgsl` and `sky_images.wgsl` are put before this file.

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    // Where in the picture: x and y from -1 to 1, y up.
    @location(0) at: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> VertexOut {
    let at = vec2<f32>(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    var out: VertexOut;
    // Depth 0 is the far plane.
    out.clip = vec4<f32>(at, 0.0, 1.0);
    out.at = at;
    return out;
}

// Where a direction falls in the image of the sun or moon, and whether it is in it.
fn body_uv(direction: vec3<f32>, body: vec4<f32>) -> vec3<f32> {
    let towards = body.xyz;
    var hint = vec3<f32>(0.0, 1.0, 0.0);
    if abs(towards.y) > 0.99 {
        hint = vec3<f32>(1.0, 0.0, 0.0);
    }
    let right = normalize(cross(hint, towards));
    let up = cross(towards, right);
    let along = dot(direction, towards);
    let off = vec2<f32>(dot(direction, right), -dot(direction, up)) / max(along, 0.0001);
    let uv = 0.5 + off * body.w;
    let inside = along > 0.0 && body.w > 0.0
        && all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    return vec3<f32>(uv, select(0.0, 1.0, inside));
}

fn hash(cell: vec3<f32>) -> vec3<f32> {
    var p = fract(cell * vec3<f32>(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.xxy + p.yxx) * p.zyx);
}

// The light of the stars in a direction: the sky is cut into cells, and a share of
// them hold one star each.
fn stars(direction: vec3<f32>, face: f32, uv: vec2<f32>) -> f32 {
    let cells = 64.0;
    let cell = floor(uv * cells);
    let chance = hash(vec3<f32>(cell, face * 7.0 + 1.0));
    let where_in = 0.15 + 0.7 * hash(vec3<f32>(cell.yx + 19.0, face + 3.0)).xy;
    let away = length(uv * cells - cell - where_in);
    let star = select(0.0, 1.0, chance.x < globals.bodies.z);
    let bright = chance.y * chance.y;
    return star * (0.04 + 0.5 * bright * bright) * (1.0 - smoothstep(0.015, 0.05, away));
}

@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    let direction = normalize(globals.eye_look.xyz
        + in.at.x * globals.eye_right.xyz
        + in.at.y * globals.eye_up.xyz);

    let x = vec3<f32>(1.0, 0.0, 0.0);
    let y = vec3<f32>(0.0, 1.0, 0.0);
    let z = vec3<f32>(0.0, 0.0, 1.0);
    let uv_right = face_uv(direction, x, z, -y);
    let uv_up = face_uv(direction, y, x, -z);
    let uv_back = face_uv(direction, z, -x, -y);
    let uv_left = face_uv(direction, -x, -z, -y);
    let uv_down = face_uv(direction, -y, x, z);
    let uv_front = face_uv(direction, -z, x, -y);
    // Every image is read, so that each is read as smoothly as the picture needs; the
    // one the direction falls in is kept.
    let right = textureSample(face_right, sky_sampler, uv_right).rgb;
    let up = textureSample(face_up, sky_sampler, uv_up).rgb;
    let back = textureSample(face_back, sky_sampler, uv_back).rgb;
    let left = textureSample(face_left, sky_sampler, uv_left).rgb;
    let down = textureSample(face_down, sky_sampler, uv_down).rgb;
    let front = textureSample(face_front, sky_sampler, uv_front).rgb;
    let sun_at = body_uv(direction, globals.sun);
    let moon_at = body_uv(direction, globals.moon);
    let sun = textureSample(sun_image, sky_sampler, sun_at.xy).rgb * sun_at.z;
    let moon = textureSample(moon_image, sky_sampler, moon_at.xy).rgb * moon_at.z;

    let size = abs(direction);
    var color: vec3<f32>;
    var has: f32;
    var face: f32;
    var uv: vec2<f32>;
    if size.x >= size.y && size.x >= size.z {
        if direction.x > 0.0 {
            color = right; has = globals.sky_faces_plus.x; face = 0.0; uv = uv_right;
        } else {
            color = left; has = globals.sky_faces_minus.x; face = 3.0; uv = uv_left;
        }
    } else if size.y >= size.z {
        if direction.y > 0.0 {
            color = up; has = globals.sky_faces_plus.y; face = 1.0; uv = uv_up;
        } else {
            color = down; has = globals.sky_faces_minus.y; face = 4.0; uv = uv_down;
        }
    } else {
        if direction.z > 0.0 {
            color = back; has = globals.sky_faces_plus.z; face = 2.0; uv = uv_back;
        } else {
            color = front; has = globals.sky_faces_minus.z; face = 5.0; uv = uv_front;
        }
    }
    color = sky_shown(color, has);
    color += stars(direction, face, uv) * globals.bodies.w;
    color += sun * globals.bodies.x + moon * globals.bodies.y;
    return vec4<f32>(to_target(color * globals.eye.w), 1.0);
}
