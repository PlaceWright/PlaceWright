//! `Model:MakeJoints`: the older way to hold parts together, by the kinds of the surfaces
//! that touch.

use placewright_core::value::vector::{add, dot, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{model, DataModel, Error, InstanceId, Value};

/// How far apart two faces may be and still touch.
const REACH: f32 = 0.05;

/// The properties of a part's six surfaces, each with its axis and side.
const FACES: [(&str, usize, f32); 6] = [
    ("RightSurface", 0, 1.0),
    ("LeftSurface", 0, -1.0),
    ("TopSurface", 1, 1.0),
    ("BottomSurface", 1, -1.0),
    ("BackSurface", 2, 1.0),
    ("FrontSurface", 2, -1.0),
];

/// One face of a part, in the world.
struct Face {
    middle: [f32; 3],
    out: [f32; 3],
    /// Its two sides, each with half its length.
    sides: [([f32; 3], f32); 2],
    surface: String,
}

fn axes(frame: &CFrame) -> [[f32; 3]; 3] {
    [frame.right_vector(), frame.up_vector(), frame.back_vector()]
}

fn faces(model: &DataModel, id: InstanceId) -> Vec<Face> {
    let of = model.read(id);
    let frame = of.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
    let half = of.vector("Size").unwrap_or([0.0; 3]).map(|side| side / 2.0);
    let axes = axes(&frame);
    let face = |(name, axis, side): &(&str, usize, f32)| {
        let out = scale(axes[*axis], *side);
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
        Some(Face {
            middle: add(frame.position, scale(out, half[*axis])),
            out,
            sides: [(axes[u], half[u]), (axes[v], half[v])],
            surface: of.item_name(name)?.to_string(),
        })
    };
    FACES.iter().filter_map(face).collect()
}

/// Whether two faces lie against each other over some of their area.
fn touch(a: &Face, b: &Face) -> bool {
    let apart = sub(b.middle, a.middle);
    let against = dot(a.out, b.out) < -0.999 && dot(apart, a.out).abs() <= REACH;
    against
        && a.sides.iter().chain(&b.sides).all(|(along, _)| {
            let reach = |face: &Face| -> f32 {
                let sides = face.sides.iter();
                sides
                    .map(|(side, half)| (dot(*side, *along) * half).abs())
                    .sum()
            };
            dot(apart, *along).abs() < reach(a) + reach(b) - REACH
        })
}

/// The class of the joint two surfaces make, if they make one.
fn joint(a: &str, b: &str) -> Option<&'static str> {
    let either = |kind: &str| a == kind || b == kind;
    let grips = |kind: &str| matches!(kind, "Studs" | "Inlet" | "Universal");
    if either("SmoothNoOutlines") || either("Unjoinable") {
        None
    } else if either("Weld") {
        Some("Weld")
    } else if either("Glue") {
        Some("Glue")
    } else if either("Hinge") {
        Some("Rotate")
    } else if either("Motor") || either("SteppingMotor") {
        Some("RotateV")
    } else if grips(a) && grips(b) && (a != b || a == "Universal") {
        Some("Snap")
    } else {
        None
    }
}

fn is_joined(model: &DataModel, a: InstanceId, b: InstanceId) -> bool {
    [a, b].into_iter().any(|holder| {
        let children = model.children(holder).unwrap_or_default();
        children.into_iter().any(|child| {
            let of = model.read(child);
            let ends = [of.instance("Part0"), of.instance("Part1")];
            of.is("JointInstance") && (ends == [Some(a), Some(b)] || ends == [Some(b), Some(a)])
        })
    })
}

/// Joins each part of a model that is in `Workspace` to the parts it touches, where the
/// two surfaces are of kinds that hold.
pub(crate) fn make_joints(model: &mut DataModel, id: InstanceId) -> Result<(), Error> {
    let Some(workspace) = model.service("Workspace") else {
        return Ok(());
    };
    if model.is_descendant_of(id, workspace) != Ok(true) {
        return Ok(());
    }
    let all: Vec<(InstanceId, Vec<Face>)> = model::parts(model, workspace)
        .into_iter()
        .map(|part| (part, faces(model, part)))
        .collect();
    let mut made = Vec::new();
    for part in model::parts(model, id) {
        let own = faces(model, part);
        for (other, theirs) in &all {
            if *other == part || made.contains(&(*other, part)) || is_joined(model, part, *other) {
                continue;
            }
            let class = own.iter().find_map(|a| {
                let against = theirs.iter().filter(|b| touch(a, b));
                let mut joints = against.map(|b| joint(&a.surface, &b.surface));
                Some((joints.find_map(|class| class)?, a.middle, a.out))
            });
            let Some((class, at, out)) = class else {
                continue;
            };
            // A joint turns about the way its surface faces.
            let seat = CFrame::between_directions([0.0, 0.0, 1.0], out).with_position(at);
            let joint = model.create_unchecked(class)?;
            for (end, held, offset) in [("Part0", part, "C0"), ("Part1", *other, "C1")] {
                let frame = model.read(held).cframe("CFrame");
                let frame = frame.unwrap_or(CFrame::IDENTITY).inverse().times(&seat);
                model.set(joint, end, Value::Instance(Some(held)))?;
                model.set(joint, offset, Value::CFrame(frame))?;
            }
            model.set_parent(joint, Some(part))?;
            made.push((part, *other));
        }
    }
    Ok(())
}
