//! The default rig: its data, the tree it builds, and its joints.

mod support;

use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_rig::{bundled, joints, Rig, RigShape};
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
    assert_eq!(rig.joints.len(), 15);
    for (name, parent, child) in JOINTS {
        let joint = rig.joint_of(child).unwrap_or_else(|| panic!("{child}"));
        assert_eq!((joint.name.as_str(), joint.parent.as_str()), (name, parent));
    }
    // The body is the root and the fifteen parts; everything else is the hair.
    let (hair, body): (Vec<_>, Vec<_>) = rig.parts.iter().partition(|p| p.accessory.is_some());
    assert_eq!(body.len(), 16);
    assert_eq!(hair.len(), 4);
    for part in &hair {
        assert_eq!(part.accessory.as_deref(), Some("Hair"));
        assert_eq!(part.shape, RigShape::Head, "{} is rounded", part.name);
        assert!(rig.welds.iter().any(|weld| weld.child == part.name));
    }
    // The head is rounded, every other part of the body is bevelled, and the root is
    // a plain box nobody sees.
    for part in &body {
        let wanted = match part.name.as_str() {
            "HumanoidRootPart" => RigShape::Block,
            "Head" => RigShape::Head,
            _ => RigShape::Bevel,
        };
        assert_eq!(part.shape, wanted, "{}", part.name);
    }
    // Every image is one of ours, and the face is on the front of the head.
    assert!(rig
        .images
        .iter()
        .all(|image| image.content.starts_with("placewright://avatar/")));
    let face = rig
        .images
        .iter()
        .find(|image| image.name == "face")
        .unwrap();
    assert_eq!((face.part.as_str(), face.face.as_str()), ("Head", "Front"));
}

/// The joints of a default R15 character as measured in Studio: each joint's place
/// seen from the middle of the part it hangs from, and from the part it moves.
const MEASURED: [(&str, [f32; 3], [f32; 3]); 15] = [
    ("Root", [0.0, -1.0, 0.0], [0.0, -0.2, 0.0]),
    ("Waist", [0.0, 0.2, 0.0], [0.0, -0.849, 0.0]),
    ("Neck", [0.0, 0.849, 0.0], [0.0, -0.576, 0.0]),
    ("LeftShoulder", [-0.972, 0.598, 0.0], [0.501, 0.419, 0.0]),
    ("LeftElbow", [0.0, -0.355, 0.0], [0.0, 0.275, 0.0]),
    ("LeftWrist", [0.0, -0.532, 0.0], [0.0, 0.132, 0.0]),
    ("RightShoulder", [0.972, 0.598, 0.0], [-0.501, 0.419, 0.0]),
    ("RightElbow", [0.0, -0.355, 0.0], [0.0, 0.275, 0.0]),
    ("RightWrist", [0.0, -0.532, 0.0], [0.0, 0.132, 0.0]),
    ("LeftHip", [-0.498, -0.2, 0.0], [0.0, 0.471, 0.0]),
    ("LeftKnee", [0.0, -0.449, 0.0], [0.0, 0.413, 0.0]),
    ("LeftAnkle", [0.0, -0.596, 0.0], [0.0, 0.106, 0.0]),
    ("RightHip", [0.498, -0.2, 0.0], [0.0, 0.471, 0.0]),
    ("RightKnee", [0.0, -0.449, 0.0], [0.0, 0.413, 0.0]),
    ("RightAnkle", [0.0, -0.596, 0.0], [0.0, 0.106, 0.0]),
];

#[test]
fn the_default_rigs_joints_are_where_a_standard_r15_has_them() {
    let rig = bundled::default_rig().unwrap();
    for (name, c0, c1) in MEASURED {
        let joint = rig.joints.iter().find(|joint| joint.name == name).unwrap();
        assert!(close(rig.c0(joint).position, c0, 1e-4), "{name} C0");
        assert!(close(rig.c1(joint).position, c1, 1e-4), "{name} C1");
    }
}

