//! Which part the pointer is over, what a click there selects, and the box round a thing.

use std::collections::HashMap;
use std::sync::Arc;

use placewright_core::part::PartShape;
use placewright_core::value::vector::{add, cross, direction, dot, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{shape_mesh, Fit, ModelMesh, Shape, TerrainMesh};

/// A way from a point, as long as it takes.
pub type Ray = ([f32; 3], [f32; 3]);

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

/// Where a ray first meets something in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The part, or the terrain.
    pub id: InstanceId,
    /// How many times the ray's direction away it is.
    pub away: f32,
    pub at: [f32; 3],
    /// Which way the surface there faces, of length 1.
    pub faces: [f32; 3],
}

/// The surfaces that only what draws the world knows: the meshes of parts, and the terrain's.
/// Until they have come a mesh is its box, and the terrain is not there.
#[derive(Default)]
pub struct Surfaces {
    terrain: Option<Arc<TerrainMesh>>,
    meshes: HashMap<Arc<str>, MeshSurface>,
    came: u64,
}

struct MeshSurface {
    bounds: [[f32; 3]; 2],
    triangles: Vec<[[f32; 3]; 3]>,
}

impl Surfaces {
    pub fn set_terrain(&mut self, terrain: Option<&Arc<TerrainMesh>>) {
        let of = |mesh: Option<&Arc<TerrainMesh>>| mesh.map(|mesh| (mesh.id(), mesh.revision()));
        if of(terrain) != of(self.terrain.as_ref()) {
            self.came += 1;
        }
        self.terrain = terrain.cloned();
    }

    /// Another whenever a surface came or changed.
    pub fn came(&self) -> u64 {
        self.came
    }

    /// Takes a mesh by the name the renderer has it under.
    pub fn add_mesh(&mut self, name: Arc<str>, mesh: &ModelMesh) {
        let surface = MeshSurface {
            bounds: mesh.bounds(),
            triangles: mesh.triangles(),
        };
        self.came += 1;
        self.meshes.insert(name, surface);
    }

    /// The triangles a part is drawn as, if it is drawn as a mesh that has come, and where a
    /// ray in the part's own space goes in theirs.
    fn of_part(&self, model: &DataModel, id: InstanceId, own: Ray) -> Option<(&MeshSurface, Ray)> {
        let block = placewright_scene::kept_block(model, id)?;
        let drawn = block.model?;
        let mesh = self.meshes.get(&drawn.mesh)?;
        let held = model.children(id).unwrap_or_default().into_iter();
        let within = held
            .filter(|child| model.is_a(*child, "DataModelMesh") == Ok(true))
            .find(|_| model.is_a(id, "MeshPart") != Ok(true));
        let of = |name: &str, usual: [f32; 3]| {
            let value = within.and_then(|mesh| model.read(mesh).vector(name));
            value.unwrap_or(usual)
        };
        let middle = placewright_core::made::middle_of(model.read(id));
        let offset = add(of("Offset", [0.0; 3]), middle);
        let [low, high] = mesh.bounds;
        let (stretch, middle) = match drawn.fit {
            Fit::Times => (block.size, [0.0; 3]),
            Fit::Fill => {
                let (size, scale) = (model.read(id).vector("Size")?, of("Scale", [1.0; 3]));
                let fill = |axis: usize| {
                    let wide = high[axis] - low[axis];
                    match wide > 0.0 {
                        true => size[axis] * scale[axis] / wide,
                        false => 1.0,
                    }
                };
                let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
                ([0, 1, 2].map(fill), middle)
            }
        };
        if stretch.contains(&0.0) {
            return None;
        }
        let shrink = |v: [f32; 3]| [0, 1, 2].map(|axis| v[axis] / stretch[axis]);
        let from = add(shrink(sub(own.0, offset)), middle);
        Some((mesh, (from, shrink(own.1))))
    }

