//! Which part the pointer is over, what a click there selects, and the box round a thing.

use placewright_core::part::PartShape;
use placewright_core::value::vector::{cross, dot, length, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{shape_mesh, Shape};

/// A way from a point, as long as it takes.
type Ray = ([f32; 3], [f32; 3]);

/// A box in the world: where its middle is, how it is turned, and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub at: CFrame,
    pub size: [f32; 3],
}

impl Bounds {
    /// The ends of its twelve edges.
    pub fn edges(&self) -> [[[f32; 3]; 2]; 12] {
        let corner = |n: usize| {
            let side = |axis: usize| if n >> axis & 1 == 1 { 0.5 } else { -0.5 };
            let to = [0, 1, 2].map(|axis| side(axis) * self.size[axis]);
            self.at.point_to_world(to)
        };
        const EDGES: [[usize; 2]; 12] = [
            [0, 1],
            [2, 3],
            [4, 5],
            [6, 7],
            [0, 2],
            [1, 3],
            [4, 6],
            [5, 7],
            [0, 4],
            [1, 5],
            [2, 6],
            [3, 7],
        ];
        EDGES.map(|ends| ends.map(corner))
    }

    /// The radius of the ball round it.
    pub fn radius(&self) -> f32 {
        length(self.size) / 2.0
    }
}

/// The box of one part. `None` for what is no part, and for the terrain, whose ground is not
/// the box it has.
pub fn part_bounds(model: &DataModel, id: InstanceId) -> Option<Bounds> {
    if !model.is_a(id, "BasePart").ok()? || model.is_a(id, "Terrain").ok()? {
        return None;
    }
    let (Value::CFrame(at), Value::Vector3(size)) =
        (model.get(id, "CFrame").ok()?, model.get(id, "Size").ok()?)
    else {
        return None;
    };
    let size = PartShape::of(model, id).extent(size);
    Some(Bounds { at, size })
}

/// The box round everything an instance is and holds, turned as its `PrimaryPart` is, or as
/// its one part is.
pub fn bounds(model: &DataModel, id: InstanceId) -> Option<Bounds> {
    if let Some(own) = part_bounds(model, id) {
        return Some(own);
    }
    let parts = crate::selection::parts_of(model, id);
    let boxes: Vec<Bounds> = parts
        .iter()
        .filter_map(|part| part_bounds(model, *part))
        .collect();
    let primary = match model.get(id, "PrimaryPart") {
        Ok(Value::Instance(Some(part))) => part_bounds(model, part),
        _ => None,
    };
    let turned = match (primary, &boxes[..]) {
        (Some(primary), _) => primary.at,
        (None, [one]) => return Some(*one),
        (None, []) => return None,
        (None, _) => CFrame::IDENTITY,
    };
    let (mut least, mut most) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for end in boxes.iter().flat_map(Bounds::edges).flatten() {
        let end = turned.point_to_object(end);
        for axis in 0..3 {
            least[axis] = least[axis].min(end[axis]);
            most[axis] = most[axis].max(end[axis]);
        }
    }
    let middle = [0, 1, 2].map(|axis| (least[axis] + most[axis]) / 2.0);
    Some(Bounds {
        at: CFrame {
            position: turned.point_to_world(middle),
            rotation: turned.rotation,
        },
        size: sub(most, least),
    })
}

/// The first part along a ray, and how many times the ray's direction away it is. A locked
/// part is passed through, as one that cannot be selected by pointing at it. A mesh and a
/// union count as their boxes, and the terrain is no part.
pub fn part_at(model: &DataModel, ray: Ray) -> Option<(InstanceId, f32)> {
    let workspace = model.service("Workspace")?;
    let mut first: Option<(InstanceId, f32)> = None;
    for id in model.under(workspace, "BasePart") {
        let Some(bounds) = part_bounds(model, id) else {
            continue;
        };
        let nearer = |away: &f32| first.is_none_or(|(_, nearest)| *away < nearest);
        let own = (
            bounds.at.point_to_object(ray.0),
            bounds.at.vector_to_object(ray.1),
        );
        let Some(away) = into_box(own, bounds.size).filter(nearer) else {
            continue;
        };
        if matches!(model.get(id, "Locked"), Ok(Value::Bool(true))) {
            continue;
        }
        let shape = match PartShape::of(model, id) {
            PartShape::Block => None,
            PartShape::Ball => Some(Shape::Ball),
            PartShape::Cylinder => Some(Shape::Cylinder),
            PartShape::Wedge => Some(Shape::Wedge),
            PartShape::CornerWedge => Some(Shape::CornerWedge),
        };
        let away = match shape {
            None => Some(away),
            Some(shape) => onto_shape(own, bounds.size, shape),
        };
        if let Some(away) = away.filter(nearer) {
            first = Some((id, away));
        }
    }
    first
}

