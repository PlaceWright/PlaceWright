//! What the constraints that show are drawn as, in the constraints place.

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::Shape;
use placewright_testkit::places::{self, constraints_station};

/// How many more blocks the station takes with a constraint shown than hidden.
fn drawn(number: usize, name: &str) -> usize {
    let (mut model, station) = constraints_station(number);
    let id = model.find_first_child(station, name).unwrap().unwrap();
    let shown = placewright_scene::blocks(&model).len();
    model.set(id, "Visible", Value::Bool(false)).unwrap();
    shown - placewright_scene::blocks(&model).len()
}

#[test]
fn a_taut_rope_is_one_bar_and_a_slack_one_hangs() {
    assert_eq!(drawn(11, "Swing"), 1);
    assert_eq!(drawn(11, "Drop"), 12);
}

#[test]
fn joints_and_springs_are_drawn_where_they_show() {
    assert_eq!(drawn(14, "Swing"), 1);
    assert_eq!(drawn(2, "Cone"), 1);
    assert_eq!(drawn(4, "Hinge"), 1);
    // Its block and the axis it turns about: it has not slid yet, so there is no bar.
    assert_eq!(drawn(9, "Cross"), 2);
    // Eight turns of twelve pieces, and the two ends.
    assert_eq!(drawn(10, "Free"), 98);
}

#[test]
fn a_rod_runs_from_end_to_end_in_its_colour() {
    let (model, station) = constraints_station(14);
    let rod = model.find_first_child(station, "Swing").unwrap().unwrap();
    let blocks = placewright_scene::blocks(&model);
    let bar = blocks
        .iter()
        .find(|block| block.shape == Shape::Cylinder && (block.size[0] - 10.0).abs() < 1e-3)
        .expect("the rod");
    assert!((bar.size[1] - 0.3).abs() < 1e-6);
    let color = placewright_classdata::brick_rgb(&model.get(rod, "Color").unwrap()).unwrap();
    assert_eq!([bar.color.r, bar.color.g, bar.color.b], color);
}

#[test]
fn a_constraint_that_is_off_is_not_drawn() {
    let (mut model, station) = constraints_station(14);
    let rod = model.find_first_child(station, "Swing").unwrap().unwrap();
    let with = placewright_scene::blocks(&model).len();
    model.set(rod, "Enabled", Value::Bool(false)).unwrap();
    assert_eq!(placewright_scene::blocks(&model).len(), with - 1);
}

/// A part at the origin turned a quarter about Y, so its X axis is the world's -Z, with an
/// attachment, and another attachment in a part ten studs up.
fn mover(class: &str) -> (DataModel, InstanceId) {
    let mut model = DataModel::new(places::classes());
    let workspace = model.create_service("Workspace").unwrap();
    let mut add = |class: &str, parent, at: CFrame| {
        let id = model.create(class).unwrap();
        model.set(id, "CFrame", Value::CFrame(at)).unwrap();
        model.set_parent(id, Some(parent)).unwrap();
        id
    };
    let quarter = std::f64::consts::FRAC_PI_2;
    let turned = CFrame::from_axis_angle([0.0, 1.0, 0.0], quarter);
    let first = add("Part", workspace, turned);
    let second = add("Part", workspace, CFrame::from_position([0.0, 10.0, 0.0]));
    let ends = [first, second].map(|part| add("Attachment", part, CFrame::IDENTITY));
    let id = model.create(class).unwrap();
    model.set(id, "Visible", Value::Bool(true)).unwrap();
    for (name, end) in ["Attachment0", "Attachment1"].into_iter().zip(ends) {
        model.set(id, name, Value::Instance(Some(end))).unwrap();
    }
    model.set_parent(id, Some(workspace)).unwrap();
    (model, id)
}

/// How far what a mover is drawn as reaches along each of the world's axes, by the middles
/// of its pieces.
fn reach(model: &DataModel) -> [[f32; 2]; 3] {
    let blocks = placewright_scene::blocks(model);
    let middles = blocks[2..].iter().map(|block| block.transform.position);
    let middles: Vec<[f32; 3]> = middles.collect();
    assert!(!middles.is_empty(), "it is not drawn");
    [0, 1, 2].map(|axis| {
        let along = middles.iter().map(|at| at[axis]);
        let least = along.clone().fold(f32::INFINITY, f32::min);
        [least, along.fold(f32::NEG_INFINITY, f32::max)]
    })
}

