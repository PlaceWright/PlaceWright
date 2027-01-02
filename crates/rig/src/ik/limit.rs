//! How far a joint of a chain may turn: what a `HingeConstraint` or a
//! `BallSocketConstraint` between the same two parts lets it.

use std::f64::consts::{FRAC_PI_2, PI};

use placewright_core::value::CFrame;
use placewright_core::{constraint, DataModel, InstanceId};

/// The classes whose limits a chain keeps, which are those the public guide names.
pub(super) const CLASSES: [&str; 2] = ["HingeConstraint", "BallSocketConstraint"];

const ACROSS: [f32; 3] = [1.0, 0.0, 0.0];

/// From one angle up to another, in radians.
type Range = [f64; 2];

#[derive(Clone, Copy, Debug)]
enum Kind {
    /// It turns about the X axis alone.
    Hinge(Option<Range>),
    /// Its X axis stays within an angle of where it rests, and it turns about that axis.
    Ball { cone: f64, twist: Option<Range> },
}

/// What one constraint lets a joint do. The joint's own turn is its `Transform`'s.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limit {
    kind: Kind,
    /// The constraint's first attachment as the joint's own frame on that part sees it,
    /// and its second as the frame on the other part does.
    ends: [CFrame; 2],
    /// Whether its first attachment is on the part that the joint moves.
    swapped: bool,
}

/// A limb's name without its side.
fn limb_of(name: &str) -> &str {
    let sides = ["Left", "Right"].into_iter();
    let limb = sides.filter_map(|side| name.strip_prefix(side)).next();
    limb.unwrap_or(name)
}

/// How far the joint that moves a limb of a standard R15 character turns on Roblox, in
/// degrees: the angle of its cone, and the least and the most it twists.
pub fn standard_limit(limb: &str) -> Option<[f64; 3]> {
    Some(match limb_of(limb) {
        "UpperTorso" => [20.0, -40.0, 20.0],
        "Head" => [45.0, -40.0, 40.0],
        "UpperArm" => [110.0, -85.0, 85.0],
        "LowerArm" => [20.0, 5.0, 120.0],
        "Hand" => [30.0, -10.0, 10.0],
        "UpperLeg" => [40.0, -5.0, 80.0],
        "LowerLeg" => [5.0, -120.0, -5.0],
        "Foot" => [10.0, -10.0, 10.0],
        _ => return None,
    })
}

fn rotation(frame: CFrame) -> CFrame {
    CFrame {
        position: [0.0; 3],
        ..frame
    }
}

fn about_x(angle: f64) -> CFrame {
    CFrame::from_axis_angle(ACROSS, angle)
}

/// The turn about X in a rotation, in radians, from -π to π.
fn twist_of(turn: &CFrame) -> f64 {
    let [x, _, _, w] = turn.to_quaternion();
    let (x, w) = if w < 0.0 { (-x, -w) } else { (x, w) };
    if x.abs() < 1e-12 && w.abs() < 1e-12 {
        return 0.0;
    }
    2.0 * x.atan2(w)
}

/// The angle within a range that is the fewest degrees round from another.
fn nearest(angle: f64, [low, high]: Range) -> f64 {
    let turn = std::f64::consts::TAU;
    for whole in [0.0, turn, -turn] {
        if (low..=high).contains(&(angle + whole)) {
            return angle + whole;
        }
    }
    let gap = |to: f64| {
        let gap = (angle - to).rem_euclid(turn);
        gap.min(turn - gap)
    };
    if gap(low) <= gap(high) {
        low
    } else {
        high
    }
}

impl Limit {
    /// Reads what a constraint between `above` and `moved` lets the joint between them do,
    /// whose own frames on the two are `c0` and `c1`.
    pub(super) fn read(
        model: &DataModel,
        id: InstanceId,
        [above, moved]: [InstanceId; 2],
        [c0, c1]: [CFrame; 2],
    ) -> Option<Limit> {
        let read = model.read(id);
        if !read.flag("Enabled", true) {
            return None;
        }
        let seats = constraint::attachments(model, id)?.map(|one| constraint::seat(model, one));
        let [Some((Some(one), first)), Some((Some(two), second))] = seats else {
            return None;
        };
        let swapped = match (one, two) {
            pair if pair == (above, moved) => false,
            pair if pair == (moved, above) => true,
            _ => return None,
        };
        let range = |low: &str, high: &str| {
            let of = |name: &str| f64::from(read.number(name, 0.0)).to_radians();
            let (low, high) = (of(low), of(high));
            [low.min(high), low.max(high)]
        };
        let is_limited = read.flag("LimitsEnabled", false);
        let kind = if read.is(CLASSES[0]) {
            Kind::Hinge(is_limited.then(|| range("LowerAngle", "UpperAngle")))
        } else {
            if !is_limited {
                return None;
            }
            let twists = read.flag("TwistLimitsEnabled", false);
            Kind::Ball {
                cone: f64::from(read.number("UpperAngle", 45.0)).to_radians(),
                twist: twists.then(|| range("TwistLowerAngle", "TwistUpperAngle")),
            }
        };
        let [first_in, second_in] = if swapped { [c1, c0] } else { [c0, c1] };
        let ends = [first_in.inverse() * first, second_in.inverse() * second].map(rotation);
        let finite = |frame: &CFrame| frame.rotation.iter().flatten().all(|n| n.is_finite());
        ends.iter().all(finite).then_some(Limit {
            kind,
            ends,
            swapped,
        })
    }

