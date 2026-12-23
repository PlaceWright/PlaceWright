//! Sums on directions and points held as plain arrays.

/// A direction or a point: X, Y and Z.
pub type Vector = [f32; 3];

/// `a + b`.
pub fn add(a: Vector, b: Vector) -> Vector {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `a - b`.
pub fn sub<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| a[i] - b[i])
}

/// `a` times a number.
pub fn scale(a: Vector, by: f32) -> Vector {
    a.map(|n| n * by)
}

/// `a` and `by` times `b`.
pub fn along(a: Vector, b: Vector, by: f32) -> Vector {
    [a[0] + b[0] * by, a[1] + b[1] * by, a[2] + b[2] * by]
}

/// The dot product.
pub fn dot<const N: usize>(a: [f32; N], b: [f32; N]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The cross product.
pub fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// How long it is.
pub fn length<const N: usize>(v: [f32; N]) -> f32 {
    dot(v, v).sqrt()
}

/// The direction of a vector, at a length of one, or `None` for one too short to have
/// any.
pub fn direction(v: Vector) -> Option<Vector> {
    let length = length(v);
    (length > 1e-6 && length.is_finite()).then(|| v.map(|n| n / length))
}

/// The number `share` of the way from `a` to `b`. Past either end it carries on.
pub fn mix(a: f32, b: f32, share: f32) -> f32 {
    a + (b - a) * share
}

/// The point `share` of the way from `a` to `b`. Past either end it carries on.
pub fn between<const N: usize>(a: [f32; N], b: [f32; N], share: f32) -> [f32; N] {
    std::array::from_fn(|i| mix(a[i], b[i], share))
}

/// The angle from `a` to `b` about `axis`, in radians, from -π to π. Only what each has
/// across the axis counts.
pub fn angle_about(axis: Vector, a: Vector, b: Vector) -> f32 {
    let flat = |v: Vector| along(v, axis, -dot(v, axis));
    let (a, b) = (flat(a), flat(b));
    dot(axis, cross(a, b)).atan2(dot(a, b))
}

/// The angle between two directions, in radians, from 0 to π.
pub fn angle_between(a: Vector, b: Vector) -> f32 {
    length(cross(a, b)).atan2(dot(a, b))
}
