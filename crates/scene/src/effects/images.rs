//! Images of our own for the effects that show one no one chose: a particle, a flame,
//! a puff of smoke, a sparkle and a burst, drawn in code. Each is white with its shape
//! in its alpha, so an effect's own colour tints it.

use placewright_render::Image;

/// The particle a `ParticleEmitter` shows unless told otherwise, as a place names it.
pub const DEFAULT_PARTICLE: &str = "rbxasset://textures/particles/sparkles_main.dds";
/// The flame and the puff of smoke that come with it, which places name too.
pub const DEFAULT_FIRE: &str = "rbxasset://textures/particles/fire_main.dds";
pub const DEFAULT_SMOKE: &str = "rbxasset://textures/particles/smoke_main.dds";

pub const PARTICLE: &str = "placewright://effects/particle";
pub const FIRE: &str = "placewright://effects/fire";
pub const SMOKE: &str = "placewright://effects/smoke";
pub const SPARKLE: &str = "placewright://effects/sparkle";
pub const BLAST: &str = "placewright://effects/blast";
pub const GLOW: &str = "placewright://effects/glow";

/// Every one, with the content id it goes by.
pub fn all() -> Vec<(&'static str, Image)> {
    vec![
        (PARTICLE, particle()),
        (FIRE, flame()),
        (SMOKE, puff(3, 0.75)),
        (SPARKLE, sparkle()),
        (BLAST, puff(8, 1.0)),
        (GLOW, glow()),
    ]
}

const SIDE: u32 = 128;

fn paint(shown: impl Fn(f32, f32) -> f32) -> Image {
    Image::from_fn(SIDE, SIDE, |x, y| {
        let at = |n: u32| (n as f32 + 0.5) / SIDE as f32 * 2.0 - 1.0;
        let (x, y) = (at(x), at(y));
        // Nothing reaches the edge, where a particle would show its square.
        let edge = 1.0 - smooth(0.86, 0.99, x.abs().max(y.abs()));
        let alpha = (shown(x, y) * edge).clamp(0.0, 1.0);
        [255, 255, 255, (alpha * 255.0 + 0.5) as u8]
    })
}

fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let share = ((at - from) / (to - from)).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

fn lattice(x: i32, y: i32, salt: u32) -> f32 {
    let seed = (x as u32)
        .wrapping_mul(0x8da6_b343)
        .wrapping_add((y as u32).wrapping_mul(0xd816_3841));
    super::math::hashed(seed, salt)
}

/// Smooth noise from 0 to 1, one bump to a unit.
fn noise(x: f32, y: f32, salt: u32) -> f32 {
    let (left, top) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(x - left), ease(y - top));
    let (left, top) = (left as i32, top as i32);
    let row = |y: i32| {
        let (a, b) = (lattice(left, y, salt), lattice(left + 1, y, salt));
        a + (b - a) * u
    };
    let (a, b) = (row(top), row(top + 1));
    a + (b - a) * v
}

/// Noise with finer noise on it.
fn cloud(x: f32, y: f32, salt: u32) -> f32 {
    noise(x, y, salt) * 0.55
        + noise(x * 2.1, y * 2.1, salt + 1) * 0.3
        + noise(x * 4.3, y * 4.3, salt + 2) * 0.15
}

/// A soft dot with four faint rays.
fn particle() -> Image {
    paint(|x, y| {
        let far = (x * x + y * y).sqrt();
        let core = (-far * far * 14.0).exp();
        let ray = |along: f32, across: f32| {
            (1.0 - along.abs()).max(0.0).powi(2) * (-across.abs() * 26.0).exp()
        };
        core + 0.75 * (ray(x, y) + ray(y, x))
    })
}

/// A tongue of flame, its tip up.
fn flame() -> Image {
    paint(|x, y| {
        // From 0 at the foot to 1 at the tip.
        let up = (0.9 - y) / 1.8;
        if !(0.0..=1.0).contains(&up) {
            return 0.0;
        }
        let sway = (cloud(x * 1.2 + 3.0, y * 1.6, 41) - 0.5) * 0.7 * up;
        let wide = 0.62 * (up * 3.2).min(1.0).sqrt() * (1.0 - up).powf(0.75);
        let off = ((x + sway) / wide.max(0.01)).abs();
        let body = 1.0 - smooth(0.25, 1.0, off);
        let licks = 0.55 + 0.75 * cloud(x * 3.0, y * 2.0 + 7.0, 53);
        body * licks * smooth(0.0, 0.16, up) * (1.0 - 0.5 * up)
    })
}

/// A round puff, billowed by noise.
fn puff(salt: u32, strength: f32) -> Image {
    paint(move |x, y| {
        let far = (x * x + y * y).sqrt();
        let billow = cloud(x * 2.4 + 9.0, y * 2.4 + 4.0, salt * 17);
        let edge = 0.62 + 0.38 * billow;
        let body = 1.0 - smooth(0.15, 1.0, far / edge.max(0.01));
        strength * body * (0.45 + 0.9 * cloud(x * 3.1, y * 3.1, salt * 29))
    })
}

/// A star of four thin points.
fn sparkle() -> Image {
    paint(|x, y| {
        let far = (x * x + y * y).sqrt();
        let point = |along: f32, across: f32| {
            let left = (1.0 - along.abs() * 1.08).max(0.0);
            left * (-(across / (0.012 + 0.06 * left * left)).powi(2)).exp()
        };
        (-far * far * 60.0).exp() + point(x, y) + point(y, x) + 0.25 * (-far * far * 9.0).exp()
    })
}

/// A plain soft light.
fn glow() -> Image {
    paint(|x, y| {
        let far = (x * x + y * y).sqrt();
        (1.0 - smooth(0.0, 0.95, far)).powf(1.5)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_image_shows_something_and_nothing_at_its_edge() {
        for (name, image) in all() {
            let alpha = |x: u32, y: u32| image.pixel(x, y)[3];
            assert!(alpha(SIDE / 2, SIDE / 2) > 60, "{name}");
            for at in 0..SIDE {
                for (x, y) in [(at, 0), (at, SIDE - 1), (0, at), (SIDE - 1, at)] {
                    assert!(alpha(x, y) < 4, "{name} at {x}, {y}");
                }
            }
        }
    }
}
