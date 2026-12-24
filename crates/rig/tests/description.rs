//! Rigs that descriptions describe: an R15 animation on a skeleton of another make, and
//! the fingers of a hand.

mod support;

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::description::{
    finger_control, retarget, set_finger_control, set_finger_tip, BODY, HAND,
};
use placewright_rig::{apply_pose, bundled, JointPose, Posed};
use support::{clip, close, Stage};

/// The R15 joints: the name in a description, the part moved, and the one it hangs from.
const JOINTS: [(&str, &str, Option<usize>); 15] = [
    ("Root", "LowerTorso", None),
    ("Waist", "UpperTorso", Some(0)),
    ("Neck", "Head", Some(1)),
    ("LeftShoulder", "LeftUpperArm", Some(1)),
    ("LeftElbow", "LeftLowerArm", Some(3)),
    ("LeftWrist", "LeftHand", Some(4)),
    ("RightShoulder", "RightUpperArm", Some(1)),
    ("RightElbow", "RightLowerArm", Some(6)),
    ("RightWrist", "RightHand", Some(7)),
    ("LeftHip", "LeftUpperLeg", Some(0)),
    ("LeftKnee", "LeftLowerLeg", Some(9)),
    ("LeftAnkle", "LeftFoot", Some(10)),
    ("RightHip", "RightUpperLeg", Some(0)),
    ("RightKnee", "RightLowerLeg", Some(12)),
    ("RightAnkle", "RightFoot", Some(13)),
];

type Pose = BTreeMap<Rc<str>, JointPose>;

fn turn(axis: [f32; 3], degrees: f64) -> CFrame {
    CFrame::from_axis_angle(axis, degrees.to_radians())
}

fn read(model: &DataModel, id: InstanceId, name: &str) -> CFrame {
    model.read(id).cframe(name).unwrap()
}