    /// Where a ray meets the ground. Water is seen through.
    fn ground(&self, (from, way): Ray) -> Option<(f32, [f32; 3])> {
        let chunks = self.terrain.as_ref()?.chunks();
        let met = chunks.filter_map(|(_, chunk)| {
            let solid = &chunk.solid;
            let (low, high) = solid.bounds()?;
            let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
            // A little wider, for ground that is level.
            let size = [0, 1, 2].map(|axis| high[axis] - low[axis] + 0.01);
            let inside = (0..3).all(|axis| (from[axis] - middle[axis]).abs() <= size[axis] / 2.0);
            if !inside {
                into_box((sub(from, middle), way), size)?;
            }
            let corner = |at: u32| solid.positions.get(at as usize).copied();
            let triangles = solid.indices.chunks_exact(3);
            let triangles =
                triangles.filter_map(|at| Some([corner(at[0])?, corner(at[1])?, corner(at[2])?]));
            onto_triangles((from, way), triangles)
        });
        met.min_by(|(a, _), (b, _)| a.total_cmp(b))
    }
}

/// The first thing along a ray that `passes` does not say it goes through: a part, or the
/// terrain.
pub fn first_at(
    model: &DataModel,
    surfaces: &Surfaces,
    ray: Ray,
    passes: &dyn Fn(InstanceId) -> bool,
) -> Option<Hit> {
    let workspace = model.service("Workspace")?;
    let mut first: Option<Hit> = None;
    for id in model.under(workspace, "BasePart") {
        let Some(bounds) = part_bounds(model, id) else {
            continue;
        };
        let nearer = |away: f32| first.is_none_or(|first| away < first.away);
        let own = (
            bounds.at.point_to_object(ray.0),
            bounds.at.vector_to_object(ray.1),
        );
        let boxed = into_box(own, bounds.size);
        // A mesh in a part may be drawn larger than it, and then only its own shape tells.
        let mut held = model.children_of(id);
        let wider = held.any(|child| model.is_a(child, "DataModelMesh") == Ok(true));
        if !wider && !boxed.is_some_and(nearer) || passes(id) {
            continue;
        }
        let mesh = surfaces.of_part(model, id, own);
        let shape = match PartShape::of(model, id) {
            PartShape::Block => None,
            PartShape::Ball => Some(Shape::Ball),
            PartShape::Cylinder => Some(Shape::Cylinder),
            PartShape::Wedge => Some(Shape::Wedge),
            PartShape::CornerWedge => Some(Shape::CornerWedge),
        };
        let met = match (mesh, shape) {
            (Some((mesh, within)), _) => {
                let inner = onto_triangles(within, mesh.triangles.iter().copied());
                // Its slopes are as steep as it is stretched.
                let back = |faces: [f32; 3]| {
                    let stretch = [0, 1, 2].map(|axis| {
                        let (long, short) = (own.1[axis], within.1[axis]);
                        if short == 0.0 {
                            1.0
                        } else {
                            long / short
                        }
                    });
                    [0, 1, 2].map(|axis| faces[axis] / stretch[axis])
                };
                inner.map(|(away, faces)| (away, back(faces)))
            }
            (None, None) => boxed.map(|away| (away, side_of(own, away, bounds.size))),
            (None, Some(shape)) => onto_shape(own, bounds.size, shape),
        };
        if let Some((away, faces)) = met.filter(|(away, _)| nearer(*away)) {
            first = Some(Hit {
                id,
                away,
                at: add(ray.0, scale(ray.1, away)),
                faces: direction(bounds.at.vector_to_world(faces)).unwrap_or([0.0, 1.0, 0.0]),
            });
        }
    }
    let ground = surfaces.ground(ray);
    let ground = ground.filter(|(away, _)| first.is_none_or(|first| *away < first.away));
    let terrain = || model.under(workspace, "Terrain").first().copied();
    match ground.and_then(|ground| Some((ground, terrain()?))) {
        Some(((away, faces), id)) => Some(Hit {
            id,
            away,
            at: add(ray.0, scale(ray.1, away)),
            faces: direction(faces).unwrap_or([0.0, 1.0, 0.0]),
        }),
        None => first,
    }
}

/// The point of a ray so many studs away.
pub fn ahead((from, way): Ray, far: f32) -> [f32; 3] {
    add(from, scale(direction(way).unwrap_or([0.0; 3]), far))
}

