//! Stand-in images, made in code.
//!
//! A place names its images by content reference. The images the Baseplate names are
//! not ours to use, and the original ones that replace them are not made yet. Until
//! they are, each reference below gets a plain image drawn here. To put a real image in
//! a stand-in's place, give the renderer that image under the same reference.

use placewright_render::sky::SkyFace;
use placewright_render::Image;

/// The grid on the Baseplate's ground.
pub const GRID: &str = "rbxassetid://6372755229";
/// The mark on the spawn location.
pub const SPAWN: &str = "rbxasset://textures/SpawnLocation.png";
/// The sky seen level: one image for all four sides.
pub const SKY_SIDE: &str = "rbxassetid://6444884337";
/// The sky overhead.
pub const SKY_UP: &str = "rbxassetid://6412503613";
/// The sky underfoot.
pub const SKY_DOWN: &str = "rbxassetid://6444884785";
/// The sun.
pub const SUN: &str = "rbxassetid://6196665106";
/// The moon.
pub const MOON: &str = "rbxassetid://6444320592";

/// Every stand-in: the content reference a place names, and the image to draw for it.
pub fn all() -> Vec<(&'static str, Image)> {
    vec![
        (GRID, grid()),
        (SPAWN, spawn_mark()),
        (SKY_SIDE, sky(SkyFace::Front)),
        (SKY_UP, sky(SkyFace::Up)),
        (SKY_DOWN, sky(SkyFace::Down)),
        (SUN, sun()),
        (MOON, moon()),
    ]
}

const GRID_SIZE: u32 = 512;
/// How strongly the grid's marks show: the line every 4 studs, the line every stud,
/// and a shaded square.
const GRID_HEAVY: u8 = 190;
const GRID_FINE: u8 = 180;
const GRID_SHADE: u8 = 94;
/// Half the width of each line in pixels of the image, 64 to a stud: as Studio shows
/// them, the heavy line is about 0.18 studs wide and the fine one about 0.065.
const GRID_HEAVY_HALF_WIDTH: f32 = 5.75;
const GRID_FINE_HALF_WIDTH: f32 = 2.0;

/// A stud grid as a mask: white throughout, with the marks in the alpha channel, so a
/// tint gives them their colour. One tile covers 8 studs each way, the tiling the
/// Baseplate asks for, so every line lies on a whole stud: a fine line each stud, a
/// heavy line every 4, and every other 4-stud square shaded like a chequerboard,
/// starting with the square in the tile's top left corner.
///
/// How dark each mark is, is set so that the ground comes out as it does in Studio.
pub fn grid() -> Image {
    const STUD: u32 = GRID_SIZE / 8;
    const SQUARE: u32 = STUD * 4;
    // How far a pixel's centre is from the nearest line at every `spacing` pixels.
    let from_line = |at: u32, spacing: u32| {
        let within = (at % spacing) as f32 + 0.5;
        within.min(spacing as f32 - within)
    };
    Image::from_fn(GRID_SIZE, GRID_SIZE, |x, y| {
        let heavy = from_line(x, SQUARE).min(from_line(y, SQUARE));
        let fine = from_line(x, STUD).min(from_line(y, STUD));
        let shaded = (x / SQUARE + y / SQUARE).is_multiple_of(2);
        // How much of the pixel a line of this half width covers, its edge a pixel soft.
        let cover = |from: f32, half_width: f32| (half_width - from + 0.5).clamp(0.0, 1.0);
        let mix = |from: f32, to: f32, share: f32| from + (to - from) * share;
        let ground = if shaded { f32::from(GRID_SHADE) } else { 0.0 };
        let lined = mix(
            ground,
            f32::from(GRID_FINE),
            cover(fine, GRID_FINE_HALF_WIDTH),
        );
        let alpha = mix(
            lined,
            f32::from(GRID_HEAVY),
            cover(heavy, GRID_HEAVY_HALF_WIDTH),
        );
        [255, 255, 255, alpha.round() as u8]
    })
}

const SPAWN_SIZE: u32 = 256;

