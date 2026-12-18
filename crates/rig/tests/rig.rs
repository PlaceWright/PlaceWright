//! The default rig: its data, the tree it builds, and its joints.

mod support;

use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_rig::{bundled, joints, Rig};
use support::{close, Stage};

/// The documented R15 joints: name, the part it hangs from, the part it moves and
/// sits in.
const JOINTS: [(&str, &str, &str); 15] = [
    ("Root", "HumanoidRootPart", "LowerTorso"),
    ("Waist", "LowerTorso", "UpperTorso"),
    ("Neck", "UpperTorso", "Head"),
    ("LeftShoulder", "UpperTorso", "LeftUpperArm"),
    ("LeftElbow", "LeftUpperArm", "LeftLowerArm"),
    ("LeftWrist", "LeftLowerArm", "LeftHand"),
    ("RightShoulder", "UpperTorso", "RightUpperArm"),
    ("RightElbow", "RightUpperArm", "RightLowerArm"),
    ("RightWrist", "RightLowerArm", "RightHand"),
    ("LeftHip", "LowerTorso", "LeftUpperLeg"),
    ("LeftKnee", "LeftUpperLeg", "LeftLowerLeg"),
    ("LeftAnkle", "LeftLowerLeg", "LeftFoot"),
    ("RightHip", "LowerTorso", "RightUpperLeg"),
    ("RightKnee", "RightUpperLeg", "RightLowerLeg"),
    ("RightAnkle", "RightLowerLeg", "RightFoot"),
];

#[test]
fn the_default_rig_has_the_documented_parts_and_joints() {
    let rig = bundled::default_rig().unwrap();
    assert_eq!(rig.root, "HumanoidRootPart");
    assert_eq!(rig.parts.len(), 16);
    assert_eq!(rig.joints.len(), 15);
    for (name, parent, child) in JOINTS {
        let joint = rig.joint_of(child).unwrap_or_else(|| panic!("{child}"));
        assert_eq!((joint.name.as_str(), joint.parent.as_str()), (name, parent));
    }
}

#[test]
fn the_default_rig_has_the_stated_size() {
    let rig = bundled::default_rig().unwrap();
    let root = rig.part("HumanoidRootPart").unwrap();
    assert_eq!(root.size, [2.0, 2.0, 1.0]);
    assert_eq!(root.transparency, 1.0);
    // It stands on Y = 0 and is 5 studs tall.
    assert!(rig.lowest().abs() < 1e-6);
    assert!((rig.highest() - 5.0).abs() < 1e-6);
    // HipHeight is from the soles to the underside of the root part.
    let underside = root.position[1] - root.size[1] / 2.0;
    assert_eq!(rig.hip_height, 2.0);
    assert!((underside - rig.lowest() - rig.hip_height).abs() < 1e-6);
    // It is the same on both sides.
    for part in rig.parts.iter().filter(|p| p.name.starts_with("Left")) {
        let other = rig.part(&part.name.replace("Left", "Right")).unwrap();
        let [x, y, z] = part.position;
        assert_eq!(other.position, [-x, y, z], "{}", part.name);
        assert_eq!(other.size, part.size, "{}", part.name);
        assert!(x < 0.0, "the left side is -X for a rig facing -Z");
    }
}

#[test]
fn it_builds_into_a_model_scripts_can_find_their_way_in() {
    let stage = Stage::new();
    let model = &stage.model;
    assert_eq!(&*model.class_name(stage.character).unwrap(), "Model");
    assert_eq!(&*model.name(stage.character).unwrap(), "DefaultRig");

    let children = model.children(stage.character).unwrap();
    let parts: Vec<_> = children
        .iter()
        .filter(|id| model.is_a(**id, "BasePart").unwrap())
        .collect();
    assert_eq!(parts.len(), 16);

    let root = stage.part("HumanoidRootPart");
    let primary = model.get(stage.character, "PrimaryPart").unwrap();
    assert_eq!(primary, Value::Instance(Some(root)));

    let humanoid = stage.part("Humanoid");
    assert_eq!(
        model.get(humanoid, "HipHeight").unwrap(),
        Value::Number(2.0)
    );
    let r15 = model
        .class_db()
        .enum_item("HumanoidRigType", "R15")
        .unwrap();
    let rig_type = Value::enum_item("HumanoidRigType", r15.value);
    assert_eq!(model.get(humanoid, "RigType").unwrap(), rig_type);
    let animator = model.find_first_child_of_class(humanoid, "Animator");
    assert!(animator.unwrap().is_some());

    for (name, parent, child) in JOINTS {
        let inside = stage.part(child);
        let joint = model.find_first_child(inside, name).unwrap();
        let joint = joint.unwrap_or_else(|| panic!("{child} holds no {name}"));
        assert_eq!(&*model.class_name(joint).unwrap(), "Motor6D");
        let part0 = Value::Instance(Some(stage.part(parent)));
        assert_eq!(model.get(joint, "Part0").unwrap(), part0, "{name}");
        let part1 = Value::Instance(Some(inside));
        assert_eq!(model.get(joint, "Part1").unwrap(), part1, "{name}");
    }
    // The rig's own parts are not the character's body in the physics world.
    for part in parts {
        assert_eq!(model.get(*part, "CanCollide").unwrap(), Value::Bool(false));
        let massless = Value::Bool(*part != root);
        assert_eq!(model.get(*part, "Massless").unwrap(), massless);
    }
}

