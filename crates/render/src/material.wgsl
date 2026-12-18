// What blocks are made of: for each material a pattern worked out from hashed numbers,
// and for each finish what is moulded into a face. Nothing here is read from an image.
//
// `wgpu_renderer.rs` puts the materials' and finishes' numbers before this file, as
// `M_...` and `F_...`.

// A number from 0 to 1 for each corner of a grid of unit cells, the same on every
// device.
fn cell_value(cell: vec3<i32>) -> f32 {
    // WGSL wants parentheses where `*` and `^` meet.
    var n = (bitcast<u32>(cell.x) * 0x8da6b343u)
        ^ (bitcast<u32>(cell.y) * 0xd8163841u)
        ^ (bitcast<u32>(cell.z) * 0xcb1ab31fu);
    n = (n ^ (n >> 15u)) * 0x2c1b3c6du;
    n = (n ^ (n >> 12u)) * 0x297a2d39u;
    n = n ^ (n >> 15u);
    return f32(n >> 8u) / 16777216.0;
}

// Those numbers joined smoothly through space.
fn smooth_value(at: vec3<f32>) -> f32 {
    let cell = vec3<i32>(floor(at));
    let f = fract(at);
    let w = f * f * (3.0 - 2.0 * f);
    let x00 = mix(cell_value(cell), cell_value(cell + vec3<i32>(1, 0, 0)), w.x);
    let x10 = mix(cell_value(cell + vec3<i32>(0, 1, 0)), cell_value(cell + vec3<i32>(1, 1, 0)), w.x);
    let x01 = mix(cell_value(cell + vec3<i32>(0, 0, 1)), cell_value(cell + vec3<i32>(1, 0, 1)), w.x);
    let x11 = mix(cell_value(cell + vec3<i32>(0, 1, 1)), cell_value(cell + vec3<i32>(1, 1, 1)), w.x);
    return mix(mix(x00, x10, w.y), mix(x01, x11, w.y), w.z);
}

// The same over a face. `salt` gives a different set of numbers.
fn value2(cell: vec2<i32>, salt: i32) -> f32 {
    return cell_value(vec3<i32>(cell, salt));
}

fn smooth2(at: vec2<f32>, salt: i32) -> f32 {
    let cell = vec2<i32>(floor(at));
    let f = fract(at);
    let w = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(value2(cell, salt), value2(cell + vec2<i32>(1, 0), salt), w.x),
        mix(value2(cell + vec2<i32>(0, 1), salt), value2(cell + vec2<i32>(1, 1), salt), w.x),
        w.y,
    );
}

// Three sizes of it laid over each other, 0 to 1.
fn cloud(at: vec2<f32>, salt: i32) -> f32 {
    // Each is turned against the last, so the grid they are made on does not show.
    let turn = mat2x2<f32>(1.62, 1.21, -1.21, 1.62);
    let second = turn * at + vec2<f32>(11.3, 4.7);
    let third = turn * second + vec2<f32>(3.1, 17.9);
    return (smooth2(at, salt) + 0.5 * smooth2(second, salt) + 0.25 * smooth2(third, salt)) / 1.75;
}

// 1 where a number is a half, falling to 0 at 0 and at 1: a line where a cloud
// crosses its middle.
fn ridge(value: f32) -> f32 {
    return 1.0 - abs(2.0 * value - 1.0);
}

// A face cut into cells round scattered points. x: how far the nearest point is.
// y: how far the edge of its cell is, about. z: a number for the cell.
fn cells(at: vec2<f32>, salt: i32) -> vec3<f32> {
    let base = vec2<i32>(floor(at));
    let f = fract(at);
    var nearest = 8.0;
    var next = 8.0;
    var number = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let cell = base + vec2<i32>(i, j);
            let point = vec2<f32>(f32(i), f32(j))
                + vec2<f32>(value2(cell, salt), value2(cell, salt + 57))
                - f;
            let d = dot(point, point);
            if d < nearest {
                next = nearest;
                nearest = d;
                number = value2(cell, salt + 113);
            } else if d < next {
                next = d;
            }
        }
    }
    return vec3<f32>(sqrt(nearest), sqrt(next) - sqrt(nearest), number);
}