    /// The joint's turn as the constraint sees it: the second attachment from the first.
    fn seen(&self, turn: &CFrame) -> CFrame {
        let turn = if self.swapped { turn.inverse() } else { *turn };
        self.ends[0].inverse() * turn * self.ends[1]
    }

    fn unseen(&self, seen: &CFrame) -> CFrame {
        let turn = self.ends[0] * *seen * self.ends[1].inverse();
        if self.swapped {
            turn.inverse()
        } else {
            turn
        }
    }

    /// The turn nearest to another that the constraint allows.
    pub(super) fn keep(&self, turn: &CFrame) -> CFrame {
        let seen = self.seen(turn);
        let twist = twist_of(&seen);
        let kept = match self.kind {
            Kind::Hinge(range) => about_x(range.map_or(twist, |range| nearest(twist, range))),
            Kind::Ball { cone, twist: range } => {
                let swing = seen * about_x(-twist);
                let (axis, angle) = swing.to_axis_angle();
                let within = range.is_none_or(|[low, high]| (low..=high).contains(&twist));
                if angle <= cone && within {
                    return *turn;
                }
                let twist = range.map_or(twist, |range| nearest(twist, range));
                CFrame::from_axis_angle(axis, angle.min(cone.max(0.0))) * about_x(twist)
            }
        };
        self.unseen(&kept)
    }

    /// A turn a little further about X than another, to the side with more room.
    pub(super) fn bent(&self, turn: &CFrame) -> CFrame {
        /// In radians.
        const LITTLE: f64 = 0.1;
        let seen = self.seen(turn);
        let range = match self.kind {
            Kind::Hinge(range) => range.unwrap_or([-PI, PI]),
            Kind::Ball { twist, .. } => twist.unwrap_or([0.0; 2]),
        };
        let twist = twist_of(&seen);
        let [below, above] = [twist - range[0], range[1] - twist];
        let more = if below > above {
            -LITTLE.min(below)
        } else {
            LITTLE.min(above.max(0.0))
        };
        self.unseen(&(seen * about_x(more)))
    }

    /// The limit of a standard R15 character's joint on Roblox, by the name of the limb it
    /// moves.
    pub(super) fn of_limb(name: &str) -> Option<Limit> {
        let [cone, low, high] = standard_limit(name)?.map(f64::to_radians);
        let (limb, is_left) = (limb_of(name), name.starts_with("Left"));
        // A shoulder's cone is about the way out from the body, and its twist is the arm's own.
        let ends = if limb == "UpperArm" {
            let quarter = CFrame::from_axis_angle([0.0, 0.0, 1.0], -FRAC_PI_2);
            let about = CFrame::from_axis_angle([0.0, 1.0, 0.0], if is_left { PI } else { 0.0 });
            [about, about * quarter]
        } else {
            [CFrame::IDENTITY; 2]
        };
        Some(Limit {
            kind: Kind::Ball {
                cone,
                twist: Some([low, high]),
            },
            ends,
            swapped: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(kind: Kind, swapped: bool) -> Limit {
        Limit {
            kind,
            ends: [CFrame::IDENTITY; 2],
            swapped,
        }
    }

    fn degrees(x: f64, y: f64, z: f64) -> CFrame {
        CFrame::from_euler_xyz_radians([x, y, z].map(f64::to_radians))
    }

    #[test]
    fn a_hinge_keeps_only_the_turn_about_its_axis() {
        let free = limit(Kind::Hinge(None), false);
        assert!(
            free.keep(&degrees(40.0, 0.0, 0.0))
                .angle_to(&degrees(40.0, 0.0, 0.0))
                < 1e-3
        );
        let (axis, _) = free.keep(&degrees(40.0, 20.0, 10.0)).to_axis_angle();
        assert!(axis[0].abs() > 0.9999, "{axis:?}");
        let range = [-10f64, 30.0].map(f64::to_radians);
        for (swapped, way) in [(false, 1.0), (true, -1.0)] {
            let kept = limit(Kind::Hinge(Some(range)), swapped);
            for (given, want) in [(50.0, 30.0), (-50.0, -10.0), (5.0, 5.0)] {
                let kept = kept.keep(&degrees(given * way, 0.0, 0.0));
                let off = kept.angle_to(&degrees(want * way, 0.0, 0.0));
                assert!(off < 1e-3, "{given} {swapped}: {off}");
            }
        }
    }

    #[test]
    fn a_ball_keeps_within_its_cone_and_its_twist() {
        let ball = limit(
            Kind::Ball {
                cone: 20f64.to_radians(),
                twist: Some([-10f64, 30.0].map(f64::to_radians)),
            },
            false,
        );
        let free = degrees(12.0, 0.0, 15.0);
        assert!(ball.keep(&free).angle_to(&free) < 1e-3);
        let kept = ball.keep(&degrees(0.0, 0.0, 70.0));
        assert!(kept.angle_to(&degrees(0.0, 0.0, 20.0)) < 1e-3);
        assert!((twist_of(&ball.keep(&degrees(-60.0, 0.0, 0.0))).to_degrees() + 10.0).abs() < 1e-3);
        // Half a turn about the other axis is no twist at all, and must not be a NaN.
        let kept = ball.keep(&degrees(0.0, 180.0, 0.0));
        assert!(kept.rotation.iter().flatten().all(|n| n.is_finite()));
    }
}
