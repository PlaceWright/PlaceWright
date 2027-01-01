//! Unions, from the parts a place keeps of them to meshes. No page says what a real
//! one's file looks like byte for byte, so each here is built as the public study says.

use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::{load, make_unions, needed_by_union, needed_by_unions, Unions};
use placewright_testkit::places::classes;
use placewright_testkit::unions::{at, binary, part, union};
use rbx_dom_weak::InstanceBuilder;
use rbx_types::{BinaryString, CFrame, Content, Enum, Matrix3, Tags, Vector3};

/// Loads a place of these and makes its unions, which are the first in `Workspace`.
fn made(of: Vec<InstanceBuilder>) -> (DataModel, Vec<InstanceId>, Unions) {
    made_with(of, &|_| None)
}

fn made_with(
    of: Vec<InstanceBuilder>,
    asset: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> (DataModel, Vec<InstanceId>, Unions) {
    let place = binary(vec![InstanceBuilder::new("Workspace").with_children(of)]);
    let mut model = load(&place, &classes()).unwrap();
    let unions = make_unions(&mut model, asset);
    let workspace = model.service("Workspace").unwrap();
    let all = model.children(workspace).unwrap();
    (model, all, unions)
}

/// The space a mesh takes, and the box round it.
fn measure(bytes: &[u8]) -> (f32, [f32; 3]) {
    let mesh = placewright_mesh::read(bytes).unwrap();
    let at = |n: u32| mesh.vertices[n as usize].position;
    let sixths = mesh.triangles.iter().map(|t| {
        let [a, b, c] = t.map(at);
        a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
    });
    let (low, high) = mesh.bounds();
    (
        sixths.sum::<f32>() / 6.0,
        [0, 1, 2].map(|n| high[n] - low[n]),
    )
}

#[track_caller]
fn near(found: f32, wanted: f32) {
    assert!(
        (found - wanted).abs() < 0.01 * wanted.abs(),
        "{found} for {wanted}"
    );
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

#[test]
fn a_union_is_made_of_its_parts_and_shows_their_colours() {
    let parts = || {
        vec![
            part("Part", [4.0, 2.0, 2.0], at(1.0, 5.0, 0.0), RED),
            part("Part", [2.0, 4.0, 2.0], at(1.0, 6.0, 0.0), BLUE),
        ]
    };
    let whole = union(
        "UnionOperation",
        [4.0, 4.0, 2.0],
        at(50.0, 0.0, 0.0),
        parts(),
    );
    let large = union(
        "UnionOperation",
        [4.0, 4.0, 2.0],
        at(0.0, 9.0, 0.0),
        parts(),
    )
    .with_property("Size", Vector3::new(8.0, 8.0, 4.0));
    let (model, all, unions) = made(vec![whole, large]);
    assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
    assert_eq!(unions.meshes.len(), 1, "two alike are one mesh");
    let (name, bytes) = &unions.meshes[0];
    assert!(name.starts_with("placewright://unions/"));
    let (space, size) = measure(bytes);
    near(space, 16.0 + 8.0);
    assert_eq!(size, [4.0, 4.0, 2.0]);
    let mesh = placewright_mesh::read(bytes).unwrap();
    for color in [RED, BLUE] {
        assert!(mesh.vertices.iter().any(|v| v.color[..3] == color));
    }
    for id in all {
        let of = model.read(id);
        assert_eq!(of.content("Content").as_deref(), Some(name.as_str()));
        assert!(of.bytes("ChildData2").unwrap_or_default().is_empty());
        assert_eq!(of.whole("TriangleCount", 0), mesh.triangles.len() as i64);
    }
}

#[test]
fn a_negative_is_cut_out_by_its_class_or_by_its_tag() {
    let block = || part("Part", [4.0; 3], at(0.0, 0.0, 0.0), RED);
    let hole = part("Part", [2.0, 2.0, 9.0], at(0.0, 0.0, 0.0), BLUE);
    // A negative keeps its part in itself, about its own middle.
    let negative = union(
        "NegateOperation",
        [2.0, 2.0, 9.0],
        at(0.0, 0.0, 0.0),
        vec![hole],
    );
    let tags = Tags::from(vec!["rbxNegated".to_owned()]);
    let tagged = part("Part", [2.0, 2.0, 9.0], at(0.0, 0.0, 0.0), BLUE).with_property("Tags", tags);
    for cut in [negative, tagged] {
        let whole = union(
            "UnionOperation",
            [4.0; 3],
            at(0.0, 0.0, 0.0),
            vec![cut, block()],
        );
        let (_, _, unions) = made(vec![whole]);
        assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
        near(measure(&unions.meshes[0].1).0, 64.0 - 16.0);
    }
}

/// Negatives put together are a negative of them all.
#[test]
fn a_negative_of_negatives_cuts_as_all_of_them() {
    let slot = |x: f32| {
        let size = [1.0, 1.0, 9.0];
        let held = part("Part", size, at(0.0, 0.0, 0.0), BLUE);
        union("NegateOperation", size, at(x, 0.0, 0.0), vec![held])
    };
    let both = union(
        "NegateOperation",
        [2.0, 1.0, 9.0],
        at(0.0, 0.0, 0.0),
        vec![slot(-0.5), slot(0.5)],
    );
    let block = part("Part", [4.0; 3], at(0.0, 0.0, 0.0), RED);
    let whole = union(
        "UnionOperation",
        [4.0; 3],
        at(0.0, 0.0, 0.0),
        vec![block, both],
    );
    let (_, _, unions) = made(vec![whole]);
    assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
    near(measure(&unions.meshes[0].1).0, 64.0 - 8.0);
}

/// A negative says how its part was turned twice: in its own frame, and in that of the part
/// it holds. The part is turned once.
#[test]
fn the_part_of_a_negative_is_turned_once() {
    // An eighth of a turn, which a box stretched to its size again does not hide.
    let (c, n) = (std::f32::consts::FRAC_1_SQRT_2, 0.0);
    let askew = Matrix3::new(
        Vector3::new(c, -c, n),
        Vector3::new(c, c, n),
        Vector3::new(n, n, 1.0),
    );
    let turned = |x: f32| CFrame::new(Vector3::new(x, 0.0, 0.0), askew);
    let long = [2.0, 1.0, 4.0];
    let held = part("Part", long, turned(0.0), BLUE);
    let slot = union("NegateOperation", long, turned(0.5), vec![held]);
    let block = part("Part", [4.0, 4.0, 2.0], at(0.0, 0.0, 0.0), RED);
    let whole = union(
        "UnionOperation",
        [4.0, 4.0, 2.0],
        at(0.0, 0.0, 0.0),
        vec![block, slot],
    );
    let (_, _, unions) = made(vec![whole]);
    assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
    near(measure(&unions.meshes[0].1).0, 32.0 - 2.0 * 1.0 * 2.0);
}

/// A negative is as large as its part, and what a mesh in the part has it look as is less.
#[test]
fn a_round_negative_is_not_drawn_out_to_its_part() {
    let long = [4.0, 2.0, 2.0];
    let held = part("Part", long, at(0.0, 0.0, 0.0), BLUE)
        .with_child(InstanceBuilder::new("CylinderMesh"));
    let hole = union("NegateOperation", long, at(0.0, 0.0, 0.0), vec![held]);
    let block = part("Part", [6.0, 1.0, 6.0], at(0.0, 0.0, 0.0), RED);
    let size = [6.0, 1.0, 6.0];
    let whole = union("UnionOperation", size, at(0.0, 0.0, 0.0), vec![block, hole]);
    let (_, _, unions) = made(vec![whole]);
    assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
    let cut = 36.0 - measure(&unions.meshes[0].1).0;
    // A hole two studs wide, and not one of four by two.
    assert!((2.9..3.2).contains(&cut), "{cut}");
}

#[test]
fn unions_in_unions_stand_as_they_were_put_and_stretched() {
    let turned = Matrix3::new(
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(-1.0, 0.0, 0.0),
    );
    let inner = union(
        "UnionOperation",
        [4.0, 1.0, 1.0],
        CFrame::new(Vector3::new(0.0, 1.0, 0.0), turned),
        vec![
            part("Part", [2.0, 1.0, 1.0], at(-1.0, 0.0, 0.0), RED),
            part("WedgePart", [2.0, 1.0, 1.0], at(1.0, 0.0, 0.0), RED),
        ],
    )
    .with_property("Size", Vector3::new(4.0, 2.0, 1.0))
    .with_property("UsePartColor", true);
    let base = part("Part", [6.0, 1.0, 6.0], at(0.0, -0.5, 0.0), BLUE);
    let (_, _, unions) = made(vec![union(
        "UnionOperation",
        [6.0, 3.0, 6.0],
        at(0.0, 0.0, 0.0),
        vec![base, inner],
    )]);
    assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
    let (space, size) = measure(&unions.meshes[0].1);
    near(space, 36.0 + 4.0 + 2.0);
    assert_eq!(size, [6.0, 3.0, 6.0]);
    let mesh = placewright_mesh::read(&unions.meshes[0].1).unwrap();
    assert!(
        mesh.vertices.iter().all(|v| v.color[..3] != RED),
        "its own colour"
    );
}

#[test]
fn an_intersection_is_what_is_in_all_of_its_parts() {
    let round = |shape: u32| Enum::from_u32(shape);
    let ball = part("Part", [4.0; 3], at(0.0, 0.0, 0.0), RED).with_property("Shape", round(0));
    let block = part("Part", [4.0; 3], at(2.0, 0.0, 0.0), BLUE);
    let of = vec![ball, block];
    let half = union("IntersectOperation", [2.0, 4.0, 4.0], at(0.0, 0.0, 0.0), of);
    let (_, _, unions) = made(vec![half]);
    assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
    let half = std::f32::consts::PI * 32.0 / 3.0 / 2.0;
    let (space, _) = measure(&unions.meshes[0].1);
    assert!(space < half && space > half * 0.95, "{space} for {half}");
}

#[test]
fn an_uploaded_union_is_made_from_its_asset() {
    let data = binary(vec![part("Part", [1.0; 3], at(0.0, 0.0, 0.0), RED)]);
    let asset = binary(vec![InstanceBuilder::new("PartOperationAsset")
        .with_property("ChildData", BinaryString::from(data))]);
    let named = || {
        let content = Content::from_uri("rbxassetid://77");
        part("UnionOperation", [1.0; 3], at(0.0, 0.0, 0.0), RED).with_property("Content", content)
    };
    let (_, _, unions) = made_with(vec![named()], &|name| {
        (name == "rbxassetid://77").then(|| asset.clone())
    });
    assert!(unions.boxes.is_empty(), "{:?}", unions.boxes);
    near(measure(&unions.meshes[0].1).0, 1.0);
    let (model, all, unions) = made(vec![named()]);
    assert!(
        unions.boxes[0].1.contains("rbxassetid://77"),
        "{:?}",
        unions.boxes
    );
    assert_eq!(model.read(all[0]).content("Content"), None);
}

#[test]
fn one_that_cannot_be_made_is_left_a_box_and_told_of() {
    let block = || part("Part", [2.0; 3], at(0.0, 0.0, 0.0), RED);
    let wrong = |bytes: Vec<u8>| {
        part("UnionOperation", [1.0; 3], at(0.0, 0.0, 0.0), RED)
            .with_property("ChildData", BinaryString::from(bytes))
    };
    let mut cut_short = binary(vec![block()]);
    cut_short.truncate(60);
    // What the file says of its size is not what its parts make.
    let other = union(
        "UnionOperation",
        [7.0, 2.0, 2.0],
        at(0.0, 0.0, 0.0),
        vec![block()],
    );
    let whole = union(
        "NegateOperation",
        [3.0; 3],
        at(0.0, 0.0, 0.0),
        vec![part("Part", [3.0; 3], at(0.0, 0.0, 0.0), RED)],
    );
    let nothing = union(
        "UnionOperation",
        [2.0; 3],
        at(0.0, 0.0, 0.0),
        vec![block(), whole],
    );
    let of = vec![
        wrong(Vec::new()),
        wrong(b"CSGPHS".to_vec()),
        wrong(cut_short),
        other,
        nothing,
    ];
    let count = of.len();
    let (model, all, unions) = made(of);
    assert!(unions.meshes.is_empty());
    assert_eq!(unions.boxes.len(), count, "{:?}", unions.boxes);
    for id in all {
        assert_eq!(model.get(id, "Content").unwrap(), Value::Content(None));
    }
}

#[test]
fn what_a_union_needs_beside_it_is_told() {
    let named = |class: &str, property: &str, id: u32| {
        let content = Content::from_uri(format!("rbxassetid://{id}"));
        part(class, [1.0; 3], at(0.0, 0.0, 0.0), RED).with_property(property, content)
    };
    let outer = || {
        let inner = vec![
            named("UnionOperation", "Content", 78),
            named("MeshPart", "MeshContent", 79),
        ];
        let hole = union("NegateOperation", [1.0; 3], at(0.0, 0.0, 0.0), inner);
        union("UnionOperation", [1.0; 3], at(0.0, 0.0, 0.0), vec![hole])
    };
    let asset = binary(vec![InstanceBuilder::new("PartOperationAsset")
        .with_property("ChildData", BinaryString::from(binary(vec![outer()])))]);
    let needed = needed_by_unions(&asset);
    assert_eq!(needed.parts, ["rbxassetid://78"]);
    assert_eq!(needed.meshes, ["rbxassetid://79"]);
    // A mesh that is no part of a union is not asked for, and a file of nothing needs none.
    let loose = binary(vec![named("MeshPart", "MeshContent", 80)]);
    assert_eq!(needed_by_unions(&loose), Default::default());
    assert_eq!(needed_by_unions(b"<roblox!"), Default::default());
    // One that keeps its parts in the place.
    let place = binary(vec![
        InstanceBuilder::new("Workspace").with_children(vec![outer()])
    ]);
    let model = load(&place, &classes()).unwrap();
    let workspace = model.service("Workspace").unwrap();
    let kept = model.children(workspace).unwrap()[0];
    assert_eq!(needed_by_union(&model, kept), needed);
}

/// The boxes and, but for how finely round things are cut, the volumes are Studio's own
/// of the same parts.
#[test]
fn a_part_is_what_the_mesh_in_it_has_it_look_as() {
    use std::f32::consts::PI;
    let size = [5.0, 6.0, 8.0];
    let mesh = |class: &str, kind: u32, scale: [f32; 3], offset: [f32; 3]| {
        let [scale, offset] = [scale, offset].map(|[x, y, z]| Vector3::new(x, y, z));
        let mesh = InstanceBuilder::new(class)
            .with_property("Scale", scale)
            .with_property("Offset", offset);
        match class {
            "SpecialMesh" => mesh.with_property("MeshType", Enum::from_u32(kind)),
            _ => mesh,
        }
    };
    let (one, none) = ([1.0; 3], [0.0; 3]);
    let ball = PI / 6.0;
    let round = PI / 4.0;
    for (within, wanted, volume) in [
        (mesh("SpecialMesh", 2, one, none), size, 120.0),
        (mesh("SpecialMesh", 3, one, none), size, 240.0 * ball),
        (
            mesh("SpecialMesh", 3, [2.0, 1.0, 0.5], [1.0, 2.0, 3.0]),
            [10.0, 6.0, 4.0],
            240.0 * ball,
        ),
        (
            mesh("SpecialMesh", 4, one, none),
            [5.0, 6.0, 6.0],
            180.0 * round,
        ),
        (
            mesh("SpecialMesh", 4, [1.0, 2.0, 1.0], none),
            [5.0, 8.0, 8.0],
            320.0 * round,
        ),
        (mesh("SpecialMesh", 6, one, none), size, 240.0),
        (
            mesh("CylinderMesh", 0, one, none),
            [5.0, 6.0, 5.0],
            150.0 * round,
        ),
        (
            mesh("CylinderMesh", 0, [2.0, 0.5, 1.0], none),
            [8.0, 3.0, 8.0],
            192.0 * round,
        ),
        (
            mesh("BlockMesh", 0, [0.5, 0.5, 2.0], none),
            [2.5, 3.0, 16.0],
            120.0,
        ),
    ] {
        let of = part("Part", size, at(0.0, 0.0, 0.0), RED).with_child(within);
        let whole = union("UnionOperation", wanted, at(0.0, 0.0, 0.0), vec![of]);
        let (_, _, unions) = made(vec![whole]);
        assert_eq!(unions.boxes, []);
        let (found, sides) = measure(&unions.meshes[0].1);
        assert!((found / volume - 1.0).abs() < 0.04, "{found} for {volume}");
        assert!(
            (0..3).all(|n| (sides[n] - wanted[n]).abs() < 0.05),
            "{sides:?}"
        );
    }
    // Studio joins no head.
    let of =
        part("Part", size, at(0.0, 0.0, 0.0), RED).with_child(mesh("SpecialMesh", 0, one, none));
    let (_, _, unions) = made(vec![union(
        "UnionOperation",
        size,
        at(0.0, 0.0, 0.0),
        vec![of],
    )]);
    assert!(
        unions.boxes[0].1.contains("the type Head"),
        "{:?}",
        unions.boxes
    );
}

/// Where the ball and the upright cylinder of a wheel are: a slice of the one, and a hole
/// along X by the other, laid down.
#[test]
fn a_wheel_is_round() {
    let ball = InstanceBuilder::new("SpecialMesh").with_property("MeshType", Enum::from_u32(3));
    let tyre = part("Part", [4.0, 6.0, 6.0], at(0.0, 0.0, 0.0), BLUE).with_child(ball);
    let lying = CFrame::new(
        Vector3::new(0.0, 0.0, 0.0),
        Matrix3::new(
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(-1.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        ),
    );
    let hole = part("Part", [2.0, 5.0, 2.0], lying, RED)
        .with_child(InstanceBuilder::new("CylinderMesh"))
        .with_property("Tags", Tags::from(vec!["rbxNegate".to_owned()]));
    let size = [3.771, 6.0, 6.0];
    let wheel = union("UnionOperation", size, at(0.0, 0.0, 0.0), vec![tyre, hole]);
    let (_, _, unions) = made(vec![wheel]);
    let mesh = placewright_mesh::read(&unions.meshes[0].1).unwrap();
    // Nothing is nearer the axle than the hole, nor in the corners of the box.
    for vertex in &mesh.vertices {
        let [_, y, z] = vertex.position;
        assert!((0.9..3.01).contains(&y.hypot(z)), "{:?}", vertex.position);
    }
}
