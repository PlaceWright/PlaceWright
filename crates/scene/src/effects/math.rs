//! Small sums on directions and points, and the numbers drawn at random.

pub type Vector = [f32; 3];

pub fn add(a: Vector, b: Vector) -> Vector {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: Vector, by: f32) -> Vector {
    [a[0] * by, a[1] * by, a[2] * by]
}

/// `a` and `by` times `b`.
pub fn along(a: Vector, b: Vector, by: f32) -> Vector {
    [a[0] + b[0] * by, a[1] + b[1] * by, a[2] + b[2] * by]
}

pub fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: Vector) -> f32 {
    dot(a, a).sqrt()
}

pub fn mix(a: f32, b: f32, share: f32) -> f32 {
    a + (b - a) * share
}

pub fn between(a: Vector, b: Vector, share: f32) -> Vector {
    [0, 1, 2].map(|i| mix(a[i], b[i], share))
}

/// `a` one stud long, or `otherwise` if it is nothing.
pub fn unit(a: Vector, otherwise: Vector) -> Vector {
    let long = length(a);
    if long > 1e-6 {
        scale(a, 1.0 / long)
    } else {
        otherwise
    }
}

/// `a` turned about the unit axis `about` by `angle` radians.
pub fn turned(a: Vector, about: Vector, angle: f32) -> Vector {
    let (sin, cos) = angle.sin_cos();
    let across = cross(about, a);
    let kept = dot(about, a) * (1.0 - cos);
    [0, 1, 2].map(|i| a[i] * cos + across[i] * sin + about[i] * kept)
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