// A wall of bricks of this size in studs. Every other row is moved along by `shift`
// of a brick, and each row by a share `wander` of a number of its own. xy: where in
// the brick, 0 to 1. z: a number for the brick. w: how far the nearest joint is, in
// studs.
fn bricks(at: vec2<f32>, size: vec2<f32>, shift: f32, wander: f32, salt: i32) -> vec4<f32> {
    let row = floor(at.y / size.y);
    let odd = row - 2.0 * floor(row * 0.5);
    let along = at.x / size.x + shift * odd + wander * value2(vec2<i32>(i32(row), 91), salt);
    let inside = vec2<f32>(fract(along), fract(at.y / size.y));
    let edge = min(
        min(inside.x, 1.0 - inside.x) * size.x,
        min(inside.y, 1.0 - inside.y) * size.y,
    );
    let number = value2(vec2<i32>(i32(floor(along)), i32(row)), salt + 7);
    return vec4<f32>(inside, number, edge);
}

struct Pattern {
    // What the block's colour is multiplied by, about 1 on the whole.
    tint: vec3<f32>,
    // How high the face stands here, in studs.
    height: f32,
    // How much light of the block's own colour the face gives off.
    glow: f32,
}

// A material's pattern at a point of a face, in studs. `salt` differs from face to
// face, so no two faces of a block are alike.
fn pattern(kind: u32, at: vec2<f32>, salt: i32) -> Pattern {
    var tint = vec3<f32>(1.0);
    var height = 0.0;
    var glow = 0.0;
    switch kind {
        case M_WOOD {
            // Fine lines along the grain, wandering a little, in broader bands.
            let warp = cloud(at * vec2<f32>(0.4, 1.3), salt);
            let streak = smooth2(vec2<f32>(at.x * 0.6, at.y * 26.0 + warp * 22.0), salt + 1);
            let band = smooth2(vec2<f32>(at.x * 0.2, at.y * 5.0 + warp * 8.0), salt + 2);
            tint = (0.72 + 0.4 * streak + 0.16 * band)
                * mix(vec3<f32>(1.1, 0.93, 0.95), vec3<f32>(0.98, 1.0, 1.03), streak);
            height = streak * 0.006;
        }
        case M_WOODPLANKS {
            let plank = bricks(at, vec2<f32>(4.5, 0.95), 0.0, 1.0, salt);
            let gap = smoothstep(0.0, 0.02, plank.w);
            let blot = cloud(at * vec2<f32>(0.9, 2.2), salt + 3);
            tint = (0.9 + 0.12 * plank.z) * (0.78 + 0.44 * blot) * mix(0.75, 1.0, gap)
                * mix(vec3<f32>(0.97, 1.02, 0.97), vec3<f32>(1.0, 0.99, 1.04), blot);
            height = gap * 0.008 + blot * 0.004;
        }
        case M_MARBLE {
            // White veins where two clouds cross their middles.
            let bend = cloud(at * 0.6, salt + 5) * 2.0;
            let vein = pow(ridge(cloud(at * 1.3 + bend, salt)), 24.0);
            let thin = pow(ridge(cloud(at * 2.3 + 7.0 - bend, salt + 2)), 30.0);
            tint = vec3<f32>(0.8 + 0.2 * cloud(at * 0.8, salt + 3) + 1.1 * vein + 0.6 * thin);
        }
        case M_BASALT {
            let lump = cloud(at * 1.6, salt);
            let crack = 1.0 - pow(ridge(cloud(at * 0.9 + lump, salt + 1)), 16.0);
            let crag = ridge(cloud(at * 2.6 + 9.0, salt + 3));
            height = lump * 0.07 + crack * 0.04 + crag * crag * 0.03
                + smooth2(at * 9.0, salt + 2) * 0.008;
            tint = vec3<f32>((0.65 + 0.5 * lump + 0.2 * crag) * mix(0.85, 1.0, crack));
        }
        case M_SLATE {
            let lump = cloud(at * 1.1, salt);
            let fine = cloud(at * 4.0, salt + 1);
            let flake = ridge(cloud(at * vec2<f32>(0.8, 1.6) + 3.0, salt + 2));
            height = lump * 0.05 + flake * flake * flake * 0.035 + fine * 0.016;
            tint = vec3<f32>(0.95 + 0.1 * fine);
        }
        case M_CRACKEDLAVA {
            // Dark plates, and the block's colour glowing in the cracks between.
            let plate = cells(at * 0.75 + cloud(at * 1.5, salt + 3) * 0.5, salt);
            let crack = 1.0 - smoothstep(0.0, 0.04, plate.y);
            let rock = cloud(at * 3.0, salt + 1);
            let heat = cloud(at * 0.8, salt + 2);
            tint = vec3<f32>(0.4 + 1.2 * rock) * (1.0 - 0.6 * crack);
            glow = crack * heat * heat;
            height = (1.0 - crack) * 0.04 + rock * 0.05;
        }
        case M_CONCRETE {
            let blot = cloud(at * 0.8, salt);
            tint = vec3<f32>(0.96 + 0.08 * blot);
            height = smooth2(at * 14.0, salt + 1) * 0.004 + blot * 0.004;
        }
        case M_LIMESTONE {
            let lump = cloud(at * 1.3, salt);
            let pit = smoothstep(0.6, 0.8, cloud(at * 4.0, salt + 2));
            height = lump * 0.04 + cloud(at * 5.0, salt + 1) * 0.016 - pit * 0.02;
            tint = vec3<f32>(0.95 + 0.12 * lump - 0.1 * pit);
        }
        case M_GRANITE {
            // Dark and pale flecks in grey.
            let fleck = smooth2(at * 23.0, salt + 1);
            let dark = smoothstep(0.55, 0.75, smooth2(at * 11.0, salt) * 0.6 + fleck * 0.4);
            let pale = smoothstep(0.6, 0.8, smooth2(at * 6.0, salt + 2) * 0.5 + fleck * 0.5);
            tint = mix(vec3<f32>(1.0), vec3<f32>(0.62, 0.55, 0.52), dark) + pale * 0.25;
            height = fleck * 0.004;
        }
        case M_PAVEMENT {
            // Slabs twice as long as wide, laid in pairs that turn from square to square.
            let side = 1.4;
            let square = floor(at / side);
            let odd = (i32(square.x) + i32(square.y)) & 1;
            var inside = fract(at / side);
            if odd == 1 {
                inside = inside.yx;
            }
            let half = fract(inside.y * 2.0);
            let edge = min(min(inside.x, 1.0 - inside.x), min(half, 1.0 - half) * 0.5) * side;
            let slab = vec2<i32>(square) * 2 + vec2<i32>(i32(inside.y * 2.0), odd);
            let joint = smoothstep(0.015, 0.06, edge);
            tint = vec3<f32>((0.93 + 0.14 * value2(slab, salt)) * mix(0.45, 1.0, joint)
                * (0.95 + 0.1 * cloud(at * 2.0, salt + 1)));
            height = joint * 0.03;
        }
        case M_BRICK {
            let brick = bricks(at, vec2<f32>(1.25, 0.5), 0.5, 0.0, salt);
            let mortar = smoothstep(0.03, 0.07, brick.w);
            let rough = cloud(at * 5.0, salt + 1);
            let face = mix(
                vec3<f32>(1.02, 0.84, 0.82),
                vec3<f32>(1.08, 1.06, 1.08),
                smoothstep(0.3, 0.7, brick.z),
            ) * (0.9 + 0.2 * rough);
            tint = mix(vec3<f32>(1.12, 1.08, 0.96), face, mortar);
            height = mortar * 0.035 + rough * 0.01;
        }
        case M_PEBBLE {
            let bend = (cloud(at * 2.0, salt + 2) - 0.5) * 0.6;
            let stone = cells(at * vec2<f32>(2.6, 3.4) + bend, salt);
            let between = smoothstep(0.0, 0.3, stone.y);
            height = between * (1.0 - 0.6 * stone.x) * 0.09;
            tint = vec3<f32>((0.78 + 0.4 * stone.z) * mix(0.8, 1.0, between)
                * (0.9 + 0.2 * smooth2(at * 12.0, salt + 1)));
        }
        case M_COBBLESTONE {
            // Larger stones, wider than they are high, with flat faces.
            let bend = (cloud(at * 1.4, salt + 2) - 0.5) * 0.9;
            let stone = cells(at * vec2<f32>(1.3, 2.2) + bend, salt);
            let between = smoothstep(0.0, 0.12, stone.y);
            let worn = cloud(at * 4.0, salt + 1);
            height = between * 0.06 + worn * 0.02 + stone.z * 0.02;
            tint = vec3<f32>((0.75 + 0.4 * stone.z) * mix(0.72, 1.0, between) * (0.85 + 0.3 * worn));
        }
        case M_ROCK {
            let lump = cloud(at * 2.4, salt);
            let crag = ridge(cloud(at * 3.6 + 5.0, salt + 1));
            height = lump * 0.07 + crag * crag * 0.05;
            tint = vec3<f32>(0.3 + 0.9 * lump + 0.5 * crag * crag);
        }
        case M_SANDSTONE {
            // Faint layers.
            let layer = smooth2(vec2<f32>(at.x * 0.3, at.y * 3.0), salt);
            let grit = cloud(at * 2.0, salt + 1);
            tint = (0.93 + 0.05 * layer + 0.09 * grit) * vec3<f32>(1.02, 1.0, 0.99);
            height = grit * 0.008 + smooth2(at * 16.0, salt + 2) * 0.003;
        }
        case M_CORRODEDMETAL {
            // Rust, with patches of bare metal showing through.
            let patch_edge = 0.2 * (cloud(at * 5.0, salt + 1) - 0.5);
            let rust = smoothstep(0.33, 0.5, cloud(at * 1.3, salt) + patch_edge);
            let crust = 0.6 * cloud(at * 6.0, salt + 2) + 0.4 * cloud(at * 1.1, salt + 4);
            tint = mix(
                vec3<f32>(0.85, 0.95, 1.12),
                mix(vec3<f32>(1.0, 0.6, 0.35), vec3<f32>(1.4, 1.0, 0.6), crust),
                rust,
            );
            height = rust * (0.01 + crust * 0.015);
        }
        case M_DIAMONDPLATE {
            // A raised lozenge in every third of a stud, leaning one way and then the
            // other.
            let square = floor(at * 3.0);
            let from_middle = fract(at * 3.0) - 0.5;
            var along = vec2<f32>(from_middle.x + from_middle.y, from_middle.x - from_middle.y) * 0.7071;
            if ((i32(square.x) + i32(square.y)) & 1) == 1 {
                along = along.yx;
            }
            let boss = 1.0 - smoothstep(0.5, 1.0, length(along / vec2<f32>(0.56, 0.13)));
            height = boss * 0.03;
            tint = vec3<f32>(0.9 + 0.5 * boss);
        }
        case M_FOIL {
            // Creases, mostly running across.
            let bend = cloud(at * 0.9, salt + 1) * 1.5;
            let wide = vec2<f32>(at.x * 1.6, at.y * 3.2);
            height = ridge(cloud(wide + bend, salt)) * 0.09
                + ridge(cloud(wide * 2.3 - bend, salt + 2)) * 0.04;
            tint = vec3<f32>(0.75 + 4.0 * height);
        }
        case M_METAL {
            tint = vec3<f32>(0.97 + 0.06 * smooth2(vec2<f32>(at.x * 2.0, at.y * 30.0), salt));
        }
        case M_GRASS, M_LEAFYGRASS {
            // Flecks of green and of pink in grey.
            let blade = cloud(at * 9.0, salt);
            let fleck = cloud(at * 14.0, salt + 1);
            let patch_ = cloud(at * 1.3, salt + 3);
            tint = vec3<f32>(0.4 + 0.9 * blade + 0.3 * patch_)
                + vec3<f32>(-0.12, 0.14, -0.1) * smoothstep(0.45, 0.7, cloud(at * 5.0, salt + 2))
                + vec3<f32>(0.2, -0.08, 0.02) * smoothstep(0.55, 0.75, fleck);
            height = (blade + fleck) * 0.012;
            if kind == M_LEAFYGRASS {
                // Small fallen leaves, brown to red.
                let leaf = cells(at * 5.0 + cloud(at * 4.0, salt + 6), salt + 5);
                let fallen = (1.0 - smoothstep(0.2, 0.4, leaf.x)) * step(0.6, leaf.z);
                let brown = mix(vec3<f32>(1.3, 0.8, 0.4), vec3<f32>(0.7, 0.3, 0.3), fract(leaf.z * 7.0));
                tint = mix(tint * (0.8 + 0.4 * patch_), brown, fallen);
            }
        }
        case M_SAND {
            // Ripples, as the wind leaves them.
            let drift = cloud(at * 0.7, salt) * 11.0 + at.x * 0.8;
            let ripple = sin(at.y * 8.0 + drift) * 0.5 + 0.5;
            height = ripple * ripple * 0.03 + cloud(at * 9.0, salt + 1) * 0.004;
            tint = vec3<f32>(0.98 + 0.03 * ripple);
        }
        case M_FABRIC {
            // Threads, never quite even.
            let uneven = cloud(at * 3.0, salt);
            let warp = sin(at.x * 110.0 + uneven * 5.0);
            let weft = sin(at.y * 110.0 + uneven * 5.0);
            height = (warp * 0.7 + weft * 0.3) * 0.0025;
            tint = vec3<f32>(0.98 + 0.006 * warp + 0.05 * (uneven - 0.5));
        }
        case M_SNOW {
            let drift = cloud(at * 1.4, salt);
            height = drift * 0.04 + cloud(at * 7.0, salt + 1) * 0.012;
            tint = vec3<f32>(0.975 + 0.05 * drift);
        }
        case M_MUD {
            let lump = cloud(at * 1.6 + 3.0, salt);
            let clod = cloud(at * 5.0, salt + 1);
            tint = vec3<f32>(0.3 + 0.8 * lump + 0.6 * smoothstep(0.2, 0.8, clod));
            height = lump * 0.04 + clod * 0.025;
        }
        case M_GROUND {
            let lump = cloud(at * 1.5, salt);
            let grit = cloud(at * 9.0, salt + 1);
            tint = (0.45 + 0.5 * lump + 0.6 * grit) * mix(
                vec3<f32>(1.1, 1.0, 0.86),
                vec3<f32>(0.95, 1.0, 1.08),
                cloud(at * 3.0, salt + 2),
            );
            height = lump * 0.02 + grit * 0.025;
        }
        case M_ASPHALT {
            let grit = cloud(at * 11.0, salt);
            let fine = smooth2(at * 31.0, salt + 1);
            height = grit * 0.016 + fine * 0.005;
            tint = vec3<f32>(0.92 + 0.12 * grit + 0.04 * fine);
        }
        case M_SALT {
            // Dry plates with cracks between.
            let plate = cells(at * 0.9 + cloud(at * 1.6, salt + 2) * 0.8, salt);
            let crack = smoothstep(0.0, 0.03, plate.y);
            let fine = cloud(at * 9.0, salt + 1);
            tint = vec3<f32>((0.97 + 0.06 * fine) * mix(0.88, 1.0, crack));
            height = crack * 0.025 + plate.z * 0.01 + fine * 0.006;
        }
        case M_ICE {
            let frost = smoothstep(0.25, 0.75, cloud(at * 1.4 + cloud(at * 0.9, salt + 1) * 1.5, salt));
            let fine = cloud(at * 5.0, salt + 2);
            tint = (0.55 + 0.6 * frost + 0.3 * fine)
                * mix(vec3<f32>(0.93, 1.0, 1.07), vec3<f32>(1.03), frost);
            height = frost * 0.006;
        }
        case M_GLACIER {
            // Long drifts, blue in their hollows.
            let across = vec2<f32>(at.x * 0.45 + at.y * 0.8, at.y * 0.5 - at.x * 0.6);
            let drift = cloud(across * vec2<f32>(0.8, 2.4), salt);
            height = drift * 0.22 + cloud(at * 6.0, salt + 1) * 0.01;
            tint = mix(vec3<f32>(0.6, 0.8, 1.0), vec3<f32>(1.2), smoothstep(0.2, 0.75, drift));
        }
        case M_CARDBOARD {
            let flute = sin(at.y * 56.0);
            tint = vec3<f32>(0.97 + 0.012 * flute + 0.06 * (cloud(at * 1.2, salt) - 0.5));
            height = flute * 0.0012;
        }
        case M_CARPET {
            let loop_ = smooth2(at * 19.0, salt);
            let fine = smooth2(at * 37.0, salt + 1);
            tint = vec3<f32>(0.82 + 0.24 * loop_ + 0.12 * fine);
            height = loop_ * 0.012 + fine * 0.008;
        }
        case M_CERAMICTILES {
            let tile = bricks(at, vec2<f32>(0.5, 0.5), 0.0, 0.0, salt);
            let grout = smoothstep(0.008, 0.03, tile.w);
            tint = vec3<f32>((0.96 + 0.08 * tile.z) * mix(0.88, 1.0, grout));
            height = grout * 0.012;
        }
        case M_CLAYROOFTILES {
            // Half pipes a stud wide, each row lying over the one below it, its lower
            // end an arch.
            let across = fract(at.x) - 0.5;
            let round = sqrt(max(1.0 - 4.0 * across * across, 0.0));
            let lifted = at.y - 0.12 * round;
            let down = fract(lifted);
            height = round * 0.25 + (1.0 - down) * 0.12;
            tint = mix(
                vec3<f32>(1.16, 0.9, 0.88),
                vec3<f32>(0.9, 1.0, 1.14),
                value2(vec2<i32>(i32(floor(at.x)), i32(floor(lifted))), salt),
            ) * (0.5 + 0.6 * round) * mix(1.0, 0.45, smoothstep(0.88, 0.98, down))
                * (0.9 + 0.2 * cloud(at * 3.0, salt + 1));
        }
        case M_ROOFSHINGLES {
            let shingle = bricks(at, vec2<f32>(1.0, 0.5), 0.5, 1.0, salt);
            let under = smoothstep(0.9, 0.99, shingle.y);
            let joint = smoothstep(0.0, 0.025, min(shingle.x, 1.0 - shingle.x));
            let grit = cloud(at * 12.0, salt + 1);
            tint = vec3<f32>((0.84 + 0.32 * shingle.z) * mix(1.0, 0.8, under)
                * mix(0.75, 1.0, joint) * (0.93 + 0.14 * grit));
            height = (1.0 - shingle.y) * 0.025 + grit * 0.005;
        }
        case M_LEATHER {
            // Soft creases.
            let bend = cloud(at * 1.5, salt + 1) * 1.2;
            let crease = pow(ridge(cloud(at * 2.2 + bend, salt)), 5.0)
                + 0.6 * pow(ridge(cloud(at * 4.1 - bend, salt + 2)), 5.0);
            height = -crease * 0.007;
            tint = vec3<f32>(1.0 - 0.03 * crease);
        }
        case M_PLASTER {
            let trowel = cloud(at * 3.5, salt);
            height = trowel * 0.012 + smooth2(at * 11.0, salt + 1) * 0.004;
            tint = vec3<f32>(0.985 + 0.03 * trowel);
        }
        case M_RUBBER {
            tint = vec3<f32>(0.97 + 0.06 * cloud(at * 0.7, salt));
            height = smooth2(at * 24.0, salt + 1) * 0.001;
        }
        default {}
    }
    return Pattern(tint, height, glow);
}

