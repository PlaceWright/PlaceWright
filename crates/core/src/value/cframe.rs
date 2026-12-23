//! The arithmetic of [`CFrame`]: composing, inverting, looking at a point, angles in
//! radians, and interpolation. The type and its angles in degrees are in [`crate::value`].
//!
//! A frame takes a point in its own space to the world: the rotation is applied, then
//! the position is added. The columns of the rotation are the frame's right, up and
//! back directions; it looks along the opposite of the third.

use crate::value::CFrame;

type Vec3 = [f64; 3];
type Mat3 = [[f64; 3]; 3];

/// Below this squared length a direction counts as none at all.
const NO_DIRECTION: f64 = 1e-12;

/// Past this sine, an angle counts as a quarter turn and the other two share an axis.
const GIMBAL_LOCK: f64 = 0.999_999;

/// The order the three turns of a rotation are written in, by the number of
/// `Enum.RotationOrder`. `Xyz` is the turn about X times the one about Y times the one
/// about Z.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RotationOrder {
    /// X, Y, Z.
    #[default]
    Xyz,
    /// X, Z, Y.
    Xzy,
    /// Y, Z, X.
    Yzx,
    /// Y, X, Z.
    Yxz,
    /// Z, X, Y.
    Zxy,
    /// Z, Y, X.
    Zyx,
}

impl RotationOrder {
    /// The order with that number in `Enum.RotationOrder`.
    pub fn from_number(number: u32) -> Option<Self> {
        Some(match number {
            0 => Self::Xyz,
            1 => Self::Xzy,
            2 => Self::Yzx,
            3 => Self::Yxz,
            4 => Self::Zxy,
            5 => Self::Zyx,
            _ => return None,
        })
    }

    /// The axes in order, 0 for X, 1 for Y and 2 for Z.
    fn axes(self) -> [usize; 3] {
        match self {
            Self::Xyz => [0, 1, 2],
            Self::Xzy => [0, 2, 1],
            Self::Yzx => [1, 2, 0],
            Self::Yxz => [1, 0, 2],
            Self::Zxy => [2, 0, 1],
            Self::Zyx => [2, 1, 0],
        }
    }
}

fn wide(v: [f32; 3]) -> Vec3 {
    v.map(f64::from)
}

