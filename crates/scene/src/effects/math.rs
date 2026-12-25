//! Small sums on directions and points, and the numbers drawn at random.

pub use placewright_core::value::vector::direction;
pub use placewright_core::value::vector::{
    add, along, between, cross, dot, length, mix, scale, sub, Vector,
};

/// `a` one stud long, or `otherwise` if it is nothing.
pub fn unit(a: Vector, otherwise: Vector) -> Vector {
    direction(a).unwrap_or(otherwise)
}

/// `a` turned about the unit axis `about` by `angle` radians.
pub fn turned(a: Vector, about: Vector, angle: f32) -> Vector {
    let (sin, cos) = angle.sin_cos();
    let across = cross(about, a);
    let kept = dot(about, a) * (1.0 - cos);
    [0, 1, 2].map(|i| a[i] * cos + across[i] * sin + about[i] * kept)
}

/// 0 below `from`, 1 above `to`, and a smooth rise between.
pub fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Numbers in no order anyone sees, the same ones each time from the same start.
#[derive(Clone, Debug)]
pub struct Random(u32);

impl Random {
    pub fn new(seed: u32) -> Random {
        Random(seed | 1)
    }

    pub fn whole(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// From 0 up to 1.
    pub fn share(&mut self) -> f32 {
        (self.whole() >> 8) as f32 / 16_777_216.0
    }

    pub fn range(&mut self, [low, high]: [f32; 2]) -> f32 {
        mix(low, high, self.share())
    }

    /// From -1 up to 1.
    pub fn side(&mut self) -> f32 {
        self.share() * 2.0 - 1.0
    }
}

/// A number from 0 up to 1 that belongs to `seed` and `salt`.
pub fn hashed(seed: u32, salt: u32) -> f32 {
    let mut n = seed ^ salt.wrapping_mul(0x9e37_79b9);
    n = (n ^ (n >> 16)).wrapping_mul(0x85eb_ca6b);
    n = (n ^ (n >> 13)).wrapping_mul(0xc2b2_ae35);
    ((n ^ (n >> 16)) >> 8) as f32 / 16_777_216.0
}