struct Shine {
    // How rough a face is, which spreads the light's glint. Negative for plastic's.
    rough: f32,
    // How much of plastic's share of the sky a face mirrors.
    mirror: f32,
    // How far the face is metal: lit by what it mirrors, in its own colour.
    metal: f32,
    // How many of the pattern's finest marks there are to a stud: where a pixel
    // covers more than a few of them the pattern fades out. 0 if there is no pattern.
    fine: f32,
    // What the block's colour is multiplied by, whatever the pattern: how the
    // material's own colour differs from plastic's.
    tint: vec3<f32>,
}

fn shine(kind: u32) -> Shine {
    var rough = -1.0;
    var mirror = 1.0;
    var metal = 0.0;
    var fine = 0.0;
    switch kind {
        case M_WOOD { rough = 0.6; mirror = 0.5; fine = 12.0; }
        case M_WOODPLANKS { rough = 0.6; mirror = 0.5; fine = 8.0; }
        case M_MARBLE { rough = 0.18; mirror = 1.6; fine = 4.0; }
        case M_BASALT { rough = 0.7; mirror = 0.4; fine = 6.0; }
        case M_SLATE { rough = 0.6; mirror = 0.5; fine = 5.0; }
        case M_CRACKEDLAVA { rough = 0.7; mirror = 0.4; fine = 5.0; }
        case M_CONCRETE { rough = 0.8; mirror = 0.3; fine = 10.0; }
        case M_LIMESTONE { rough = 0.8; mirror = 0.3; fine = 6.0; }
        case M_GRANITE { rough = 0.3; mirror = 1.2; fine = 16.0; }
        case M_PAVEMENT { rough = 0.7; mirror = 0.4; fine = 8.0; }
        case M_BRICK { rough = 0.8; mirror = 0.3; fine = 8.0; }
        case M_PEBBLE { rough = 0.6; mirror = 0.5; fine = 6.0; }
        case M_COBBLESTONE { rough = 0.7; mirror = 0.4; fine = 5.0; }
        case M_ROCK { rough = 0.7; mirror = 0.4; fine = 4.0; }
        case M_SANDSTONE { rough = 0.8; mirror = 0.3; fine = 6.0; }
        case M_CORRODEDMETAL { rough = 0.7; mirror = 0.6; metal = 0.15; fine = 5.0; }
        case M_DIAMONDPLATE { rough = 0.3; metal = 1.0; fine = 6.0; }
        case M_FOIL { rough = 0.2; metal = 1.0; fine = 4.0; }
        case M_METAL { rough = 0.3; metal = 1.0; fine = 20.0; }
        case M_GRASS { rough = 0.9; mirror = 0.2; fine = 16.0; }
        case M_LEAFYGRASS { rough = 0.9; mirror = 0.2; fine = 12.0; }
        case M_SAND { rough = 0.9; mirror = 0.2; fine = 4.0; }
        case M_FABRIC { rough = 0.9; mirror = 0.2; fine = 40.0; }
        case M_SNOW { rough = 0.7; mirror = 0.5; fine = 6.0; }
        case M_MUD { rough = 0.35; mirror = 1.0; fine = 4.0; }
        case M_GROUND { rough = 0.9; mirror = 0.2; fine = 12.0; }
        case M_ASPHALT { rough = 0.8; mirror = 0.3; fine = 20.0; }
        case M_SALT { rough = 0.7; mirror = 0.4; fine = 10.0; }
        case M_ICE { rough = 0.15; mirror = 1.8; fine = 3.0; }
        case M_GLACIER { rough = 0.3; mirror = 1.2; fine = 2.0; }
        case M_GLASS { rough = 0.08; mirror = 2.5; }
        case M_CARDBOARD { rough = 0.9; mirror = 0.2; fine = 18.0; }
        case M_CARPET { rough = 1.0; mirror = 0.1; fine = 24.0; }
        case M_CERAMICTILES { rough = 0.15; mirror = 1.6; fine = 10.0; }
        case M_CLAYROOFTILES { rough = 0.6; mirror = 0.5; fine = 3.0; }
        case M_ROOFSHINGLES { rough = 0.8; mirror = 0.3; fine = 6.0; }
        case M_LEATHER { rough = 0.45; mirror = 0.8; fine = 6.0; }
        case M_PLASTER { rough = 0.9; mirror = 0.2; fine = 8.0; }
        case M_RUBBER { rough = 0.8; mirror = 0.3; fine = 10.0; }
        default {}
    }
    return Shine(rough, mirror, metal, fine, MATERIAL_TINT[kind]);
}