fn make(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

/// Where the default rig's joints are, as its root part sees them.
fn joint_places(stage: &Stage) -> Vec<[f32; 3]> {
    let root = stage.cframe("HumanoidRootPart");
    let joints = placewright_rig::joints::joints_under(&stage.model, stage.character);
    let place = |(_, part, _): &(&str, &str, _)| {
        let part = stage.part(part);
        let joint = joints.iter().find(|joint| joint.part1 == part).unwrap();
        let at = read(&stage.model, part, "CFrame") * joint.c1;
        root.point_to_object(at.position)
    };
    JOINTS.iter().map(place).collect()
}

/// A skeleton of bones with the default rig's proportions, whose bones have axes and
/// names of their own and do not rest in a T-pose. Returns the bones.
fn skeleton(stage: &mut Stage) -> (InstanceId, Vec<InstanceId>) {
    let mut raised = Pose::new();
    for (arm, degrees) in [("LeftUpperArm", -90.0), ("RightUpperArm", 90.0)] {
        let up = JointPose::from_cframe(&turn([0.0, 0.0, 1.0], degrees));
        raised.insert(arm.into(), up);
    }
    let mut posed = Posed::default();
    let none = BTreeMap::new();
    apply_pose(
        &mut stage.model,
        stage.character,
        &raised,
        &none,
        &mut posed,
    );
    placewright_rig::assemble(&mut stage.model);
    let places = joint_places(stage);

    let model = &mut stage.model;
    let workspace = model.service("Workspace").unwrap();
    let rig = make(model, "Model", "Other", workspace);
    let root = make(model, "Part", "HumanoidRootPart", rig);
    let away = CFrame::from_euler_yxz_radians([0.3, 1.0, 0.0]);
    model.set(root, "CFrame", Value::CFrame(away)).unwrap();
    let body = make(model, BODY, "Body", rig);
    let mut bones = Vec::new();
    let mut frames: Vec<CFrame> = Vec::new();
    for (at, (label, _, parent)) in JOINTS.iter().enumerate() {
        let spun = turn([1.0, at as f32, -2.0], 35.0 * at as f64 + 20.0);
        let frame = CFrame {
            position: places[at],
            ..spun
        };
        let to_t_pose = turn([at as f32, 1.0, 1.0], 15.0 + at as f64);
        let above = parent.map_or(CFrame::IDENTITY, |parent| frames[parent]);
        let mut holder = parent.map_or(root, |parent| bones[parent]);
        let mut own = above.inverse() * frame * to_t_pose.inverse();
        if *label == "LeftKnee" {
            // A bone between that no description names.
            let twist = make(model, "Bone", "twist", holder);
            let half = turn([0.0, 1.0, 0.0], 40.0);
            model.set(twist, "CFrame", Value::CFrame(half)).unwrap();
            own = half.inverse() * own;
            holder = twist;
        }
        let bone = make(model, "Bone", &format!("b_{at}"), holder);
        model.set(bone, "CFrame", Value::CFrame(own)).unwrap();
        let bone_ref = Value::Instance(Some(bone));
        model.set(body, label, bone_ref).unwrap();
        let adjustment = format!("{label}TposeAdjustment");
        model
            .set(body, &adjustment, Value::CFrame(to_t_pose))
            .unwrap();
        bones.push(bone);
        frames.push(frame);
    }
    (rig, bones)
}

/// Where a bone is, as the root part sees it, with every bone above it turned.
fn bone_place(model: &DataModel, bone: InstanceId) -> CFrame {
    let parent = model.parent(bone).unwrap().unwrap();
    let above = if model.is_a(parent, "Bone").unwrap() {
        bone_place(model, parent)
    } else {
        CFrame::IDENTITY
    };
    above * read(model, bone, "CFrame") * read(model, bone, "Transform")
}

#[test]
fn an_r15_animation_moves_the_limbs_of_another_skeleton_alike() {
    let mut stage = Stage::new();
    let (rig, bones) = skeleton(&mut stage);
    let mut posed = Posed::default();
    let dance = clip(bundled::DANCE);
    for time in [0.0, 0.1, 0.35, 0.6] {
        let mut pose: Pose = dance.pose_at(time).map(|(k, v)| (k.clone(), v)).collect();
        // Dances do not turn every joint far, nor move the whole body.
        let mut root = pose
            .get("LowerTorso")
            .map_or(CFrame::IDENTITY, |p| p.to_cframe());
        root = root * turn([1.0, 1.0, 0.0], 25.0);
        root.position = [0.2, -0.4, 0.3];
        pose.insert("LowerTorso".into(), JointPose::from_cframe(&root));

        stage.posed = Posed::default();
        let none = BTreeMap::new();
        let character = stage.character;
        apply_pose(&mut stage.model, character, &pose, &none, &mut stage.posed);
        placewright_rig::assemble(&mut stage.model);
        let expected = joint_places(&stage);

        let other = retarget(&stage.model, rig, pose);
        apply_pose(&mut stage.model, rig, &other, &none, &mut posed);
        for ((bone, expected), joint) in bones.iter().zip(expected).zip(JOINTS) {
            let got = bone_place(&stage.model, *bone).position;
            assert!(close(got, expected, 2e-3), "{joint:?} {got:?} {expected:?}");
        }
    }
}

#[test]
fn a_joint_the_animation_leaves_or_names_itself_is_as_it_was() {
    let mut stage = Stage::new();
    let (rig, _) = skeleton(&mut stage);
    let bent = JointPose::from_cframe(&turn([1.0, 0.0, 0.0], 30.0));
    let pose = |name: &str| Pose::from([(Rc::from(name), bent)]);

    let elbow = retarget(&stage.model, rig, pose("LeftLowerArm"));
    let named: Vec<&str> = elbow.keys().map(|name| &**name).collect();
    assert_eq!(named, ["LeftLowerArm", "b_4"]);
    // Made for this rig.
    assert_eq!(retarget(&stage.model, rig, pose("b_4")), pose("b_4"));
    // The default rig, with no description and with an empty one.
    let own = pose("LeftLowerArm");
    let character = stage.character;
    assert_eq!(retarget(&stage.model, character, own.clone()), own);
    make(&mut stage.model, BODY, "Body", character);
    assert_eq!(retarget(&stage.model, character, own.clone()), own);
}

/// A left hand in a T-pose, with an index finger of three bones along X, of 0.3, 0.2 and
/// 0.2 studs, whose axes are their own. Returns the rig, the description and the bones.
fn hand(model: &mut DataModel) -> (InstanceId, InstanceId, Vec<InstanceId>) {
    let workspace = model.create_service("Workspace").unwrap();
    let rig = make(model, "Model", "Rig", workspace);
    let root = make(model, "Part", "HumanoidRootPart", rig);
    let palm = make(model, "Bone", "Palm", root);
    let hand = make(model, HAND, "Hand", rig);
    let side = Value::enum_item("DigitsRigDescriptionSide", 1);
    model.set(hand, "Side", side).unwrap();
    let mut above = (palm, CFrame::IDENTITY);
    let mut bones = Vec::new();
    for (at, x) in [-0.5, -0.8, -1.0].into_iter().enumerate() {
        let mut frame = turn([1.0, 2.0, at as f32], 50.0);
        frame.position = [x, 0.0, 0.0];
        let bone = make(model, "Bone", &format!("f{at}"), above.0);
        let own = above.1.inverse() * frame;
        model.set(bone, "CFrame", Value::CFrame(own)).unwrap();
        let property = format!("Index{}", at + 1);
        let bone_ref = Value::Instance(Some(bone));
        model.set(hand, &property, bone_ref).unwrap();
        bones.push(bone);
        above = (bone, frame);
    }
    (rig, hand, bones)
}

/// Where the tip is from the knuckle: as far past the last joint as that is past the
/// one before it.
fn tip(model: &DataModel, bones: &[InstanceId]) -> [f32; 3] {
    let last = bone_place(model, bones[2]);
    let frame = turn([1.0, 2.0, 2.0], 50.0);
    let end = last.point_to_world(frame.vector_to_object([-0.2, 0.0, 0.0]));
    [end[0] + 0.5, end[1], end[2]]
}

#[test]
fn a_finger_curls_to_the_palm_and_points_aside() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let (rig, hand, bones) = hand(&mut model);
    assert_eq!(finger_control(&model, hand, 1), [1.0, 0.0, 0.0]);
    let mut held = |control| {
        set_finger_control(&mut model, rig, hand, 1, control);
        (finger_control(&model, hand, 1), tip(&model, &bones))
    };
    let (kept, straight) = held([4.0, 0.0, 0.0]);
    assert_eq!(kept, [1.0, 0.0, 0.0]);
    assert!(close(straight, [-0.7, 0.0, 0.0], 1e-3), "{straight:?}");

    // Half way in, the tip is half as far from the knuckle, below it.
    let (_, half) = held([0.5, 0.0, 0.0]);
    let far = half.iter().map(|n| n * n).sum::<f32>().sqrt();
    assert!((far - 0.35).abs() < 1e-3 && half[1] < -0.1, "{half:?}");
    let (_, shut) = held([0.0, 0.0, 0.0]);
    let far = shut.iter().map(|n| n * n).sum::<f32>().sqrt();
    assert!(far < 0.01, "{shut:?}");

    // At one side by 50 degrees, and a twist of a bent finger swings its tip out.
    let (_, aside) = held([1.0, 1.0, 0.0]);
    let (sin, cos) = 50.0_f32.to_radians().sin_cos();
    assert!(
        close(aside, [-0.7 * cos, 0.0, 0.7 * sin], 1e-3),
        "{aside:?}"
    );
    let (_, twisted) = held([0.5, 0.0, 1.0]);
    assert!((twisted[0] - half[0]).abs() < 1e-3 && twisted[2].abs() > 0.05);
}

