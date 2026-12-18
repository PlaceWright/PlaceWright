//! The camera's matrices.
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

/// The narrowest and widest field of view, in degrees, as `Camera.FieldOfView` allows.
pub const FIELD_OF_VIEW_RANGE: (f32, f32) = (1.0, 120.0);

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

/// The camera's space to clip space, for a vertical field of view in degrees and a
/// picture `aspect` times as wide as it is tall.
pub fn projection(field_of_view: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / half_height(field_of_view);
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, near / (far - near), -1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

/// World space to clip space for a camera and a picture shape.
pub fn view_projection(camera: &Camera, aspect: f32) -> Mat4 {
    multiply(
        &projection(camera.field_of_view, aspect, NEAR, FAR),
        &view(&camera.transform),
    )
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
        assert_eq!(
            projection(500.0, 1.0, NEAR, FAR),
            projection(120.0, 1.0, NEAR, FAR)
        );
        assert_eq!(
            projection(f32::NAN, 1.0, NEAR, FAR),
            projection(70.0, 1.0, NEAR, FAR)
        );
    }
}
