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
