//! What an animation does to one joint: a turn and a move, and how two are mixed.

use placewright_core::value::{slerp, CFrame};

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

    /// A pose from a turn, which is made unit, and a translation.
    pub fn new(rotation: [f64; 4], translation: [f64; 3]) -> JointPose {
        JointPose {
            rotation: unit(rotation),
            translation,
        }
    }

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
        JointPose {
            rotation: unit(slerp(self.rotation, goal.rotation, alpha)),
            translation,
        }
    }

    /// This pose and then a step from it: the step's turn is about the axes this one's
    /// turn leaves, and its move is added.
    pub fn then(&self, step: &JointPose) -> JointPose {
        JointPose {
            rotation: unit(multiply(self.rotation, step.rotation)),
            translation: std::array::from_fn(|i| self.translation[i] + step.translation[i]),
        }
    }

    /// The step that [`then`](Self::then) takes from this pose to another.
    pub fn step_to(&self, goal: &JointPose) -> JointPose {
        let [x, y, z, w] = self.rotation;
        JointPose {
            rotation: unit(multiply([-x, -y, -z, w], goal.rotation)),
            translation: std::array::from_fn(|i| goal.translation[i] - self.translation[i]),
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
