//! The camera's matrices, what they can see, and sums on directions and places.
//!
//! A matrix is four columns and multiplies a column vector. Space is right-handed with
//! Y up; the camera looks along its own -Z. Depth runs from 1 at the near plane to 0
//! at the far plane, which keeps far-off surfaces apart better than the other way
//! round.

use crate::{Camera, Transform};

/// Four columns of four.
pub type Mat4 = [[f32; 4]; 4];

/// The nearest distance drawn, in studs.
pub const NEAR: f32 = 0.5;
/// The farthest distance drawn, in studs.
pub const FAR: f32 = 100_000.0;

/// The farthest a camera whose lines of sight run side by side draws, in studs. Its depth is
/// as fine far off as near, so the less there is of it the finer it is.
pub const PARALLEL_FAR: f32 = 10_000.0;

/// The narrowest and widest field of view, in degrees, as `Camera.FieldOfView` allows.
pub const FIELD_OF_VIEW_RANGE: (f32, f32) = (1.0, 120.0);

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The way square to both, by the right hand.
pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `a` less `b`: the way from `b` to `a`.
pub(crate) fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn length(v: [f32; 3]) -> f32 {
    dot(v, v).sqrt()
}

/// How far apart two places are.
pub(crate) fn away(a: [f32; 3], b: [f32; 3]) -> f32 {
    length(minus(a, b))
}

/// A direction at unit length. One with no length has no direction, and gives no
/// numbers.
pub(crate) fn unit(v: [f32; 3]) -> [f32; 3] {
    let length = length(v);
    v.map(|n| n / length)
}

/// A direction at unit length, or straight up if it has none.
pub(crate) fn unit_or_up(v: [f32; 3]) -> [f32; 3] {
    let length = length(v);
    if length.is_finite() && length > 0.0 {
        v.map(|n| n / length)
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// `a` after `b`: the matrix that applies `b`, then `a`.
pub fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (column, out_column) in out.iter_mut().enumerate() {
        for (row, cell) in out_column.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[k][row] * b[column][k]).sum();
        }
    }
    out
}

/// A point through a matrix, before the divide.
pub fn transform_point(matrix: &Mat4, point: [f32; 3]) -> [f32; 4] {
    let mut out = [0.0; 4];
    for (row, cell) in out.iter_mut().enumerate() {
        *cell = matrix[0][row] * point[0]
            + matrix[1][row] * point[1]
            + matrix[2][row] * point[2]
            + matrix[3][row];
    }
    out
}

/// World space to the camera's own space: the inverse of the camera's transform.
pub fn view(camera: &Transform) -> Mat4 {
    let r = camera.rotation;
    let p = camera.position;
    // The inverse of a rotation is its transpose, so row `i` of the view matrix is
    // column `i` of the rotation.
    let moved = |i: usize| -(r[0][i] * p[0] + r[1][i] * p[1] + r[2][i] * p[2]);
    [
        [r[0][0], r[0][1], r[0][2], 0.0],
        [r[1][0], r[1][1], r[1][2], 0.0],
        [r[2][0], r[2][1], r[2][2], 0.0],
        [moved(0), moved(1), moved(2), 1.0],
    ]
}

/// Half the picture's height one stud ahead of the eye, for a vertical field of view in
/// degrees. The field of view is held to its range.
pub fn half_height(field_of_view: f32) -> f32 {
    let degrees = if field_of_view.is_finite() {
        field_of_view.clamp(FIELD_OF_VIEW_RANGE.0, FIELD_OF_VIEW_RANGE.1)
    } else {
        Camera::default().field_of_view
    };
    (degrees.to_radians() / 2.0).tan()
}

/// How many times as wide as it is tall a picture is, or 1 for what no picture can be.
pub(crate) fn shape(aspect: f32) -> f32 {
    if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    }
}

/// The farthest a camera draws, in studs.
pub fn farthest(camera: &Camera) -> f32 {
    match camera.parallel {
        Some(_) => PARALLEL_FAR,
        None => FAR,
    }
}