/// A near-black sunburst on a clear background, with a margin all round: an open
/// ring with eight pointed rays. The colour and the kind of symbol are those of the
/// pad's own mark as Studio shows it; the drawing is ours.
pub fn spawn_mark() -> Image {
    const INK: [u8; 3] = [20, 21, 24];
    let middle = SPAWN_SIZE as f32 / 2.0;
    // How much of a pixel `distance` from an edge is covered, the edge one pixel soft.
    let cover = |distance: f32| (distance + 0.5).clamp(0.0, 1.0);
    Image::from_fn(SPAWN_SIZE, SPAWN_SIZE, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - middle, y as f32 + 0.5 - middle);
        let radius = (dx * dx + dy * dy).sqrt() / middle;
        let pixels = |amount: f32| amount * middle;
        let ring = cover(pixels(0.50 - radius)).min(cover(pixels(radius - 0.36)));
        // The angle from the nearest of eight rays, and so the distance from its axis.
        let eighth = std::f32::consts::FRAC_PI_4;
        let angle = dy.atan2(dx).rem_euclid(eighth);
        let off_axis = radius * angle.min(eighth - angle).sin();
        // A ray narrows evenly from the ring to its tip.
        let half_width = 0.10 * (0.82 - radius) / 0.36;
        let ray = cover(pixels(half_width - off_axis))
            .min(cover(pixels(radius - 0.44)))
            .min(cover(pixels(0.82 - radius)));
        let alpha = (ring.max(ray) * 255.0).round() as u8;
        [INK[0], INK[1], INK[2], alpha]
    })
}

const SKY_SIZE: u32 = 512;

/// The sky's colour at heights above the horizon, in degrees: a clear day, deep blue
/// overhead and pale at the horizon, and under the horizon a pale band that darkens
/// to grey. The colours are those the Baseplate's sky shows in Studio at each height.
const SKY_COLORS: [(f32, [f32; 3]); 22] = [
    (-90.0, [72.0, 72.0, 72.0]),
    (-48.8, [78.0, 79.0, 79.0]),
    (-43.7, [82.0, 84.0, 83.0]),
    (-35.6, [95.0, 97.0, 96.0]),
    (-29.9, [114.0, 116.0, 115.0]),
    (-24.2, [149.0, 151.0, 150.0]),
    (-18.5, [183.0, 185.0, 184.0]),
    (-13.0, [205.0, 207.0, 206.0]),
    (-7.7, [216.0, 218.0, 217.0]),
    (-5.2, [211.0, 217.0, 220.0]),
    (-2.7, [200.0, 214.0, 219.0]),
    (0.0, [183.0, 209.0, 219.0]),
    (1.7, [172.0, 206.0, 219.0]),
    (5.8, [147.0, 198.0, 218.0]),
    (11.5, [118.0, 186.0, 218.0]),
    (17.0, [91.0, 170.0, 217.0]),
    (27.7, [46.0, 128.0, 214.0]),
    (38.0, [21.0, 100.0, 201.0]),
    (52.6, [12.0, 76.0, 182.0]),
    (62.4, [9.0, 62.0, 164.0]),
    (80.0, [7.0, 51.0, 146.0]),
    (90.0, [6.0, 47.0, 139.0]),
];

/// The sky's colour at a height above the horizon in degrees, each channel 0 to 255.
pub fn sky_color(height: f32) -> [f32; 3] {
    let height = height.clamp(-90.0, 90.0);
    let above = SKY_COLORS
        .iter()
        .position(|(at, _)| *at > height)
        .unwrap_or(SKY_COLORS.len() - 1)
        .max(1);
    let ((from, low), (to, high)) = (SKY_COLORS[above - 1], SKY_COLORS[above]);
    let share = (height - from) / (to - from);
    [0, 1, 2].map(|channel| low[channel] + (high[channel] - low[channel]) * share)
}

/// A number from 0 to 1 that differs from pixel to pixel, to break up the bands a
/// smooth blend would otherwise show in eight bits.
fn grain(x: u32, y: u32, salt: u32) -> f32 {
    let mut n = x
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(y.wrapping_mul(0x85EB_CA77))
        .wrapping_add(salt.wrapping_mul(0xC2B2_AE3D));
    n ^= n >> 15;
    n = n.wrapping_mul(0x2C1B_3C6D);
    n ^= n >> 12;
    (n & 0xFFFF) as f32 / 65_536.0
}

/// One of the sky's images: the colour of the sky at the height each pixel is seen at.
/// Every pixel is coloured by its true direction, so the six images meet without a
/// seam, and the four sides are the same image.
pub fn sky(face: SkyFace) -> Image {
    Image::from_fn(SKY_SIZE, SKY_SIZE, |x, y| {
        let at = |pixel: u32| (pixel as f32 + 0.5) / SKY_SIZE as f32;
        let [dx, dy, dz] = face.direction(at(x), at(y));
        let height = dy.atan2((dx * dx + dz * dz).sqrt()).to_degrees();
        let color = sky_color(height);
        let channel = |index: usize| {
            (color[index] + grain(x, y, index as u32) - 0.5)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        [channel(0), channel(1), channel(2), 255]
    })
}

const BODY_SIZE: u32 = 256;

/// The sun, to be added to the sky: a white disc with a soft edge on black. The disc
/// all but fills the image, as the sun fills its angular size in Studio.
pub fn sun() -> Image {
    let middle = BODY_SIZE as f32 / 2.0;
    Image::from_fn(BODY_SIZE, BODY_SIZE, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - middle, y as f32 + 0.5 - middle);
        let radius = (dx * dx + dy * dy).sqrt() / middle;
        let disc = 1.0 - smooth(0.83, 0.95, radius);
        let level = (disc * 255.0).round() as u8;
        [level, level, level, 255]
    })
}