/// What a click on a part selects: the outermost model it is in, or with `alone` the part
/// itself, as Studio does with Alt held.
pub fn picked(model: &DataModel, part: InstanceId, alone: bool) -> InstanceId {
    let mut picked = part;
    let mut at = part;
    while let (false, Ok(Some(parent))) = (alone, model.parent(at)) {
        let class = model.class_name(parent);
        if class.is_ok_and(|class| &*class == "Model") {
            picked = parent;
        }
        at = parent;
    }
    picked
}

/// Where a ray goes into a box about the origin; where it comes out, if it starts inside.
fn into_box((from, way): Ray, size: [f32; 3]) -> Option<f32> {
    let (mut enters, mut leaves) = (f32::NEG_INFINITY, f32::INFINITY);
    for axis in 0..3 {
        let half = size[axis] / 2.0;
        if way[axis] == 0.0 {
            if from[axis].abs() > half {
                return None;
            }
            continue;
        }
        let [a, b] = [-half, half].map(|side| (side - from[axis]) / way[axis]);
        enters = enters.max(a.min(b));
        leaves = leaves.min(a.max(b));
    }
    // From inside a box what it holds is looked at, not the box.
    (enters <= leaves && enters > 0.0).then_some(enters)
}

fn onto_shape((from, way): Ray, size: [f32; 3], shape: Shape) -> Option<f32> {
    thread_local! {
        /// The triangles of each shape asked of so far, in a cube a stud wide.
        static MESHES: std::cell::RefCell<Vec<(Shape, Vec<[f32; 3]>)>> = const {
            std::cell::RefCell::new(Vec::new())
        };
    }
    let size = size.map(|side| side.max(1e-4));
    let small = |v: [f32; 3]| [0, 1, 2].map(|axis| v[axis] / size[axis]);
    let (from, way) = (small(from), small(way));
    MESHES.with_borrow_mut(|meshes| {
        if !meshes.iter().any(|(of, _)| *of == shape) {
            let mesh = shape_mesh(shape);
            let corners = mesh.triangles.iter().flatten();
            let corners = corners.map(|at| mesh.vertices[*at as usize].position);
            meshes.push((shape, corners.collect()));
        }
        let (_, corners) = meshes.iter().find(|(of, _)| *of == shape)?;
        corners
            .chunks_exact(3)
            .filter_map(|corner| onto_triangle((from, way), [corner[0], corner[1], corner[2]]))
            .min_by(f32::total_cmp)
    })
}

/// Möller and Trumbore's test of a ray against a triangle.
fn onto_triangle((from, way): Ray, [a, b, c]: [[f32; 3]; 3]) -> Option<f32> {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let across = cross(way, ac);
    let facing = dot(ab, across);
    if facing.abs() < 1e-12 {
        return None;
    }
    let to = sub(from, a);
    let u = dot(to, across) / facing;
    let over = cross(to, ab);
    let v = dot(way, over) / facing;
    let away = dot(ac, over) / facing;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && away > 0.0).then_some(away)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    fn part(model: &mut DataModel, parent: InstanceId, shape: u32, x: f32) -> InstanceId {
        let id = model.create("Part").unwrap();
        let at = CFrame {
            position: [x, 0.0, 0.0],
            ..CFrame::IDENTITY
        };
        model.set(id, "CFrame", Value::CFrame(at)).unwrap();
        model.set(id, "Size", Value::Vector3([4.0; 3])).unwrap();
        let shape = Value::enum_item("PartType", shape);
        model.set(id, "Shape", shape).unwrap();
        model.set_parent(id, Some(parent)).unwrap();
        id
    }

    #[test]
    fn a_click_picks_the_first_part_that_is_really_there() {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let outer = model.create("Model").unwrap();
        model.set_parent(outer, Some(workspace)).unwrap();
        let inner = model.create("Model").unwrap();
        model.set_parent(inner, Some(outer)).unwrap();
        let ball = part(&mut model, inner, 0, 0.0);
        let block = part(&mut model, workspace, 1, 10.0);
        let towards = |y: f32| ([-20.0, y, 0.0], [1.0, 0.0, 0.0]);
        let (hit, away) = part_at(&model, towards(0.0)).unwrap();
        assert_eq!(hit, ball);
        assert!((away - 18.0).abs() < 0.05, "{away}");
        // Past the ball's edge, though in its box, is the block behind.
        let past = ([-20.0, 1.8, 1.8], [1.0, 0.0, 0.0]);
        assert_eq!(part_at(&model, past).unwrap().0, block);
        assert_eq!(part_at(&model, towards(2.5)), None);
        model.set(ball, "Locked", Value::Bool(true)).unwrap();
        assert_eq!(part_at(&model, towards(0.0)).unwrap().0, block);

        assert_eq!(picked(&model, ball, false), outer);
        assert_eq!(picked(&model, ball, true), ball);
        assert_eq!(picked(&model, block, false), block);
        // A model's box is round its parts.
        part(&mut model, outer, 1, 6.0);
        let round = bounds(&model, outer).unwrap();
        assert_eq!(
            (round.at.position, round.size),
            ([3.0, 0.0, 0.0], [10.0, 4.0, 4.0])
        );
        assert_eq!(bounds(&model, workspace).unwrap().size, [14.0, 4.0, 4.0]);
    }
}