/// The first part along a ray that can be selected by pointing at it, and how many times the
/// ray's direction away it is. A locked part is passed through, and the terrain hides what is
/// behind it.
pub fn part_at(model: &DataModel, surfaces: &Surfaces, ray: Ray) -> Option<(InstanceId, f32)> {
    let locked = |id| matches!(model.get(id, "Locked"), Ok(Value::Bool(true)));
    let first = first_at(model, surfaces, ray, &locked)?;
    let ground = model.is_a(first.id, "Terrain") == Ok(true);
    (!ground).then_some((first.id, first.away))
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

/// Where a ray goes into a box about the origin. Nowhere, if it starts inside: what a box
/// holds is then looked at, and not the box.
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
    (enters <= leaves && enters > 0.0).then_some(enters)
}

/// Which way the side of a box faces that a ray goes in by.
fn side_of((from, way): Ray, away: f32, size: [f32; 3]) -> [f32; 3] {
    let at = add(from, scale(way, away));
    let out = |axis: usize| at[axis].abs() - size[axis] / 2.0;
    let axis = (0..3).max_by(|a, b| out(*a).total_cmp(&out(*b)));
    let axis = axis.unwrap_or(1);
    let mut faces = [0.0; 3];
    faces[axis] = at[axis].signum();
    faces
}

type Triangle = [[f32; 3]; 3];

fn onto_shape((from, way): Ray, size: [f32; 3], shape: Shape) -> Option<(f32, [f32; 3])> {
    thread_local! {
        /// The triangles of each shape asked of so far, in a cube a stud wide.
        static MESHES: std::cell::RefCell<Vec<(Shape, Vec<Triangle>)>> = const {
            std::cell::RefCell::new(Vec::new())
        };
    }
    let size = size.map(|side| side.max(1e-4));
    let small = |v: [f32; 3]| [0, 1, 2].map(|axis| v[axis] / size[axis]);
    let (from, way) = (small(from), small(way));
    MESHES.with_borrow_mut(|meshes| {
        if !meshes.iter().any(|(of, _)| *of == shape) {
            let mesh = shape_mesh(shape);
            let corner = |at: &u32| mesh.vertices[*at as usize].position;
            let triangles = mesh.triangles.iter();
            let triangles = triangles.map(|[a, b, c]| [corner(a), corner(b), corner(c)]);
            meshes.push((shape, triangles.collect()));
        }
        let (_, triangles) = meshes.iter().find(|(of, _)| *of == shape)?;
        let (away, faces) = onto_triangles((from, way), triangles.iter().copied())?;
        Some((away, small(faces)))
    })
}

/// The first of some triangles along a ray, and which way it faces: towards where the ray
/// comes from.
fn onto_triangles(
    (from, way): Ray,
    triangles: impl Iterator<Item = [[f32; 3]; 3]>,
) -> Option<(f32, [f32; 3])> {
    let met = triangles.filter_map(|corners| Some((onto_triangle((from, way), corners)?, corners)));
    let (away, [a, b, c]) = met.min_by(|(a, _), (b, _)| a.total_cmp(b))?;
    let faces = cross(sub(b, a), sub(c, a));
    let towards = if dot(faces, way) > 0.0 { -1.0 } else { 1.0 };
    Some((away, scale(faces, towards)))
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
        let (hit, away) = part_at(&model, &Surfaces::default(), towards(0.0)).unwrap();
        assert_eq!(hit, ball);
        assert!((away - 18.0).abs() < 0.05, "{away}");
        // Past the ball's edge, though in its box, is the block behind.
        let past = ([-20.0, 1.8, 1.8], [1.0, 0.0, 0.0]);
        assert_eq!(
            part_at(&model, &Surfaces::default(), past).unwrap().0,
            block
        );
        assert_eq!(part_at(&model, &Surfaces::default(), towards(2.5)), None);
        model.set(ball, "Locked", Value::Bool(true)).unwrap();
        assert_eq!(
            part_at(&model, &Surfaces::default(), towards(0.0))
                .unwrap()
                .0,
            block
        );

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