// How far a point is outside a square with rounded corners, in the units of `at`;
// negative inside.
fn rounded_square(at: vec2<f32>, half_side: f32, corner: f32) -> f32 {
    let out = abs(at) - (half_side - corner);
    return length(max(out, vec2<f32>(0.0))) + min(max(out.x, out.y), 0.0) - corner;
}

// A boss half a stud across in the middle of a stud: 1 on it, 0 off it.
fn boss(from_middle: vec2<f32>) -> f32 {
    return 1.0 - smoothstep(-0.045, 0.045, rounded_square(from_middle, 0.25, 0.07));
}

// What a finish moulds into a face, at a point in studs from the corner the studs
// are counted from. x: how high the face stands, in studs. y: what its colour is
// multiplied by.
fn moulded(finish: u32, at: vec2<f32>) -> vec2<f32> {
    let stud = floor(at);
    let from_middle = fract(at) - 0.5;
    var kind = finish;
    if kind == F_UNIVERSAL {
        // Bosses and hollows in turn.
        kind = F_INLETS - (u32(i32(stud.x) + i32(stud.y)) & 1u);
    }
    switch kind {
        case F_STUDS {
            return vec2<f32>(boss(from_middle) * 0.07, 1.0);
        }
        case F_INLETS {
            // A hollow with a darker floor and a low lip round it.
            let edge = rounded_square(from_middle, 0.25, 0.07);
            let lip = 1.0 - smoothstep(0.0, 0.05, abs(edge - 0.05));
            let hollow = boss(from_middle);
            return vec2<f32>(lip * 0.006 - hollow * 0.07, mix(1.0, 0.5, hollow));
        }
        case F_GROOVES {
            // Lines along both diagonals, two studs apart, broken where they cross.
            let rising = abs(fract((at.x + at.y) * 0.5 + 0.5) - 0.5) * 1.4142;
            let falling = abs(fract((at.x - at.y) * 0.5 + 0.5) - 0.5) * 1.4142;
            let groove = max(
                (1.0 - smoothstep(0.03, 0.06, rising)) * smoothstep(0.15, 0.25, falling),
                (1.0 - smoothstep(0.03, 0.06, falling)) * smoothstep(0.15, 0.25, rising),
            );
            return vec2<f32>(-groove * 0.04, mix(1.0, 0.6, groove));
        }
        default {
            return vec2<f32>(0.0, 1.0);
        }
    }
}

// The directions across and up a face, along the block's own axes, as the face is
// seen from outside. Faces are numbered +X, +Y, +Z, -X, -Y, -Z.
fn face_across(face: u32) -> vec3<f32> {
    switch face {
        case 0u { return vec3<f32>(0.0, 0.0, -1.0); }
        case 3u { return vec3<f32>(0.0, 0.0, 1.0); }
        case 5u { return vec3<f32>(-1.0, 0.0, 0.0); }
        default { return vec3<f32>(1.0, 0.0, 0.0); }
    }
}

fn face_up(face: u32) -> vec3<f32> {
    switch face {
        case 1u { return vec3<f32>(0.0, 0.0, -1.0); }
        case 4u { return vec3<f32>(0.0, 0.0, 1.0); }
        default { return vec3<f32>(0.0, 1.0, 0.0); }
    }
}
