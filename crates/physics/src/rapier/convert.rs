//! Between the engine's numbers and ours.

use super::*;

pub(crate) fn vector(v: [f32; 3]) -> Vector {
    Vector::new(v[0], v[1], v[2])
}

pub(crate) fn array(v: Vector) -> [f32; 3] {
    [v.x, v.y, v.z]
}

pub(super) fn finite(v: [f32; 3]) -> bool {
    v.iter().all(|n| n.is_finite())
}

pub(crate) fn pose(cframe: &CFrame) -> Pose {
    let r = &cframe.rotation;
    // Ours is row-major, the engine's is built from columns.
    let matrix = Matrix::from_cols(
        Vector::new(r[0][0], r[1][0], r[2][0]),
        Vector::new(r[0][1], r[1][1], r[2][1]),
        Vector::new(r[0][2], r[1][2], r[2][2]),
    );
    Pose::from_parts(
        vector(cframe.position),
        Rotation::from_mat3(&matrix).normalize(),
    )
}

pub(crate) fn cframe(pose: &Pose) -> CFrame {
    let m = Matrix::from_quat(pose.rotation);
    CFrame {
        position: array(pose.translation),
        rotation: [
            [m.x_axis.x, m.y_axis.x, m.z_axis.x],
            [m.x_axis.y, m.y_axis.y, m.z_axis.y],
            [m.x_axis.z, m.y_axis.z, m.z_axis.z],
        ],
    }
}

pub(super) fn valid(cframe: &CFrame) -> bool {
    finite(cframe.position) && cframe.rotation.iter().all(|row| finite(*row))
}
