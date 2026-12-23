//! The shapes drawn as meshes that no file holds: a truss, the ramps of a `SpecialMesh`,
//! and the parts' own shapes where images lie over them that only a mesh can show.
//!
//! Each is named by what it is made from, so that a picture names it as it names any
//! mesh, and the [feed](crate::images::ImageFeed) makes it where it would load another.

use std::rc::Rc;

use placewright_mesh::{Mesh, Vertex};
use placewright_render::{shape_mesh, Shape};

/// What the name of a mesh made here begins with. No asset's does.
const PREFIX: &str = "made:";

/// The shapes that fill a part's box, by the name after the prefix.
const SHAPES: [(&str, Shape); 7] = [
    ("block", Shape::Block),
    ("ball", Shape::Ball),
    ("cylinder", Shape::Cylinder),
    ("wedge", Shape::Wedge),
    ("corner-wedge", Shape::CornerWedge),
    ("head", Shape::Head),
    // Its edges are too fine to tell under an image.
    ("bevelled", Shape::Bevelled),
];

/// What a truss has between its posts, as the `Style` enum numbers them.
const ALTERNATING: u32 = 0;
const BRIDGE: u32 = 1;

/// The name of the mesh of a shape that fills its box.
pub(crate) fn of_shape(shape: Shape) -> Rc<str> {
    let name = SHAPES.iter().find(|(_, known)| *known == shape);
    let name = name.map_or("block", |(name, _)| name);
    format!("{PREFIX}{name}").into()
}

/// The name of the mesh a `SpecialMesh` of one of the older `MeshType`s draws.
pub(crate) fn of_ramp(mesh_type: &str) -> Option<Rc<str>> {
    let name = match mesh_type {
        "Prism" => "prism",
        "Pyramid" => "pyramid",
        "ParallelRamp" => "parallel-ramp",
        "RightAngleRamp" => "wedge",
        _ => return None,
    };
    Some(format!("{PREFIX}{name}").into())
}

/// The name of the mesh of a truss as large as `size` with the supports of `style`.
pub(crate) fn of_truss(size: [f32; 3], style: u32) -> Rc<str> {
    let [x, y, z] = size.map(|side| (side * 100.0).round() / 100.0);
    format!("{PREFIX}truss:{style}:{x}:{y}:{z}").into()
}

/// The mesh a name stands for, or `None` if it names none made here.
pub(crate) fn mesh(name: &str) -> Option<Mesh> {
    let name = name.strip_prefix(PREFIX)?;
    if let Some((_, shape)) = SHAPES.iter().find(|(known, _)| *known == name) {
        return Some(shape_mesh(*shape));
    }
    match name {
        "prism" => return Some(prism(0.0)),
        "pyramid" => return Some(pyramid()),
        "parallel-ramp" => return Some(parallel_ramp()),
        _ => {}
    }
    let mut numbers = name.strip_prefix("truss:")?.split(':');
    let style = numbers.next()?.parse().ok()?;
    let mut side = || numbers.next()?.parse::<f32>().ok();
    truss([side()?, side()?, side()?], style)
}

/// A mesh put together of flat faces.
#[derive(Default)]
struct Faces(Mesh);

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let long = dot(a, a).sqrt().max(f32::MIN_POSITIVE);
    a.map(|n| n / long)
}

impl Faces {
    /// Adds a flat face, its corners in order round it, turned away from `inside`.
    fn face(&mut self, corners: &[[f32; 3]], inside: [f32; 3]) {
        let normal = unit(cross(
            sub(corners[1], corners[0]),
            sub(corners[2], corners[0]),
        ));
        let turned = dot(normal, sub(corners[0], inside)) < 0.0;
        let normal = if turned { normal.map(|n| -n) } else { normal };
        let first = self.0.vertices.len() as u32;
        self.0.vertices.extend(corners.iter().map(|at| Vertex {
            position: *at,
            normal,
            uv: [0.0; 2],
            color: [255; 4],
        }));
        for i in 1..corners.len() as u32 - 1 {
            let (a, b) = if turned { (i + 1, i) } else { (i, i + 1) };
            self.0.triangles.push([first, first + a, first + b]);
        }
    }

