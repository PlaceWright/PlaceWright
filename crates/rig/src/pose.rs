//! What an animation does to one joint: a turn and a move, and how two are mixed.

use placewright_core::value::CFrame;

/// The value of one joint's `Transform`: a rotation as a unit quaternion
/// `[x, y, z, w]`, and a translation in studs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointPose {
    /// The rotation, as a unit quaternion `[x, y, z, w]`.
    pub rotation: [f64; 4],
    /// The translation, in studs.
    pub translation: [f64; 3],
}

fn multiply(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (a, b);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn dot(a: [f64; 4], b: [f64; 4]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn unit(q: [f64; 4]) -> [f64; 4] {
    let length = dot(q, q).sqrt();
    if length < 1e-12 {
        JointPose::REST.rotation
    } else {
        q.map(|n| n / length)
    }
}

impl JointPose {
    /// No turn and no move: the joint as the rig's rest pose has it.
    pub const REST: JointPose = JointPose {
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [0.0; 3],
    };

    /// A pose from angles in degrees and a translation. The angles turn about X, then
    /// Y, then Z, each about the axis as the turns before left it, as `CFrame.Angles`
    /// does.
    pub fn from_degrees(angles: [f64; 3], translation: [f64; 3]) -> JointPose {
        let about = |axis: usize, degrees: f64| {
            let (s, c) = (degrees.to_radians() / 2.0).sin_cos();
            let mut q = [0.0, 0.0, 0.0, c];
            q[axis] = s;
            q
        };
        let yz = multiply(about(1, angles[1]), about(2, angles[2]));
        JointPose {
            rotation: unit(multiply(about(0, angles[0]), yz)),
            translation,
        }
    }

    /// The pose a `CFrame` holds, as an animation's pose gives a joint's `Transform`.
    pub fn from_cframe(frame: &CFrame) -> JointPose {
        JointPose {
            rotation: unit(frame.to_quaternion()),
            translation: frame.position.map(f64::from),
        }
    }

    /// The pose as a `CFrame`, as `Motor6D.Transform` holds it.
    pub fn to_cframe(&self) -> CFrame {
        CFrame::from_quaternion(self.translation.map(|n| n as f32), self.rotation)
    }

    /// The pose `alpha` of the way from this one to `goal`: the translation in a
    /// straight line, the rotation at a steady rate along the shortest turn.
    pub fn lerp(&self, goal: &JointPose, alpha: f64) -> JointPose {
        let mut translation = [0.0; 3];
        for (out, (a, b)) in translation
            .iter_mut()
            .zip(self.translation.iter().zip(goal.translation))
        {
            *out = a + (b - a) * alpha;
        }
        let a = self.rotation;
        let mut b = goal.rotation;
        let mut cosine = dot(a, b);
        if cosine < 0.0 {
            b = b.map(|n| -n);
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
        let mut rotation = [0.0; 4];
        for (out, (x, y)) in rotation.iter_mut().zip(a.iter().zip(b)) {
            *out = x * keep + y * take;
        }
        JointPose {
            rotation: unit(rotation),
            translation,
        }
    }

    /// The weighted mean of several poses. Weights need not add up to one; with no
    /// weight at all the result is the rest pose. Rotations are mixed as quaternions
    /// and made unit again, which for two poses is the turn part of the way between.
    pub fn blend(poses: &[(f64, JointPose)]) -> JointPose {
        let total: f64 = poses.iter().map(|(weight, _)| weight).sum();
        if total <= 0.0 {
            return JointPose::REST;
        }
        let Some((_, first)) = poses.iter().find(|(weight, _)| *weight > 0.0) else {
            return JointPose::REST;
        };
        let mut rotation = [0.0; 4];
        let mut translation = [0.0; 3];
        for (weight, pose) in poses {
            let share = weight / total;
            // A quaternion and its negative are the same turn: keep to one side.
            let side = if dot(first.rotation, pose.rotation) < 0.0 {
                -share
            } else {
                share
            };
            for (out, n) in rotation.iter_mut().zip(pose.rotation) {
                *out += n * side;
            }
            for (out, n) in translation.iter_mut().zip(pose.translation) {
                *out += n * share;
            }
        }
        JointPose {
            rotation: unit(rotation),
            translation,
        }
    }
}
