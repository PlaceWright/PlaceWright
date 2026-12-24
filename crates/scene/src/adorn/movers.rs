//! What the movers, a `PlaneConstraint` and a `RigidConstraint` look like while their
//! `Visible` is on: arrows for what pushes, arrows with another bent round them for what
//! turns, and the line, the plane or the bar the rest hold to.

use placewright_core::constraint::{with_axes, world_frame, ATTACHMENT};
use placewright_core::value::vector::{add, between, cross, direction, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Reader};
use placewright_render::{Block, Color, Shape};

use crate::parts::constraints::{across, bar, line, piece};

/// How long an arrow that only shows a way is, how thick, and its head, in studs.
const ARROW: f32 = 2.5;
const THICK: f32 = 0.12;
const HEAD_LONG: f32 = 0.5;
const HEAD_WIDE: f32 = 0.4;

/// The steps an arrow's head narrows in, as the renderer has no cone.
const HEAD_STEPS: usize = 5;

/// How far round, and in how many pieces, the arrow that shows a turn is bent, and its
/// radius.
const TURN: f32 = 270.0;
const TURN_PIECES: usize = 18;
const TURN_RADIUS: f32 = 1.0;

/// How wide and thick a plane is drawn.
const PLANE: f32 = 3.0;
const PLANE_THICK: f32 = 0.05;

/// How thick a `RigidConstraint` is drawn.
const RIGID: f32 = 0.25;

/// The classes drawn here.
pub(crate) const CLASSES: [&str; 10] = [
    "AlignOrientation",
    "AlignPosition",
    "AngularVelocity",
    "LineForce",
    "LinearVelocity",
    "Plane",
    "PlaneConstraint",
    "RigidConstraint",
    "Torque",
    "VectorForce",
];

/// Adds what a constraint of one of these classes is drawn as, and says whether it is one.
pub(crate) fn draw(
    model: &DataModel,
    id: InstanceId,
    class: &str,
    paint: Color,
    out: &mut Vec<Block>,
) -> bool {
    if !CLASSES.contains(&class) {
        return false;
    }
    let of = model.read(id);
    let end = |name: &str| {
        let attachment = of.instance_of(name, ATTACHMENT)?;
        Some(world_frame(model, attachment))
    };
    let first = end("Attachment0");
    let second = end("Attachment1");
    let mut pen = Pen { paint, out };
    let Some(first) = first else {
        return true;
    };
    let from = first.position;
    let vector = |name: &str| of.finite_vector(name).unwrap_or_default();
    // The frame a mover's numbers are seen from; without the attachment it names, none.
    let relative = match of.item("RelativeTo", 0) {
        0 => Some(first),
        1 => second,
        _ => Some(CFrame::IDENTITY),
    };
    let seen = |own: [f32; 3]| relative.map(|frame| frame.vector_to_world(own));
    match class {
        "VectorForce" => pen.pointer(from, seen(vector("Force"))),
        "LinearVelocity" => velocity(&mut pen, of, from, &seen),
        "Torque" => pen.turn(from, seen(vector("Torque"))),
        "AngularVelocity" => pen.turn(from, seen(vector("AngularVelocity"))),
        "AlignPosition" => {
            let goal = if of.item("Mode", 0) == 0 {
                of.finite_vector("Position")
            } else {
                second.map(|frame| frame.position)
            };
            if let Some(goal) = goal {
                pen.arrow(from, goal);
            }
        }
        "AlignOrientation" => {
            // The way its axis points, with the turn about it, and the way it is to point.
            pen.turn(from, Some(first.right_vector()));
            let goal = facing(of, &first, second.as_ref());
            pen.pointer(from, goal);
        }
        "LineForce" => {
            if let Some(second) = second {
                let to = second.position;
                let pulls = of.number("Magnitude", 0.0) >= 0.0;
                let both = of.flag("ReactionForceEnabled", false);
                pen.out.extend(bar(from, to, THICK, paint));
                let middle = between(from, to, 0.5);
                // On its first half what is done to the first, and on its other half what
                // is done to the second, if anything is.
                pen.head(between(from, to, 0.35), sub(to, from), pulls);
                if both {
                    pen.head(between(to, from, 0.35), sub(middle, to), pulls);
                }
            }
        }
        "PlaneConstraint" | "Plane" => {
            let size = [PLANE_THICK, PLANE, PLANE];
            pen.out.push(piece(&first, size, Shape::Block, paint));
            let up = scale(first.right_vector(), HEAD_LONG * 1.5);
            pen.arrow(from, add(from, up));
        }
        _ => {
            if let Some(second) = second {
                pen.out.extend(bar(from, second.position, RIGID, paint));
            }
        }
    }
    true
}