    /// Adds a solid whose bottom and top have as many corners, in the same order.
    fn between(&mut self, bottom: &[[f32; 3]], top: &[[f32; 3]]) {
        let all = bottom.iter().chain(top);
        let count = (bottom.len() + top.len()) as f32;
        let sum = all.fold([0.0; 3], |sum, at| {
            [sum[0] + at[0], sum[1] + at[1], sum[2] + at[2]]
        });
        let middle = sum.map(|n| n / count);
        self.face(bottom, middle);
        self.face(top, middle);
        for i in 0..bottom.len() {
            let next = (i + 1) % bottom.len();
            self.face(&[bottom[i], bottom[next], top[next], top[i]], middle);
        }
    }

    /// Adds a square bar from one point to another, `thick` studs wide each way, one of
    /// its ways as near `up` as it can be.
    fn bar(&mut self, from: [f32; 3], to: [f32; 3], thick: f32, up: [f32; 3]) {
        let along = unit(sub(to, from));
        let across = unit(cross(along, up));
        let other = cross(across, along);
        let end = |at: [f32; 3]| {
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| {
                [0, 1, 2].map(|i| at[i] + 0.5 * thick * (a * across[i] + b * other[i]))
            })
        };
        self.between(&end(from), &end(to));
    }
}

const H: f32 = 0.5;

/// A roof: a ridge along X over the middle of the box's bottom, or as far to the back as
/// `lean` says.
fn prism(lean: f32) -> Mesh {
    let mut faces = Faces::default();
    let side = |x: f32| [[x, -H, -H], [x, H, lean], [x, -H, H]];
    faces.between(&side(-H), &side(H));
    faces.0
}

fn pyramid() -> Mesh {
    let mut faces = Faces::default();
    let floor = [[-H, -H, -H], [H, -H, -H], [H, -H, H], [-H, -H, H]];
    faces.face(&floor, [0.0; 3]);
    for i in 0..4 {
        let side = [floor[i], floor[(i + 1) % 4], [0.0, H, 0.0]];
        faces.face(&side, [0.0, -0.25, 0.0]);
    }
    faces.0
}

/// A box whose top is half its depth further back than its bottom.
fn parallel_ramp() -> Mesh {
    let mut faces = Faces::default();
    let side = |x: f32| [[x, -H, -H], [x, -H, 0.0], [x, H, H], [x, H, 0.0]];
    faces.between(&side(-H), &side(H));
    faces.0
}

/// How long one section of a truss is, in studs, and how thick its posts, the rungs
/// between its sections and its supports are.
const SECTION: f32 = 2.0;
const POST: f32 = 0.3;
const RUNG: f32 = 0.22;
const SUPPORT: f32 = 0.16;
/// The most sections one is drawn with: Studio lets none be longer.
const MOST_SECTIONS: usize = 256;

