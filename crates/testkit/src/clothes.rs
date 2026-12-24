//! A body of two parts and garments to put on it, all of tubes: layered clothing whose
//! fit can be told by its width.

use std::fmt::Write;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Side, Sides};

const ROUND: usize = 16;
const LONG: usize = 8;

/// The names of the meshes, and what each is: how wide, and from which height to which.
/// The parts of the body lie about their own middles, two studs apart.
///
/// The cages pair by the height on the whole body, from 0 to 1, and by the way round.
const TUBES: [(&str, f64, [f64; 2], f64); 5] = [
    ("lower", 1.0, [-1.0, 1.0], -1.0),
    ("upper", 1.0, [-1.0, 1.0], 1.0),
    ("inner", 1.0, [-2.0, 2.0], 0.0),
    ("cloth", 1.1, [-2.0, 2.0], 0.0),
    ("outer", 1.2, [-2.0, 2.0], 0.0),
];

/// A tube along Y as a mesh file. `middle` is where its own middle is on the body.
fn tube(wide: f64, [low, high]: [f64; 2], middle: f64) -> Vec<u8> {
    let corner = |row: usize, column: usize| {
        let turn = column as f64 / ROUND as f64;
        let (sin, cos) = ((column % ROUND) as f64 / ROUND as f64 * std::f64::consts::TAU).sin_cos();
        let y = low + (high - low) * row as f64 / LONG as f64;
        let up = (y + middle + 2.0) / 4.0;
        let [x, z] = [cos * wide, -sin * wide];
        format!("[{x},{y},{z}][{cos},0,{}][{turn},{up},0]", -sin)
    };
    let mut text = format!("version 1.01\n{}\n", ROUND * LONG * 2);
    for row in 0..LONG {
        for column in 0..ROUND {
            let [a, b] = [corner(row, column), corner(row, column + 1)];
            let [c, d] = [corner(row + 1, column), corner(row + 1, column + 1)];
            write!(text, "{a}{b}{d}{a}{d}{c}").unwrap();
        }
    }
    text.into_bytes()
}

/// The meshes by name, as files.
pub fn files() -> Vec<(&'static str, Vec<u8>)> {
    let files = TUBES.iter();
    files
        .map(|(name, wide, ends, middle)| (*name, tube(*wide, *ends, *middle)))
        .collect()
}

/// A loader over a client's pack that holds the meshes.
///
/// # Panics
/// If the pack cannot be made.
pub fn wardrobe() -> Loader {
    let mut pack = PackBuilder::new();
    for (name, file) in files() {
        pack.add(name, Kind::Mesh, file);
    }
    let pack = pack.build("test", Sides::BOTH).unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.subset(Side::Client).folder());
    Loader::new(Box::new(fetch), Location::Folder("pack".to_owned()))
}

fn child(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn put(model: &mut DataModel, id: InstanceId, property: &str, value: Value) {
    model.set_unchecked(id, property, value).unwrap();
}

fn content(name: &str) -> Value {
    Value::Content(Some(name.into()))
}

fn up(y: f32) -> CFrame {
    CFrame {
        position: [0.0, y, 0.0],
        ..CFrame::IDENTITY
    }
}

/// A part that is one of the tubes, as wide as `wide` and with its middle at `y`.
fn piece(model: &mut DataModel, mesh: &str, wide: f32, y: f32, parent: InstanceId) -> InstanceId {
    let part = child(model, "MeshPart", mesh, parent);
    let tall = if mesh == "cloth" { 4.0 } else { 2.0 };
    put(model, part, "MeshContent", content(mesh));
    put(
        model,
        part,
        "Size",
        Value::Vector3([wide * 2.0, tall, wide * 2.0]),
    );
    put(model, part, "CFrame", Value::CFrame(up(y)));
    part
}

fn join(model: &mut DataModel, class: &str, one: (InstanceId, f32), two: (InstanceId, f32)) {
    let joint = child(model, class, class, one.0);
    put(model, joint, "Part0", Value::Instance(Some(one.0)));
    put(model, joint, "Part1", Value::Instance(Some(two.0)));
    put(model, joint, "C0", Value::CFrame(up(one.1)));
    put(model, joint, "C1", Value::CFrame(up(two.1)));
}

/// A model of two tubes one above the other, each with its cage and as wide as `wide`,
/// that a `Motor6D` holds together. Its parts are called as their meshes are.
///
/// # Panics
/// If the tree does not take it.
pub fn body(model: &mut DataModel, parent: InstanceId, wide: f32) -> InstanceId {
    let body = child(model, "Model", "Body", parent);
    let lower = piece(model, "lower", wide, -1.0, body);
    let upper = piece(model, "upper", wide, 1.0, body);
    for (part, mesh) in [(lower, "lower"), (upper, "upper")] {
        let target = child(model, "WrapTarget", "WrapTarget", part);
        put(model, target, "CageMeshContent", content(mesh));
    }
    join(model, "Motor6D", (lower, 1.0), (upper, -1.0));
    body
}

/// Puts a sleeve over both parts of a [`body`], made for one a stud wide, with its cloth
/// a tenth of a stud thick and its outer cage two. Returns its part and its `WrapLayer`.
///
/// # Panics
/// If the tree does not take it.
pub fn dress(model: &mut DataModel, body: InstanceId, order: i64) -> (InstanceId, InstanceId) {
    let upper = model.find_first_child(body, "upper").unwrap().unwrap();
    let accessory = child(model, "Accessory", "Sleeve", body);
    let cloth = piece(model, "cloth", 1.1, 0.0, accessory);
    put(model, cloth, "Name", Value::string("Handle"));
    let layer = child(model, "WrapLayer", "WrapLayer", cloth);
    put(model, layer, "ReferenceMeshContent", content("inner"));
    put(model, layer, "CageMeshContent", content("outer"));
    put(model, layer, "Order", Value::Int(order));
    join(model, "Weld", (upper, -1.0), (cloth, 0.0));
    (cloth, layer)
}
