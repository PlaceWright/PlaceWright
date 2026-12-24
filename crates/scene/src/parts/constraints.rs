//! What a constraint or an attachment whose `Visible` is on looks like: ropes, rods,
//! springs and the bearings of joints, each made of plain blocks.

use placewright_core::constraint::{attachments, tilted, with_axes, world_frame};
use placewright_core::value::vector::{add, between, cross, direction, length, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Block, Color, Finish, Material, Shape};

use crate::placed;

/// How wide an attachment is drawn, in studs, and its colour.
const ATTACHMENT_SIZE: f32 = 0.35;
const ATTACHMENT_COLOR: Color = Color::new(0.45, 0.85, 0.35);

/// The pieces a slack rope is drawn in, and each turn of a coil.
const ROPE_PIECES: usize = 12;
const COIL_PIECES: usize = 12;

/// The most turns of a coil that are drawn.
const MOST_COILS: f32 = 32.0;

/// How much longer than it needs to be, in studs, a rope is before it is seen to hang.
const SLACK: f32 = 0.05;

/// Adds the blocks a constraint or an attachment is drawn as, if it is one that shows.
pub(crate) fn draw(model: &DataModel, id: InstanceId, out: &mut Vec<Block>) {
    let Ok(class) = model.class_name(id) else {
        return;
    };
    let class = &*class;
    let attachment = matches!(class, "Attachment" | "Bone");
    let joint = class.ends_with("Constraint") || crate::adorn::movers::CLASSES.contains(&class);
    let shows = |name| model.read(id).flag(name, false);
    if !(attachment || joint) || !shows("Visible") {
        return;
    }
    if attachment {
        let at = world_frame(model, id);
        out.push(ball(at.position, ATTACHMENT_SIZE, ATTACHMENT_COLOR));
        return;
    }
    if !shows("Enabled") {
        return;
    }
    if crate::adorn::movers::draw(model, id, class, color(model, id), out) {
        return;
    }
    let Some(ends) = attachments(model, id) else {
        return;
    };
    let [first, second] = ends.map(|end| world_frame(model, end));
    let (from, to) = (first.position, second.position);
    let paint = color(model, id);
    let measure = |name| model.read(id).number(name, 0.0).max(0.0);
    match class {
        "RodConstraint" => out.extend(bar(from, to, measure("Thickness"), paint)),
        "RopeConstraint" => {
            // A winch keeps its rope as short as it can.
            let long = if shows("WinchEnabled") {
                0.0
            } else {
                measure("Length")
            };
            let points = hanging(from, to, long);
            out.extend(line(&points, measure("Thickness"), paint));
        }
        "SpringConstraint" => {
            let turns = measure("Coils").min(MOST_COILS);
            let points = coil(from, to, measure("Radius"), turns);
            out.extend(line(&points, measure("Thickness"), paint));
        }
        "TorsionSpringConstraint" => {
            // Wound flat, about the way it turns.
            let radius = measure("Radius");
            let half = first.right_vector().map(|n| n * radius * 0.25);
            let (one, two) = (sub(from, half), add(from, half));
            let points = coil(one, two, radius, measure("Coils").min(MOST_COILS));
            out.extend(line(&points, radius * 0.12, paint));
        }
        "BallSocketConstraint" | "UniversalConstraint" => {
            out.push(ball(from, measure("Radius") * 2.0, paint));
        }
        "HingeConstraint" => {
            let radius = measure("Radius");
            let half = first.right_vector().map(|n| n * radius);
            out.extend(bar(sub(from, half), add(from, half), radius * 2.0, paint));
        }
        "PrismaticConstraint" | "CylindricalConstraint" => {
            let size = measure("Size");
            out.extend(bar(from, to, size * 0.4, paint));
            out.push(piece(
                &second,
                [size * 2.0, size, size],
                Shape::Block,
                paint,
            ));
            if class == "CylindricalConstraint" && shows("RotationAxisVisible") {
                let about = tilted(&first, measure("InclinationAngle").to_radians());
                let half = about.right_vector().map(|n| n * size * 2.0);
                out.extend(bar(sub(to, half), add(to, half), size * 0.4, paint));
            }
        }
        _ => {}
    }
}