/// A `LinearVelocity`: the way it goes, along its line, in its plane or any way.
fn velocity(
    pen: &mut Pen<'_>,
    of: Reader<'_>,
    from: [f32; 3],
    seen: &dyn Fn([f32; 3]) -> Option<[f32; 3]>,
) {
    let vector = |name: &str| of.finite_vector(name).unwrap_or_default();
    match of.item("VelocityConstraintMode", 0) {
        0 => {
            let back = of.number("LineVelocity", 0.0) < 0.0;
            let way = scale(vector("LineDirection"), if back { -1.0 } else { 1.0 });
            pen.pointer(from, seen(way));
        }
        1 => {
            // Seen from an attachment, the plane is that of its own first two axes.
            let axes = if of.item("RelativeTo", 0) > 1 {
                let given = vector("PrimaryTangentAxis");
                let given = direction(given).unwrap_or([1.0, 0.0, 0.0]);
                with_axes(&CFrame::IDENTITY, given, vector("SecondaryTangentAxis"))
            } else {
                CFrame::IDENTITY
            };
            let [x, y] = of.pair("PlaneVelocity").unwrap_or_default();
            let axes = [axes.right_vector(), axes.up_vector()].map(seen);
            if let [Some(right), Some(up)] = axes {
                let normal = cross(right, up);
                let at = with_axes(&CFrame::from_position(from), normal, right);
                let size = [PLANE_THICK, PLANE, PLANE];
                pen.out.push(piece(&at, size, Shape::Block, pen.paint));
                pen.pointer(from, Some(add(scale(right, x), scale(up, y))));
            }
        }
        _ => pen.pointer(from, seen(vector("VectorVelocity"))),
    }
}

/// The way an `AlignOrientation` wants its first attachment's axis to point, if it wants
/// one way.
fn facing(of: Reader<'_>, first: &CFrame, second: Option<&CFrame>) -> Option<[f32; 3]> {
    let one = of.item("Mode", 0) == 0;
    // By the numbers of the `AlignType` items: 4 is `PrimaryAxisLookAt`.
    if of.item("AlignType", 0) == 4 {
        let at = if one {
            of.finite_vector("LookAtPosition")
        } else {
            second.map(|frame| frame.position)
        };
        return Some(sub(at?, first.position));
    }
    if one {
        return Some(of.cframe("CFrame")?.right_vector());
    }
    Some(second?.right_vector())
}

struct Pen<'a> {
    paint: Color,
    out: &'a mut Vec<Block>,
}

impl Pen<'_> {
    /// A head on a line at a place, pointing along `way` or against it.
    fn head(&mut self, at: [f32; 3], way: [f32; 3], along: bool) {
        let Some(way) = direction(way) else {
            return;
        };
        let way = if along { way } else { scale(way, -1.0) };
        let step = HEAD_LONG / HEAD_STEPS as f32;
        for n in 0..HEAD_STEPS {
            let start = add(at, scale(way, step * n as f32));
            let wide = HEAD_WIDE * (1.0 - n as f32 / HEAD_STEPS as f32);
            let end = add(start, scale(way, step));
            self.out.extend(bar(start, end, wide, self.paint));
        }
    }

    /// An arrow from one place to another, its point at the second.
    fn arrow(&mut self, from: [f32; 3], to: [f32; 3]) {
        let along = sub(to, from);
        let Some(way) = direction(along) else {
            return;
        };
        let neck = add(from, scale(way, (length(along) - HEAD_LONG).max(0.0)));
        self.out.extend(bar(from, neck, THICK, self.paint));
        self.head(neck, way, true);
    }

    /// An arrow the way something goes, as long however strong it is; none if it goes
    /// nowhere.
    fn pointer(&mut self, from: [f32; 3], way: Option<[f32; 3]>) {
        if let Some(way) = way.and_then(direction) {
            self.arrow(from, add(from, scale(way, ARROW)));
        }
    }

    /// An arrow along the axis of a turn, and one bent about it the way it turns.
    fn turn(&mut self, from: [f32; 3], about: Option<[f32; 3]>) {
        let Some(way) = about.and_then(direction) else {
            return;
        };
        let half = scale(way, ARROW / 2.0);
        self.arrow(sub(from, half), add(from, half));
        let frame = with_axes(&CFrame::from_position(from), way, across(way));
        let points: Vec<[f32; 3]> = (0..=TURN_PIECES)
            .map(|n| {
                let round = (TURN * n as f32 / TURN_PIECES as f32).to_radians();
                let (sine, cosine) = round.sin_cos();
                frame.point_to_world([0.0, cosine * TURN_RADIUS, sine * TURN_RADIUS])
            })
            .collect();
        self.out.extend(line(&points, THICK * 0.7, self.paint));
        if let [.., before, last] = points[..] {
            self.head(last, sub(last, before), true);
        }
    }
}