/// The camera's space to clip space, for a picture `aspect` times as wide as it is tall.
pub fn projection(camera: &Camera, aspect: f32) -> Mat4 {
    let [wide, high] = camera.half_size(aspect);
    let (near, far) = (NEAR, farthest(camera));
    if camera.parallel.is_some() {
        return [
            [1.0 / wide, 0.0, 0.0, 0.0],
            [0.0, 1.0 / high, 0.0, 0.0],
            [0.0, 0.0, 1.0 / (far - near), 0.0],
            [0.0, 0.0, far / (far - near), 1.0],
        ];
    }
    [
        [1.0 / wide, 0.0, 0.0, 0.0],
        [0.0, 1.0 / high, 0.0, 0.0],
        [0.0, 0.0, near / (far - near), -1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

/// World space to clip space for a camera and a picture shape.
pub fn view_projection(camera: &Camera, aspect: f32) -> Mat4 {
    multiply(&projection(camera, aspect), &view(&camera.transform))
}

/// The six sides of what a matrix maps into its clip space, x and y from -w to w and
/// depth from 0 to w, each as a plane that is not below zero inside.
pub(crate) struct Sides([[f32; 4]; 6]);

impl Sides {
    pub fn new(matrix: &Mat4) -> Sides {
        let row = |r: usize| [matrix[0][r], matrix[1][r], matrix[2][r], matrix[3][r]];
        let (x, y, z, w) = (row(0), row(1), row(2), row(3));
        let less = |a: [f32; 4]| std::array::from_fn(|i| w[i] - a[i]);
        let more = |a: [f32; 4]| std::array::from_fn(|i| w[i] + a[i]);
        Sides([less(x), more(x), less(y), more(y), less(z), z])
    }

    /// Whether any of a box can be inside. A box wholly beyond one side is not.
    pub fn hold(&self, low: [f32; 3], high: [f32; 3]) -> bool {
        self.0.iter().all(|plane| {
            // The corner of the box farthest inside this side.
            let farthest = (0..3).fold(plane[3], |sum, a| {
                sum + plane[a] * if plane[a] > 0.0 { high[a] } else { low[a] }
            });
            farthest >= 0.0
        })
    }
}

/// Whether any of a box can be inside what `matrix` maps into its clip space.
#[cfg(test)]
pub(crate) fn seen(matrix: &Mat4, low: [f32; 3], high: [f32; 3]) -> bool {
    Sides::new(matrix).hold(low, high)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// Where a world point lands in the picture: x and y from -1 to 1, and depth.
    fn project(camera: &Camera, aspect: f32, point: [f32; 3]) -> [f32; 3] {
        let clip = transform_point(&view_projection(camera, aspect), point);
        [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]]
    }

    #[test]
    fn a_point_straight_ahead_is_in_the_middle() {
        let camera = Camera {
            transform: Transform::at([3.0, 4.0, 5.0]),
            field_of_view: 70.0,
            ..Camera::default()
        };
        let seen = project(&camera, 16.0 / 9.0, [3.0, 4.0, -5.0]);
        assert!(close(seen[0], 0.0) && close(seen[1], 0.0));
        assert!(seen[2] > 0.0 && seen[2] < 1.0);
    }

    #[test]
    fn right_is_right_and_up_is_up() {
        let camera = Camera::default();
        let seen = project(&camera, 1.0, [1.0, 2.0, -10.0]);
        assert!(seen[0] > 0.0 && seen[1] > seen[0]);
    }

    #[test]
    fn the_field_of_view_is_vertical() {
        // At 90 degrees the top edge is as far up as the point is ahead, whatever the
        // shape of the picture.
        let camera = Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
            ..Camera::default()
        };
        for aspect in [1.0, 2.0] {
            let seen = project(&camera, aspect, [10.0, 10.0, -10.0]);
            assert!(close(seen[1], 1.0));
            assert!(close(seen[0], 1.0 / aspect));
        }
    }

    #[test]
    fn depth_is_one_at_the_near_plane_and_zero_at_the_far() {
        let camera = Camera::default();
        assert!(close(project(&camera, 1.0, [0.0, 0.0, -NEAR])[2], 1.0));
        assert!(close(project(&camera, 1.0, [0.0, 0.0, -FAR])[2], 0.0));
        let near = project(&camera, 1.0, [0.0, 0.0, -10.0])[2];
        let far = project(&camera, 1.0, [0.0, 0.0, -20.0])[2];
        assert!(near > far);
    }

    #[test]
    fn a_turned_camera_sees_along_its_own_minus_z() {
        // Turned a quarter about Y: it looks along -X.
        let camera = Camera {
            transform: Transform {
                position: [0.0, 0.0, 0.0],
                rotation: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            },
            field_of_view: 70.0,
            ..Camera::default()
        };
        let seen = project(&camera, 1.0, [-10.0, 0.0, 0.0]);
        assert!(close(seen[0], 0.0) && close(seen[1], 0.0));
        // World -Z is to its right.
        assert!(project(&camera, 1.0, [-10.0, 0.0, -1.0])[0] > 0.0);
    }

    #[test]
    fn the_view_undoes_the_camera_transform() {
        let transform = Transform {
            position: [1.0, 2.0, 3.0],
            rotation: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
        };
        let world = transform.point_to_world([4.0, 5.0, 6.0]);
        let back = transform_point(&view(&transform), world);
        assert!(close(back[0], 4.0) && close(back[1], 5.0) && close(back[2], 6.0));
    }

    #[test]
    fn a_field_of_view_out_of_range_is_held_to_the_range() {
        let of = |field_of_view| {
            let camera = Camera {
                field_of_view,
                ..Camera::default()
            };
            projection(&camera, 1.0)
        };
        assert_eq!(of(500.0), of(120.0));
        assert_eq!(of(f32::NAN), of(70.0));
    }

    #[test]
    fn a_parallel_camera_sees_what_is_far_as_large_as_what_is_near() {
        let camera = Camera {
            parallel: Some(20.0),
            ..Camera::default()
        };
        for ahead in [NEAR, 50.0, 5000.0] {
            let seen = project(&camera, 2.0, [10.0, 10.0, -ahead]);
            assert!(close(seen[0], 0.25) && close(seen[1], 0.5));
            let depth = (PARALLEL_FAR - ahead) / (PARALLEL_FAR - NEAR);
            assert!(close(seen[2], depth), "{}", seen[2]);
        }
        let matrix = view_projection(&camera, 1.0);
        assert!(seen(&matrix, [15.0, -1.0, -11.0], [17.0, 1.0, -9.0]));
        assert!(!seen(&matrix, [21.0, -1.0, -999.0], [23.0, 1.0, -900.0]));
        assert!(!seen(&matrix, [-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]));
    }

    #[test]
    fn a_stretched_picture_takes_in_less_that_way() {
        let camera = Camera {
            takes_in: [0.5, 1.0],
            ..Camera::default()
        };
        let plain = project(&Camera::default(), 1.5, [1.0, 1.0, -10.0]);
        let seen = project(&camera, 1.5, [1.0, 1.0, -10.0]);
        assert!(close(seen[0], 2.0 * plain[0]) && close(seen[1], plain[1]));
    }

    #[test]
    fn only_boxes_in_view_are_seen() {
        // At the origin looking along -Z.
        let camera = Camera {
            transform: Transform::IDENTITY,
            field_of_view: 70.0,
            ..Camera::default()
        };
        let matrix = view_projection(&camera, 1.0);
        assert!(seen(&matrix, [-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]));
        // Behind the eye.
        assert!(!seen(&matrix, [-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]));
        // Far off to the side.
        assert!(!seen(&matrix, [100.0, -1.0, -11.0], [102.0, 1.0, -9.0]));
        // Round the eye.
        assert!(seen(&matrix, [-5.0, -5.0, -5.0], [5.0, 5.0, 5.0]));
    }
}