#[test]
fn the_default_rig_has_the_stated_size() {
    let rig = bundled::default_rig().unwrap();
    let root = rig.part("HumanoidRootPart").unwrap();
    assert_eq!(root.size, [2.0, 2.0, 1.0]);
    assert_eq!(root.transparency, 1.0);
    // It stands on Y = 0, and its head reaches 5.456 and its hair 5.66.
    assert!(rig.lowest().abs() < 1e-6);
    let head = rig.part("Head").unwrap();
    assert!((head.position[1] + head.size[1] / 2.0 - 5.456).abs() < 1e-5);
    assert!((rig.highest() - 5.66).abs() < 1e-5);
    // HipHeight is from the soles to the underside of the root part.
    let underside = root.position[1] - root.size[1] / 2.0;
    assert_eq!(rig.hip_height, 2.191);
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
        Value::Number(f64::from(2.191f32))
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
    // The rig's own parts are not the character's body in the physics world, and
    // all are smooth plastic.
    let smooth = model.class_db().enum_item("Material", "SmoothPlastic");
    let smooth = Value::enum_item("Material", smooth.unwrap().value);
    for part in parts {
        assert_eq!(model.get(*part, "CanCollide").unwrap(), Value::Bool(false));
        let massless = Value::Bool(*part != root);
        assert_eq!(model.get(*part, "Massless").unwrap(), massless);
        assert_eq!(model.get(*part, "Material").unwrap(), smooth);
    }
}

#[test]
fn the_head_is_rounded_and_wears_a_face_and_hair() {
    let stage = Stage::new();
    let model = &stage.model;
    let head = stage.part("Head");
    // A `SpecialMesh` of type `Head` is what rounds a part.
    let mesh = model.find_first_child_of_class(head, "SpecialMesh");
    let mesh = mesh.unwrap().expect("the head holds a mesh");
    let head_type = model.class_db().enum_item("MeshType", "Head").unwrap();
    assert_eq!(
        model.get(mesh, "MeshType").unwrap(),
        Value::enum_item("MeshType", head_type.value)
    );
    // A `SpecialMesh` of type `Torso` is what bevels one.
    let chest = stage.part("UpperTorso");
    let mesh = model.find_first_child_of_class(chest, "SpecialMesh");
    let torso_type = model.class_db().enum_item("MeshType", "Torso").unwrap();
    assert_eq!(
        model.get(mesh.unwrap().unwrap(), "MeshType").unwrap(),
        Value::enum_item("MeshType", torso_type.value)
    );
    let root = stage.part("HumanoidRootPart");
    let none = model.find_first_child_of_class(root, "SpecialMesh");
    assert!(none.unwrap().is_none());

    // The face is a `Decal` named `face` on the front.
    let face = model.find_first_child(head, "face").unwrap().unwrap();
    assert_eq!(&*model.class_name(face).unwrap(), "Decal");
    let front = model.class_db().enum_item("NormalId", "Front").unwrap();
    assert_eq!(
        model.get(face, "Face").unwrap(),
        Value::enum_item("NormalId", front.value)
    );
    assert_eq!(
        model.get(face, "TextureContent").unwrap(),
        Value::Content(Some("placewright://avatar/face".into()))
    );

    // The hair is an `Accessory` whose `Handle` is welded to the head.
    let hair = model.find_first_child(stage.character, "Hair").unwrap();
    let hair = hair.expect("the character has hair");
    assert_eq!(&*model.class_name(hair).unwrap(), "Accessory");
    let handle = model.find_first_child(hair, "Handle").unwrap().unwrap();
    let weld = model.find_first_child(handle, "AccessoryWeld").unwrap();
    let weld = weld.expect("the handle holds its weld");
    assert_eq!(&*model.class_name(weld).unwrap(), "Weld");
    assert_eq!(
        model.get(weld, "Part0").unwrap(),
        Value::Instance(Some(head))
    );
    assert_eq!(
        model.get(weld, "Part1").unwrap(),
        Value::Instance(Some(handle))
    );
    assert_eq!(model.children(hair).unwrap().len(), 4);
}