/// A truss: a post along each long edge of its box, rungs round it between its sections,
/// and its supports slanting across each section.
fn truss(size: [f32; 3], style: u32) -> Option<Mesh> {
    if !size.iter().all(|side| side.is_finite() && *side > 0.0) {
        return None;
    }
    // It runs along its longest side, upright if it can.
    let long = [1, 0, 2]
        .into_iter()
        .reduce(|best, axis| if size[axis] > size[best] { axis } else { best })?;
    let (a, b) = ((long + 1) % 3, (long + 2) % 3);
    let sections = ((size[long] / SECTION).round() as usize).clamp(1, MOST_SECTIONS);
    let thin = size[a].min(size[b]) / SECTION;
    let (post, rung, support) = (POST * thin, RUNG * thin, SUPPORT * thin);
    let at = |u: f32, v: f32, along: f32| {
        let mut out = [0.0; 3];
        out[a] = u * (size[a] - post) / 2.0;
        out[b] = v * (size[b] - post) / 2.0;
        out[long] = along;
        out
    };
    let axis = |of: usize| [0, 1, 2].map(|i| if i == of { 1.0 } else { 0.0 });
    let end = size[long] / 2.0;
    let mut faces = Faces::default();
    let round = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    for (u, v) in round {
        faces.bar(at(u, v, -end), at(u, v, end), post, axis(a));
    }
    let step = size[long] / sections as f32;
    for section in 0..=sections {
        let along = (section as f32 * step - end).clamp(rung / 2.0 - end, end - rung / 2.0);
        for i in 0..4 {
            let ((u, v), (s, t)) = (round[i], round[(i + 1) % 4]);
            faces.bar(at(u, v, along), at(s, t, along), rung, axis(long));
        }
    }
    for section in 0..sections {
        // Drawn in a little, so that its corners stay inside the box.
        let (from, step) = (section as f32 * step - end + support, step - 2.0 * support);
        let flipped = match style {
            ALTERNATING => section % 2 == 1,
            // A bridge's lean towards its middle.
            BRIDGE => 2 * section >= sections,
            _ => break,
        };
        let (low, high) = if flipped {
            (from + step, from)
        } else {
            (from, from + step)
        };
        let sides = if style == BRIDGE {
            &[1, 3][..]
        } else {
            &[0, 1, 2, 3]
        };
        for i in sides {
            let ((u, v), (s, t)) = (round[*i], round[(i + 1) % 4]);
            faces.bar(at(u, v, low), at(s, t, high), support, axis(long));
        }
    }
    Some(faces.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The volume a mesh wound outwards holds, from its triangles.
    fn volume(mesh: &Mesh) -> f32 {
        let each = mesh.triangles.iter().map(|corners| {
            let [a, b, c] = corners.map(|i| mesh.vertices[i as usize].position);
            dot(a, cross(b, c)) / 6.0
        });
        each.sum()
    }

    #[test]
    fn each_name_makes_a_mesh_that_fills_its_box() {
        for (shape, share) in [
            ("block", 1.0),
            ("wedge", 0.5),
            ("corner-wedge", 1.0 / 3.0),
            ("prism", 0.5),
            ("pyramid", 1.0 / 3.0),
            ("parallel-ramp", 0.5),
        ] {
            let made = mesh(&format!("made:{shape}")).unwrap();
            assert_eq!(made.bounds(), ([-0.5; 3], [0.5; 3]), "{shape}");
            assert!((volume(&made) - share).abs() < 1e-4, "{shape}");
        }
        assert_eq!(mesh("rbxassetid://1"), None);
        assert_eq!(mesh("made:nothing"), None);
        assert_eq!(mesh("made:truss:0:2:x:2"), None);
    }

    #[test]
    fn a_truss_fills_its_box_and_each_style_has_its_supports() {
        let of = |style: u32| {
            let made = mesh(&of_truss([2.0, 8.0, 2.0], style)).unwrap();
            let (low, high) = made.bounds();
            for axis in 0..3 {
                let half = [1.0, 4.0, 1.0][axis];
                assert!((low[axis] + half).abs() < 1e-4, "{style} {low:?}");
                assert!((high[axis] - half).abs() < 1e-4, "{style} {high:?}");
            }
            // Every bar has twelve triangles.
            made.triangles.len() / 12
        };
        // Four posts, and four rungs at each end of the four sections.
        let bare = 4 + 5 * 4;
        assert_eq!(of(2), bare);
        assert_eq!(of(0), bare + 4 * 4);
        assert_eq!(of(1), bare + 4 * 2);
    }

    #[test]
    fn a_truss_runs_along_its_longest_side() {
        let made = mesh(&of_truss([12.0, 2.0, 2.0], 2)).unwrap();
        assert_eq!(made.triangles.len() / 12, 4 + 7 * 4);
    }
}