#[test]
fn at_rest_every_part_sits_where_the_rig_data_says() {
    let mut stage = Stage::new();
    // Knock every part off its place: the joints alone must put them back.
    for part in &stage.rig.parts[1..] {
        let id = stage.part(&part.name);
        let off = Value::CFrame(CFrame::from_position([9.0, 9.0, 9.0]));
        stage.model.set(id, "CFrame", off).unwrap();
    }
    stage.model.take_pending();
    assert_eq!(joints::assemble(&mut stage.model), 15);
    for part in &stage.rig.parts {
        let at = stage.cframe(&part.name);
        assert!(close(at.position, part.position, 1e-5), "{}", part.name);
        assert_eq!(at.rotation, CFrame::IDENTITY.rotation, "{}", part.name);
    }
    // The feet are HipHeight plus half the root's height below the root's centre.
    let root = stage.cframe("HumanoidRootPart").position[1];
    let sole = stage.cframe("LeftFoot").position[1] - 0.15;
    assert!((root - sole - (2.0 + 1.0)).abs() < 1e-5);
    // Placing is quiet, and a second pass has nothing to do.
    assert!(!stage.model.has_pending());
    assert_eq!(joints::assemble(&mut stage.model), 0);
}

#[test]
fn moving_the_root_moves_every_part_with_it() {
    let mut stage = Stage::new();
    let rest = CFrame::from_position(stage.rig.part("HumanoidRootPart").unwrap().position);
    let moved = CFrame::from_position([10.0, 7.0, -4.0]) * CFrame::from_euler_xyz([0.0, 90.0, 0.0]);
    stage.set_root(moved);
    assert_eq!(joints::assemble(&mut stage.model), 15);
    for part in &stage.rig.parts {
        let expected = moved * rest.inverse() * CFrame::from_position(part.position);
        let at = stage.cframe(&part.name);
        assert!(close(at.position, expected.position, 1e-4), "{}", part.name);
        for (row, want) in at.rotation.iter().zip(expected.rotation) {
            assert!(close(*row, want, 1e-5), "{}", part.name);
        }
    }
}

#[test]
fn a_joints_transform_turns_its_part_about_the_pivot() {
    let mut stage = Stage::new();
    let arm = stage.part("LeftUpperArm");
    let shoulder = stage.model.find_first_child(arm, "LeftShoulder").unwrap();
    // A quarter turn about X swings the arm forward, which is -Z.
    let turn = Value::CFrame(CFrame::from_euler_xyz([90.0, 0.0, 0.0]));
    stage
        .model
        .set(shoulder.unwrap(), "Transform", turn)
        .unwrap();
    joints::assemble(&mut stage.model);
    let pivot = stage.rig.joint_of("LeftUpperArm").unwrap().pivot;
    let hand_below = pivot[1] - stage.rig.part("LeftHand").unwrap().position[1];
    let hand = stage.cframe("LeftHand").position;
    assert!(
        close(hand, [pivot[0], pivot[1], -hand_below], 1e-5),
        "{hand:?}"
    );
}

#[test]
fn a_disabled_joint_holds_nothing() {
    let mut stage = Stage::new();
    let head = stage.part("Head");
    let neck = stage.model.find_first_child(head, "Neck").unwrap().unwrap();
    stage
        .model
        .set(neck, "Enabled", Value::Bool(false))
        .unwrap();
    stage.set_root(CFrame::from_position([0.0, 50.0, 0.0]));
    assert_eq!(joints::assemble(&mut stage.model), 14);
    assert_eq!(stage.cframe("Head").position, [0.0, 4.45, 0.0]);
}

#[test]
fn a_rig_that_does_not_hold_together_is_refused() {
    let read = |body: &str| Rig::parse(&format!("placewright-rig 1\nroot A\n{body}"));
    let loose = read("part A\npart B\n").unwrap_err();
    assert_eq!(loose.to_string(), "part `B` is held by no joint");
    let twice = read("part A\npart B\njoint J A B at 0 0 0\njoint K A B at 0 0 0\n");
    assert_eq!(twice.unwrap_err().to_string(), "part `B` is held twice");
    let unknown = read("part A\njoint J A C at 0 0 0\n").unwrap_err();
    assert_eq!(unknown.to_string(), "joint `J` names no part `C`");
    let bad = read("part A size 1 2\n").unwrap_err();
    assert_eq!(bad.to_string(), "line 3: a size expected");
    assert!(Rig::parse("something else").is_err());
}