#[test]
fn the_hair_follows_the_head_and_no_animation_moves_it() {
    let mut stage = Stage::new();
    let rest = |stage: &Stage, name: &str| {
        let part = stage.rig.part(name).unwrap().position;
        let head = stage.rig.part("Head").unwrap().position;
        [part[0] - head[0], part[1] - head[1], part[2] - head[2]]
    };
    // Nod the head a quarter turn forward: the hair goes round with it.
    let head = stage.part("Head");
    let neck = stage.model.find_first_child(head, "Neck").unwrap().unwrap();
    let turn = CFrame::from_euler_xyz([90.0, 0.0, 0.0]);
    stage
        .model
        .set(neck, "Transform", Value::CFrame(turn))
        .unwrap();
    joints::assemble(&mut stage.model);
    let head_at = stage.cframe("Head");
    for name in ["Handle", "HairTop", "HairBack", "HairFringe"] {
        let wanted = head_at * CFrame::from_position(rest(&stage, name));
        let at = stage.cframe(name);
        assert!(close(at.position, wanted.position, 1e-4), "{name}");
        assert!(close(at.rotation[1], head_at.rotation[1], 1e-5), "{name}");
    }
    // A weld is no joint to pose: only the fifteen joints are.
    assert_eq!(
        joints::joints_under(&stage.model, stage.character).len(),
        15
    );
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
    assert_eq!(
        joints::assemble(&mut stage.model),
        stage.rig.parts.len() - 1
    );
    for part in &stage.rig.parts {
        let at = stage.cframe(&part.name);
        assert!(close(at.position, part.position, 1e-5), "{}", part.name);
        assert_eq!(at.rotation, CFrame::IDENTITY.rotation, "{}", part.name);
    }
    // The feet are HipHeight plus half the root's height below the root's centre.
    let root = stage.cframe("HumanoidRootPart").position[1];
    let sole = stage.cframe("LeftFoot").position[1] - 0.156;
    assert!((root - sole - (2.191 + 1.0)).abs() < 1e-5);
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
    assert_eq!(
        joints::assemble(&mut stage.model),
        stage.rig.parts.len() - 1
    );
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
    let rest = stage.rig.part("LeftHand").unwrap().position;
    let hand_below = pivot[1] - rest[1];
    let hand = stage.cframe("LeftHand").position;
    assert!(
        close(hand, [rest[0], pivot[1], -hand_below], 1e-5),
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
    // Neither the head nor the hair welded to it is placed.
    assert_eq!(joints::assemble(&mut stage.model), 14);
    assert_eq!(stage.cframe("Head").position, [0.0, 4.865, 0.0]);
    assert_eq!(
        stage.cframe("Handle").position,
        stage.rig.part("Handle").unwrap().position
    );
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

    let loose_weld = read("part A\npart B\npart C\nweld W C B\n").unwrap_err();
    assert_eq!(
        loose_weld.to_string(),
        "weld `W` comes before the joint that holds `C`"
    );
    let shape = read("part A shape ball\n").unwrap_err();
    assert_eq!(shape.to_string(), "line 3: unknown shape `ball`");
    let face = read("part A\nimage I A Side placewright://x\n").unwrap_err();
    assert_eq!(face.to_string(), "line 4: unknown face `Side`");
    let nowhere = read("part A\nimage I B Front placewright://x\n").unwrap_err();
    assert_eq!(nowhere.to_string(), "image `I` names no part `B`");

    let held =
        read("part A\npart B shape head in Hat\nweld W A B\nimage I B Top placewright://x\n");
    let held = held.unwrap();
    assert_eq!(held.parts[1].shape, RigShape::Head);
    assert_eq!(held.parts[1].accessory.as_deref(), Some("Hat"));
    assert_eq!((held.welds.len(), held.images.len()), (1, 1));
}