/// The colour a constraint is painted: its `Color` is one of the palette.
fn color(model: &DataModel, id: InstanceId) -> Color {
    let value = model.get(id, "Color").unwrap_or(Value::Nil);
    placewright_classdata::brick_rgb(&value).map_or(Color::WHITE, |[r, g, b]| Color::new(r, g, b))
}

pub(crate) fn piece(at: &CFrame, size: [f32; 3], shape: Shape, color: Color) -> Block {
    Block {
        transform: placed(*at),
        size,
        shape,
        bevel: 0.0,
        color,
        transparency: 0.0,
        cast_shadow: true,
        faded_here: false,
        material: Material::SmoothPlastic,
        reflectance: 0.0,
        finish: [Finish::Smooth; 6],
        surfaces: Vec::new(),
        model: None,
    }
}

fn ball(at: [f32; 3], width: f32, color: Color) -> Block {
    piece(&CFrame::from_position(at), [width; 3], Shape::Ball, color)
}

/// A round bar between two points, or none between a point and itself.
pub(crate) fn bar(from: [f32; 3], to: [f32; 3], thick: f32, color: Color) -> Option<Block> {
    let along = sub(to, from);
    let way = direction(along)?;
    let middle = CFrame::from_position(between(from, to, 0.5));
    let at = with_axes(&middle, way, across(way));
    let size = [length(along), thick, thick];
    Some(piece(&at, size, Shape::Cylinder, color))
}

/// Bars from each point to the next, each a little long so that no gap shows at a bend.
pub(crate) fn line(points: &[[f32; 3]], thick: f32, color: Color) -> Vec<Block> {
    let bent = points.len() > 2;
    points
        .windows(2)
        .filter_map(|ends| bar(ends[0], ends[1], thick, color))
        .map(|mut bar| {
            if bent {
                bar.size[0] += thick * 0.5;
            }
            bar
        })
        .collect()
}

/// Whichever of the world's axes a direction leans on least of up and along X.
pub(crate) fn across(way: [f32; 3]) -> [f32; 3] {
    if way[1].abs() < 0.8 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    }
}

/// The points along a rope `long` studs long between two ends: straight if it is
/// taut, and hanging as a parabola of that length, near enough, if it is not.
fn hanging(from: [f32; 3], to: [f32; 3], long: f32) -> Vec<[f32; 3]> {
    let apart = length(sub(to, from));
    let slack = long - apart;
    if slack < SLACK {
        return vec![from, to];
    }
    let sink = (0.375 * apart * slack)
        .sqrt()
        .max(slack * 0.5)
        .min(long * 0.5);
    (0..=ROPE_PIECES)
        .map(|at| {
            let share = at as f32 / ROPE_PIECES as f32;
            let mut point = [0, 1, 2].map(|n| from[n] + (to[n] - from[n]) * share);
            point[1] -= 4.0 * sink * share * (1.0 - share);
            point
        })
        .collect()
}

/// The points along a coil between two ends.
fn coil(from: [f32; 3], to: [f32; 3], radius: f32, turns: f32) -> Vec<[f32; 3]> {
    let Some(way) = direction(sub(to, from)) else {
        return Vec::new();
    };
    let frame = with_axes(&CFrame::IDENTITY, way, across(way));
    let up = frame.up_vector();
    let side = cross(way, up);
    let pieces = ((turns * COIL_PIECES as f32).ceil() as usize).max(1);
    let mut points = vec![from];
    points.extend((0..=pieces).map(|at| {
        let share = at as f32 / pieces as f32;
        let (sine, cosine) = (share * turns * std::f32::consts::TAU).sin_cos();
        [0, 1, 2].map(|n| {
            from[n] + (to[n] - from[n]) * share + (up[n] * cosine + side[n] * sine) * radius
        })
    }));
    points.push(to);
    points
}