/// The moon, to be added to the sky: a pale disc on black with a few darker seas.
pub fn moon() -> Image {
    // Each sea: where its middle is, as shares of the disc's radius, and how big it is.
    const SEAS: [([f32; 2], f32); 5] = [
        ([-0.30, -0.28], 0.30),
        ([0.22, -0.40], 0.20),
        ([0.38, 0.12], 0.26),
        ([-0.12, 0.42], 0.22),
        ([-0.52, 0.22], 0.14),
    ];
    let middle = BODY_SIZE as f32 / 2.0;
    Image::from_fn(BODY_SIZE, BODY_SIZE, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - middle, y as f32 + 0.5 - middle);
        let (px, py) = (dx / (middle * 0.985), dy / (middle * 0.985));
        let radius = (px * px + py * py).sqrt();
        let disc = 1.0 - smooth(0.97, 1.0, radius);
        let mut shade = 1.0 - 0.06 * radius * radius;
        for ([sx, sy], size) in SEAS {
            let away = ((px - sx).powi(2) + (py - sy).powi(2)).sqrt();
            shade -= 0.16 * (1.0 - smooth(size * 0.6, size, away));
        }
        let level = |full: f32| (full * shade * disc).round().clamp(0.0, 255.0) as u8;
        [level(165.0), level(174.0), level(185.0), 255]
    })
}

/// Our figure for the picture of any person, as a thumbnail of an avatar is: a head and
/// shoulders, light on a round of grey.
pub fn person() -> Image {
    const SIZE: u32 = 256;
    const GROUND: [f32; 3] = [98.0, 106.0, 120.0];
    const FIGURE: [f32; 3] = [216.0, 221.0, 229.0];
    let within = |x: f32, y: f32, middle: [f32; 2], radius: [f32; 2]| {
        let away = ((x - middle[0]) / radius[0]).hypot((y - middle[1]) / radius[1]);
        1.0 - smooth(0.98, 1.01, away)
    };
    Image::from_fn(SIZE, SIZE, |x, y| {
        let [x, y] = [x, y].map(|at| (at as f32 + 0.5) / SIZE as f32);
        let round = within(x, y, [0.5, 0.5], [0.5, 0.5]);
        let head = within(x, y, [0.5, 0.38], [0.17, 0.19]);
        let shoulders = within(x, y, [0.5, 0.96], [0.34, 0.33]);
        let figure = head.max(shoulders);
        let channel = |n: usize| (GROUND[n] + (FIGURE[n] - GROUND[n]) * figure).round() as u8;
        let alpha = (round * 255.0).round() as u8;
        [channel(0), channel(1), channel(2), alpha]
    })
}