#[test]
fn a_finger_reaches_for_a_point_of_the_world() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let (rig, hand, bones) = hand(&mut model);
    let root = model.find_first_child(rig, "HumanoidRootPart").unwrap();
    let root = root.unwrap();
    let palm = model.find_first_child(root, "Palm").unwrap().unwrap();
    let there = CFrame::from_euler_xyz_radians([0.4, 2.0, -1.0]);
    let there = CFrame {
        position: [5.0, 6.0, 7.0],
        ..there
    };
    for control in [[0.8, 0.3, -0.4], [0.37, -0.6, 0.2], [0.55, 0.0, 0.9]] {
        set_finger_control(&mut model, rig, hand, 1, control);
        let point = tip(&model, &bones);
        set_finger_control(&mut model, rig, hand, 1, [1.0, 0.0, 0.0]);
        // Only where the point is from the hand counts, however the rig has moved and
        // its hand turned.
        let turned = turn([3.0, 1.0, 1.0], 70.0);
        model.set(root, "CFrame", Value::CFrame(there)).unwrap();
        model.set(palm, "Transform", Value::CFrame(turned)).unwrap();
        let from_hand = [point[0] - 0.5, point[1], point[2]];
        let world = (there * turned).point_to_world(from_hand);
        set_finger_tip(&mut model, rig, hand, 1, world);
        let rest = Value::CFrame(CFrame::IDENTITY);
        model.set(palm, "Transform", rest).unwrap();
        let got = tip(&model, &bones);
        assert!(close(got, point, 5e-3), "{got:?} {point:?}");
    }
}