fn narrow(v: Vec3) -> [f32; 3] {
    v.map(|n| n as f32)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(v: Vec3) -> Vec3 {
    let length = dot(v, v).sqrt();
    v.map(|n| n / length)
}

fn matrix_times(a: Mat3, b: Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

fn rotate(m: Mat3, v: Vec3) -> Vec3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

fn transpose(m: Mat3) -> Mat3 {
    [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ]
}

/// The rotation about one axis (0 is X, 1 is Y, 2 is Z) by an angle in radians.
fn about(axis: usize, angle: f64) -> Mat3 {
    let (s, c) = angle.sin_cos();
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
        1 => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
        _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

fn frame(position: Vec3, rotation: Mat3) -> CFrame {
    CFrame {
        position: narrow(position),
        rotation: rotation.map(narrow),
    }
}

/// A unit quaternion `[x, y, z, w]` as a rotation matrix.
fn quaternion_matrix([x, y, z, w]: [f64; 4]) -> Mat3 {
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

/// A rotation matrix as a unit quaternion `[x, y, z, w]`.
fn matrix_quaternion(m: Mat3) -> [f64; 4] {
    let trace = m[0][0] + m[1][1] + m[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
            s / 4.0,
        ]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        [
            s / 4.0,
            (m[0][1] + m[1][0]) / s,
            (m[0][2] + m[2][0]) / s,
            (m[2][1] - m[1][2]) / s,
        ]
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        [
            (m[0][1] + m[1][0]) / s,
            s / 4.0,
            (m[1][2] + m[2][1]) / s,
            (m[0][2] - m[2][0]) / s,
        ]
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        [
            (m[0][2] + m[2][0]) / s,
            (m[1][2] + m[2][1]) / s,
            s / 4.0,
            (m[1][0] - m[0][1]) / s,
        ]
    };
    let length = q.iter().map(|n| n * n).sum::<f64>().sqrt();
    q.map(|n| n / length)
}

/// The rotation `alpha` of the way from one unit quaternion to another, at a steady rate
/// along the shortest turn. An `alpha` outside 0 to 1 carries on past either end. The
/// result may be a little off unit length.
pub fn slerp(from: [f64; 4], mut to: [f64; 4], alpha: f64) -> [f64; 4] {
    let mut cosine: f64 = from.iter().zip(to).map(|(x, y)| x * y).sum();
    if cosine < 0.0 {
        to = to.map(|n| -n);
        cosine = -cosine;
    }
    let angle = cosine.clamp(-1.0, 1.0).acos();
    let sine = angle.sin();
    let (keep, take) = if sine.abs() < 1e-9 {
        (1.0 - alpha, alpha)
    } else {
        (
            ((1.0 - alpha) * angle).sin() / sine,
            (alpha * angle).sin() / sine,
        )
    };
    std::array::from_fn(|i| from[i] * keep + to[i] * take)
}

impl CFrame {
    fn wide_rotation(&self) -> Mat3 {
        self.rotation.map(wide)
    }

    /// The frame that applies `other` first and then this one: `self * other`.
    pub fn times(&self, other: &CFrame) -> CFrame {
        let rotation = self.wide_rotation();
        let moved = rotate(rotation, wide(other.position));
        let position = wide(self.position);
        frame(
            [
                position[0] + moved[0],
                position[1] + moved[1],
                position[2] + moved[2],
            ],
            matrix_times(rotation, other.wide_rotation()),
        )
    }

    /// The frame that undoes this one.
    pub fn inverse(&self) -> CFrame {
        let rotation = transpose(self.wide_rotation());
        let position = rotate(rotation, wide(self.position)).map(|n| -n);
        frame(position, rotation)
    }

    /// A point of this frame's space, in the world.
    pub fn point_to_world(&self, point: [f32; 3]) -> [f32; 3] {
        let moved = rotate(self.wide_rotation(), wide(point));
        let position = wide(self.position);
        narrow([
            position[0] + moved[0],
            position[1] + moved[1],
            position[2] + moved[2],
        ])
    }

    /// A point of the world, in this frame's space.
    pub fn point_to_object(&self, point: [f32; 3]) -> [f32; 3] {
        let (point, position) = (wide(point), wide(self.position));
        let offset = [
            point[0] - position[0],
            point[1] - position[1],
            point[2] - position[2],
        ];
        narrow(rotate(transpose(self.wide_rotation()), offset))
    }

    /// A direction of this frame's space, in the world: rotated and not moved.
    pub fn vector_to_world(&self, vector: [f32; 3]) -> [f32; 3] {
        narrow(rotate(self.wide_rotation(), wide(vector)))
    }

    /// A direction of the world, in this frame's space.
    pub fn vector_to_object(&self, vector: [f32; 3]) -> [f32; 3] {
        narrow(rotate(transpose(self.wide_rotation()), wide(vector)))
    }

    /// The frame's right direction: the first column of the rotation.
    pub fn right_vector(&self) -> [f32; 3] {
        self.column(0)
    }

    /// The frame's up direction: the second column of the rotation.
    pub fn up_vector(&self) -> [f32; 3] {
        self.column(1)
    }

    /// The frame's back direction: the third column of the rotation.
    pub fn back_vector(&self) -> [f32; 3] {
        self.column(2)
    }

    /// The direction the frame looks along: the opposite of the third column.
    pub fn look_vector(&self) -> [f32; 3] {
        self.column(2).map(|n| -n)
    }

    fn column(&self, index: usize) -> [f32; 3] {
        [
            self.rotation[0][index],
            self.rotation[1][index],
            self.rotation[2][index],
        ]
    }

    /// The upright frame at `position` turned by `yaw` radians about Y.
    pub fn upright(position: [f32; 3], yaw: f32) -> CFrame {
        let (sin, cos) = yaw.sin_cos();
        CFrame {
            position,
            rotation: [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]],
        }
    }

    /// A frame at `position` whose right, up and back directions are the given
    /// columns. They are taken as they are.
    pub fn from_columns(position: [f32; 3], x: [f32; 3], y: [f32; 3], z: [f32; 3]) -> CFrame {
        CFrame {
            position,
            rotation: [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]],
        }
    }

    /// A frame at `at` that looks along `direction`, with `up` as near to its up as
    /// that allows. When `direction` runs along `up`, the X axis stands in for `up`.
    /// A direction of no length gives a rotation that is not a number.
    pub fn look_along(at: [f32; 3], direction: [f32; 3], up: [f32; 3]) -> CFrame {
        let back = unit(wide(direction).map(|n| -n));
        let mut right = cross(wide(up), back);
        if dot(right, right) < NO_DIRECTION {
            right = cross([1.0, 0.0, 0.0], back);
        }
        let right = unit(right);
        let up = cross(back, right);
        CFrame::from_columns(at, narrow(right), narrow(up), narrow(back))
    }

    /// A frame at `at` that looks at `target`; see [`look_along`](Self::look_along).
    pub fn look_at(at: [f32; 3], target: [f32; 3], up: [f32; 3]) -> CFrame {
        let (from, to) = (wide(at), wide(target));
        let direction = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        Self::look_along(at, narrow(direction), up)
    }

    /// A rotation from angles in radians, turned about Z first, then Y, then X. No
    /// translation.
    pub fn from_euler_xyz_radians(angles: [f64; 3]) -> CFrame {
        let yz = matrix_times(about(1, angles[1]), about(2, angles[2]));
        frame([0.0; 3], matrix_times(about(0, angles[0]), yz))
    }

    /// A rotation from angles in radians, turned about Z first, then X, then Y. No
    /// translation.
    pub fn from_euler_yxz_radians(angles: [f64; 3]) -> CFrame {
        let xz = matrix_times(about(0, angles[0]), about(2, angles[2]));
        frame([0.0; 3], matrix_times(about(1, angles[1]), xz))
    }

    /// The angles in radians that
    /// [`from_euler_xyz_radians`](Self::from_euler_xyz_radians) takes to give this
    /// rotation. When Y is a quarter turn the whole of the shared turn is given to X.
    pub fn to_euler_xyz_radians(&self) -> [f64; 3] {
        let m = self.wide_rotation();
        let y = m[0][2].clamp(-1.0, 1.0).asin();
        if m[0][2].abs() < GIMBAL_LOCK {
            [(-m[1][2]).atan2(m[2][2]), y, (-m[0][1]).atan2(m[0][0])]
        } else {
            [m[2][1].atan2(m[1][1]), y, 0.0]
        }
    }

    /// The angles in radians that
    /// [`from_euler_yxz_radians`](Self::from_euler_yxz_radians) takes to give this
    /// rotation. When X is a quarter turn the whole of the shared turn is given to Y.
    pub fn to_euler_yxz_radians(&self) -> [f64; 3] {
        let m = self.wide_rotation();
        let x = (-m[1][2]).clamp(-1.0, 1.0).asin();
        if m[1][2].abs() < GIMBAL_LOCK {
            [x, m[0][2].atan2(m[2][2]), m[1][0].atan2(m[1][1])]
        } else {
            [x, (-m[2][0]).atan2(m[0][0]), 0.0]
        }
    }

    /// A rotation from angles in radians, turned in that order. No translation.
    pub fn from_euler(angles: [f64; 3], order: RotationOrder) -> CFrame {
        let [first, second, third] = order.axes();
        let turn = |axis: usize| about(axis, angles[axis]);
        let rest = matrix_times(turn(second), turn(third));
        frame([0.0; 3], matrix_times(turn(first), rest))
    }

    /// The angles in radians that [`from_euler`](Self::from_euler) takes in that order
    /// to give this rotation. When the middle turn is a quarter turn the whole of the
    /// shared turn is given to the first axis of the order.
    pub fn to_euler(&self, order: RotationOrder) -> [f64; 3] {
        let m = self.wide_rotation();
        let [i, j, k] = order.axes();
        // 1 for an order that runs round X, Y, Z, and -1 for one that runs the other way.
        let way = if (i + 1) % 3 == j { 1.0 } else { -1.0 };
        let sine = way * m[i][k];
        let mut angles = [0.0; 3];
        angles[j] = sine.clamp(-1.0, 1.0).asin();
        if sine.abs() < GIMBAL_LOCK {
            angles[i] = (-way * m[j][k]).atan2(m[k][k]);
            angles[k] = (-way * m[i][j]).atan2(m[i][i]);
        } else {
            angles[i] = (way * m[k][j]).atan2(m[j][j]);
        }
        angles
    }

    /// The axis of the rotation, of unit length, and the angle about it in radians,
    /// from 0 to π. No rotation has the X axis.
    pub fn to_axis_angle(&self) -> ([f32; 3], f64) {
        let [x, y, z, w] = self.to_quaternion();
        let (axis, w) = if w < 0.0 {
            ([-x, -y, -z], -w)
        } else {
            ([x, y, z], w)
        };
        let sine = dot(axis, axis).sqrt();
        if sine < 1e-9 {
            return ([1.0, 0.0, 0.0], 0.0);
        }
        (narrow(axis.map(|n| n / sine)), 2.0 * sine.atan2(w))
    }

    /// The angle in radians, from 0 to π, of the turn from this rotation to another.
    pub fn angle_to(&self, other: &CFrame) -> f64 {
        self.inverse().times(other).to_axis_angle().1
    }

    /// The shortest rotation that turns the direction `from` to the direction `to`.
    /// Neither need be of unit length. Between opposite directions it is a half turn
    /// about an axis across them. No translation.
    pub fn between_directions(from: [f32; 3], to: [f32; 3]) -> CFrame {
        let (from, to) = (unit(wide(from)), unit(wide(to)));
        let axis = cross(from, to);
        let cosine = dot(from, to);
        if cosine < -1.0 + 1e-9 {
            let mut across = cross([1.0, 0.0, 0.0], from);
            if dot(across, across) < NO_DIRECTION {
                across = cross([0.0, 1.0, 0.0], from);
            }
            return Self::from_axis_angle(narrow(across), std::f64::consts::PI);
        }
        Self::from_quaternion([0.0; 3], [axis[0], axis[1], axis[2], 1.0 + cosine])
    }

    /// The frame with its directions made of unit length and square to each other: the
    /// right direction is kept, and the up direction as near as that allows.
    pub fn orthonormalized(&self) -> CFrame {
        let columns = transpose(self.wide_rotation());
        let right = unit(columns[0]);
        let back = unit(cross(right, columns[1]));
        let up = cross(back, right);
        frame(wide(self.position), transpose([right, up, back]))
    }

    /// A rotation of `angle` radians about `axis`, which need not be of unit length.
    /// No translation.
    pub fn from_axis_angle(axis: [f32; 3], angle: f64) -> CFrame {
        let [x, y, z] = unit(wide(axis));
        let (s, c) = angle.sin_cos();
        let t = 1.0 - c;
        frame(
            [0.0; 3],
            [
                [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
                [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
                [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
            ],
        )
    }

    /// A frame at `position` with the rotation of the quaternion `[x, y, z, w]`,
    /// which need not be of unit length.
    pub fn from_quaternion(position: [f32; 3], quaternion: [f64; 4]) -> CFrame {
        let length = quaternion.iter().map(|n| n * n).sum::<f64>().sqrt();
        let rotation = quaternion_matrix(quaternion.map(|n| n / length));
        frame(wide(position), rotation)
    }

    /// The rotation as a unit quaternion `[x, y, z, w]`.
    pub fn to_quaternion(&self) -> [f64; 4] {
        matrix_quaternion(self.wide_rotation())
    }

    /// The frame `alpha` of the way from this one to `goal`: the position in a
    /// straight line, the rotation at a steady rate along the shortest turn. An
    /// `alpha` outside 0 to 1 carries on past either end.
    pub fn lerp(&self, goal: &CFrame, alpha: f64) -> CFrame {
        let (from, to) = (wide(self.position), wide(goal.position));
        let position = [
            from[0] + (to[0] - from[0]) * alpha,
            from[1] + (to[1] - from[1]) * alpha,
            from[2] + (to[2] - from[2]) * alpha,
        ];
        let mixed = slerp(
            matrix_quaternion(self.wide_rotation()),
            matrix_quaternion(goal.wide_rotation()),
            alpha,
        );
        let length = mixed.iter().map(|n| n * n).sum::<f64>().sqrt();
        frame(position, quaternion_matrix(mixed.map(|n| n / length)))
    }
}

impl std::ops::Mul for CFrame {
    type Output = CFrame;

    fn mul(self, other: CFrame) -> CFrame {
        self.times(&other)
    }
}