/// 0 below `from`, 1 above `to`, and a smooth rise between.
fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sky_is_deep_blue_overhead_and_pale_at_the_horizon() {
        let (top, level) = (sky_color(90.0), sky_color(0.0));
        assert!(top[2] > 2.0 * top[1] && top[1] > 2.0 * top[0]);
        assert!(level.iter().all(|channel| *channel > 180.0));
        // It only ever pales on the way down to the horizon.
        for height in 1..=90 {
            let (above, below) = (sky_color(height as f32), sky_color(height as f32 - 1.0));
            assert!(below[0] >= above[0] && below[1] >= above[1]);
        }
        // Under the horizon it is grey, and darkest underfoot.
        let under = sky_color(-90.0);
        assert!(under[0] == under[2] && under[0] < 100.0);
    }

    /// Whether two pixels are the same but for the grain.
    fn alike(a: [u8; 4], b: [u8; 4]) -> bool {
        (0..3).all(|channel| a[channel].abs_diff(b[channel]) <= 2)
    }

    #[test]
    fn the_sky_images_meet_without_a_seam() {
        let (side, up, down) = (sky(SkyFace::Front), sky(SkyFace::Up), sky(SkyFace::Down));
        let last = SKY_SIZE - 1;
        for at in 0..SKY_SIZE {
            // A side meets the next side, which is the same image.
            assert!(alike(side.pixel(0, at), side.pixel(last, at)));
            // Every edge of the up image meets the top of a side.
            let top = side.pixel(at, 0);
            assert!(alike(up.pixel(at, last), top) && alike(up.pixel(at, 0), top));
            assert!(alike(up.pixel(0, at), top) && alike(up.pixel(last, at), top));
            // And every edge of the down image the bottom of one.
            let bottom = side.pixel(at, last);
            assert!(alike(down.pixel(at, 0), bottom) && alike(down.pixel(0, at), bottom));
        }
        // The horizon is the middle row of a side.
        assert!(alike(side.pixel(7, SKY_SIZE / 2), [183, 209, 219, 255]));
        assert!(alike(
            up.pixel(SKY_SIZE / 2, SKY_SIZE / 2),
            [6, 47, 139, 255]
        ));
    }

    #[test]
    fn the_sun_and_moon_are_black_at_every_edge() {
        for body in [sun(), moon()] {
            let last = BODY_SIZE - 1;
            for at in 0..BODY_SIZE {
                for (x, y) in [(at, 0), (at, last), (0, at), (last, at)] {
                    assert_eq!(body.pixel(x, y), [0, 0, 0, 255]);
                }
            }
            let middle = body.pixel(BODY_SIZE / 2, BODY_SIZE / 2);
            assert!(middle[0] > 120 && middle[2] > 120);
        }
        assert_eq!(sun().pixel(BODY_SIZE / 2, BODY_SIZE / 2), [255; 4]);
    }

    #[test]
    fn the_grid_tiles_on_every_edge() {
        let grid = grid();
        let last = GRID_SIZE - 1;
        for at in 0..GRID_SIZE {
            // A line on an edge is half on each side, so both sides are line.
            assert_eq!(grid.pixel(0, at)[3], GRID_HEAVY);
            assert_eq!(grid.pixel(last, at)[3], GRID_HEAVY);
            assert_eq!(grid.pixel(at, 0)[3], GRID_HEAVY);
            assert_eq!(grid.pixel(at, last)[3], GRID_HEAVY);
        }
    }

    #[test]
    fn the_grid_is_a_white_mask_with_a_line_on_every_stud() {
        let grid = grid();
        assert!(grid.rgba().chunks(4).all(|pixel| pixel[..3] == [255; 3]));
        let stud = GRID_SIZE / 8;
        // Inside a shaded square and inside a plain one.
        assert_eq!(grid.pixel(stud / 2, stud / 2)[3], GRID_SHADE);
        assert_eq!(grid.pixel(4 * stud + stud / 2, stud / 2)[3], 0);
        // A stud line, and the heavier line every four studs.
        assert_eq!(grid.pixel(stud, stud / 2)[3], GRID_FINE);
        assert_eq!(grid.pixel(4 * stud, stud / 2)[3], GRID_HEAVY);
        const { assert!(GRID_HEAVY > GRID_FINE && GRID_FINE > GRID_SHADE) };
    }

    #[test]
    fn the_grid_looks_the_same_flipped_corner_to_corner_or_turned_half_way() {
        let grid = grid();
        let last = GRID_SIZE - 1;
        for (x, y) in [(3, 77), (130, 254), (255, 256), (400, 2)] {
            let here = grid.pixel(x, y);
            assert_eq!(grid.pixel(y, x), here);
            assert_eq!(grid.pixel(last - x, last - y), here);
        }
    }

    #[test]
    fn the_spawn_mark_is_centred_with_a_clear_margin() {
        let mark = spawn_mark();
        let last = SPAWN_SIZE - 1;
        // Open in the middle.
        assert_eq!(mark.pixel(SPAWN_SIZE / 2, SPAWN_SIZE / 2)[3], 0);
        for at in 0..SPAWN_SIZE {
            for (x, y) in [(at, 0), (at, last), (0, at), (last, at), (at, 20), (20, at)] {
                assert_eq!(mark.pixel(x, y)[3], 0);
            }
        }
        // The ring, a ray along the axis, and the gap between two rays.
        assert_eq!(mark.pixel(SPAWN_SIZE / 2 + 55, SPAWN_SIZE / 2)[3], 255);
        assert_eq!(mark.pixel(SPAWN_SIZE / 2 + 80, SPAWN_SIZE / 2)[3], 255);
        assert_eq!(mark.pixel(SPAWN_SIZE / 2 + 83, SPAWN_SIZE / 2 + 34)[3], 0);
        assert!(mark
            .rgba()
            .chunks(4)
            .all(|pixel| pixel[..3] == [20, 21, 24]));
    }

    #[test]
    fn each_stand_in_has_its_own_reference() {
        let all = all();
        assert_eq!(all.len(), 7);
        assert_ne!(all[0].0, all[1].0);
    }
}