#[test]
fn what_pushes_is_an_arrow_the_way_it_pushes() {
    for (class, name) in [
        ("VectorForce", "Force"),
        ("LinearVelocity", "VectorVelocity"),
    ] {
        let (mut model, id) = mover(class);
        if class == "LinearVelocity" {
            let any_way = Value::enum_item("VelocityConstraintMode", 2);
            model.set(id, "VelocityConstraintMode", any_way).unwrap();
        }
        model
            .set(id, name, Value::Vector3([50.0, 0.0, 0.0]))
            .unwrap();
        let of = |number| Value::enum_item("ActuatorRelativeTo", number);
        model.set(id, "RelativeTo", of(0)).unwrap();
        let [x, _, z] = reach(&model);
        assert!(
            z[0] < -2.0 && z[1] < 0.0 && x[1] < 0.1,
            "{class} {x:?} {z:?}"
        );
        model.set(id, "RelativeTo", of(2)).unwrap();
        let [x, _, z] = reach(&model);
        assert!(
            x[1] > 2.0 && x[0] > 0.0 && z[0] > -0.1,
            "{class} {x:?} {z:?}"
        );
        model.set(id, name, Value::Vector3([0.0; 3])).unwrap();
        assert_eq!(placewright_scene::blocks(&model).len(), 2, "no way to go");
    }
}

#[test]
fn what_turns_is_an_arrow_with_another_bent_round_it() {
    for (class, name) in [("Torque", "Torque"), ("AngularVelocity", "AngularVelocity")] {
        let (mut model, id) = mover(class);
        let world = Value::enum_item("ActuatorRelativeTo", 2);
        model.set(id, "RelativeTo", world).unwrap();
        model
            .set(id, name, Value::Vector3([0.0, 9.0, 0.0]))
            .unwrap();
        let [x, y, z] = reach(&model);
        assert!(y[1] > 1.0, "{class} {y:?}");
        for round in [x, z] {
            assert!(round[0] < -0.9 && round[1] > 0.9, "{class} {round:?}");
        }
    }
}

#[test]
fn what_joins_reaches_from_end_to_end() {
    let (model, _) = mover("RigidConstraint");
    let blocks = placewright_scene::blocks(&model);
    assert_eq!(blocks.len(), 3);
    assert!((blocks[2].size[0] - 10.0).abs() < 1e-3);

    let (mut model, id) = mover("LineForce");
    model.set(id, "Magnitude", Value::Number(5.0)).unwrap();
    let one = placewright_scene::blocks(&model).len();
    assert_eq!(reach(&model)[1][0], 3.55, "its head is on the first half");
    let reaction = Value::Bool(true);
    model.set(id, "ReactionForceEnabled", reaction).unwrap();
    assert!(placewright_scene::blocks(&model).len() > one);

    let (mut model, id) = mover("AlignPosition");
    let two = Value::enum_item("PositionAlignmentMode", 1);
    model.set(id, "Mode", two).unwrap();
    assert!(reach(&model)[1][1] > 9.5);
    let one = Value::enum_item("PositionAlignmentMode", 0);
    model.set(id, "Mode", one).unwrap();
    model
        .set(id, "Position", Value::Vector3([0.0, 0.0, 8.0]))
        .unwrap();
    // With one attachment it needs no second.
    model.set(id, "Attachment1", Value::Instance(None)).unwrap();
    assert!(reach(&model)[2][1] > 7.5);
}

#[test]
fn a_plane_lies_across_its_first_axis_and_an_orientation_shows_where_it_is_to_point() {
    let (model, _) = mover("PlaneConstraint");
    let blocks = placewright_scene::blocks(&model);
    let plane = &blocks[2];
    assert_eq!(plane.size, [0.05, 3.0, 3.0]);
    let normal = plane.transform.rotation.map(|row| row[0]);
    assert!((normal[2] + 1.0).abs() < 1e-5, "{normal:?}");

    let (mut model, id) = mover("AlignOrientation");
    let look_at = Value::enum_item("AlignType", 4);
    model.set(id, "AlignType", look_at).unwrap();
    let up = Value::Vector3([0.0, 100.0, 0.0]);
    model.set(id, "LookAtPosition", up).unwrap();
    assert!(reach(&model)[1][1] > 2.0);
}
