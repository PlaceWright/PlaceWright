//! `IKControl`s on the default rig. The numbers marked as Studio's are what Roblox Studio
//! gave for the same rig, target and control.

use placewright_core::value::vector::{dot, length, sub};
use placewright_core::value::CFrame;
use placewright_core::{humanoid, InstanceId, Value};
use placewright_rig::ik::{chain, Controls};
use placewright_rig::{assemble, bundled, Rig};

use crate::support::{child, close, Stage};

const ARM: [&str; 2] = ["LeftUpperArm", "LeftHand"];
const LEG: [&str; 2] = ["LeftUpperLeg", "LeftFoot"];

struct Posing {
    stage: Stage,
    controls: Controls,
}

fn at(x: f32, y: f32, z: f32) -> CFrame {
    CFrame::from_position([x, y, z])
}

fn degrees(x: f64, y: f64, z: f64) -> CFrame {
    CFrame::from_euler_xyz_radians([x, y, z].map(f64::to_radians))
}

/// The target most of Studio's numbers are for.
fn reach() -> CFrame {
    at(-1.2, 3.6, -1.2) * CFrame::from_euler_xyz_radians([0.3, 0.4, 0.2])
}

impl Posing {
    fn new() -> Posing {
        Posing::of(bundled::default_rig().unwrap())
    }

    fn of(rig: Rig) -> Posing {
        Posing {
            stage: Stage::of(rig),
            controls: Controls::default(),
        }
    }

    fn set(&mut self, id: InstanceId, name: &str, value: Value) {
        self.stage.model.set(id, name, value).unwrap();
    }

    fn mark(&mut self, name: &str, place: CFrame) -> InstanceId {
        let workspace = self.stage.model.service("Workspace").unwrap();
        let part = child(&mut self.stage.model, "Part", name, workspace);
        self.set(part, "Anchored", Value::Bool(true));
        self.set(part, "CFrame", Value::CFrame(place));
        part
    }

    /// The default rig as a player's character is, whose joints are marked.
    fn own() -> Posing {
        let mut posing = Posing::new();
        let rig = bundled::default_rig().unwrap();
        for part in rig.parts.iter().filter(|part| part.name != rig.root) {
            let limb = posing.stage.part(&part.name);
            let joint = posing
                .stage
                .model
                .find_first_child_of_class(limb, "Motor6D");
            let (model, mark) = (&mut posing.stage.model, humanoid::LIMITED_JOINT);
            let joint = joint.unwrap().unwrap();
            model.set_unchecked(joint, mark, Value::Bool(true)).unwrap();
        }
        posing
    }

    /// Poses the joint that moves a part, as an animation would.
    fn turn(&mut self, part: &str, turned: CFrame) {
        let part = self.stage.part(part);
        let joint = self.stage.model.find_first_child_of_class(part, "Motor6D");
        self.set(joint.unwrap().unwrap(), "Transform", Value::CFrame(turned));
    }

    fn humanoid(&self) -> InstanceId {
        self.stage.part("Humanoid")
    }

    /// A control with no smoothing, from one part of the rig to another.
    fn control(&mut self, kind: &str, [root, end]: [&str; 2], target: CFrame) -> InstanceId {
        let target = self.mark("Target", target);
        let (root, end) = (self.stage.part(root), self.stage.part(end));
        let holder = self.humanoid();
        let id = child(&mut self.stage.model, "IKControl", "IK", holder);
        let item = self
            .stage
            .model
            .class_db()
            .enum_item("IKControlType", kind)
            .unwrap()
            .value;
        for (name, value) in [
            ("Type", Value::enum_item("IKControlType", item)),
            ("ChainRoot", Value::Instance(Some(root))),
            ("EndEffector", Value::Instance(Some(end))),
            ("Target", Value::Instance(Some(target))),
            ("SmoothTime", Value::Number(0.0)),
        ] {
            self.set(id, name, value);
        }
        id
    }

    fn step(&mut self) {
        self.controls.step(&mut self.stage.model, 1.0 / 60.0, None);
        assemble(&mut self.stage.model);
        for id in self.stage.model.descendants(self.stage.character).unwrap() {
            if let Some(place) = self.stage.model.place(id, "CFrame") {
                let all = place.rotation.iter().flatten().chain(&place.position);
                assert!(all.clone().all(|n| n.is_finite()), "{place:?}");
            }
        }
    }

    fn solved(&mut self, kind: &str, ends: [&str; 2], target: CFrame) -> InstanceId {
        let id = self.control(kind, ends, target);
        self.step();
        id
    }

    fn joint(&self, control: InstanceId, index: usize) -> CFrame {
        chain(&self.stage.model, control)[index - 1][0]
    }

    /// Adds a constraint of the joint that moves a part, its attachments turned so.
    fn limit(&mut self, class: &str, part: &str, turned: CFrame, set: &[(&str, Value)]) {
        let part = self.stage.part(part);
        let model = &self.stage.model;
        let joints = model.descendants(part).unwrap();
        let joint = joints
            .into_iter()
            .find(|id| model.is_a(*id, "Motor6D") == Ok(true))
            .unwrap();
        let read = model.read(joint);
        let on = read.instance("Part0").unwrap();
        let [c0, c1] = ["C0", "C1"].map(|name| read.cframe(name).unwrap());
        let constraint = child(&mut self.stage.model, class, "Limit", part);
        for (name, holder, seat) in [("Attachment0", on, c0), ("Attachment1", part, c1)] {
            let attachment = child(&mut self.stage.model, "Attachment", name, holder);
            self.set(attachment, "CFrame", Value::CFrame(seat * turned));
            self.set(constraint, name, Value::Instance(Some(attachment)));
        }
        for (name, value) in set {
            self.set(constraint, name, value.clone());
        }
    }
}

fn assert_turned(got: CFrame, want: CFrame, within: f64) {
    let off = got.angle_to(&want).to_degrees();
    let angles = got.to_euler_xyz_radians().map(f64::to_degrees);
    assert!(off < within, "{off} degrees off: {angles:?}");
}

#[test]
fn a_hand_is_put_at_a_target_as_studio_puts_it() {
    let mut posing = Posing::new();
    let control = posing.solved("Transform", ARM, reach());
    let hand = posing.stage.cframe("LeftHand");
    assert!(close(hand.position, [-1.2, 3.6, -1.2], 1e-3), "{hand:?}");
    assert_turned(hand, reach(), 0.1);
    // Studio's.
    let elbow = posing.joint(control, 2).position;
    assert!(close(elbow, [-1.422, 3.372, -0.452], 2e-3), "{elbow:?}");
    let upper = posing.stage.cframe("LeftUpperArm");
    assert_turned(upper, degrees(25.124, -15.654, 2.489), 0.1);
    let [raw, aimed] = posing.controls.aimed(control).unwrap();
    assert!(
        close(raw.position, [-1.224, 3.721, -1.152], 1e-3),
        "{raw:?}"
    );
    assert_eq!(raw, aimed);
}

#[test]
fn half_a_weight_goes_half_of_the_way() {
    let mut posing = Posing::new();
    let control = posing.control("Transform", ARM, reach());
    posing.set(control, "Weight", Value::Number(0.5));
    posing.step();
    // Studio's.
    let hand = posing.stage.cframe("LeftHand");
    assert!(
        close(hand.position, [-1.337, 2.963, -0.6], 2e-3),
        "{hand:?}"
    );
    assert_turned(hand, degrees(9.009, 11.039, 6.496), 0.1);
    let elbow = posing.joint(control, 2).position;
    assert!(close(elbow, [-1.514, 3.315, 0.182], 2e-3), "{elbow:?}");

    for weight in [0.0, -3.0] {
        let mut posing = Posing::new();
        let before = posing.stage.cframe("LeftHand");
        let control = posing.control("Transform", ARM, reach());
        posing.set(control, "Weight", Value::Number(weight));
        posing.step();
        let hand = posing.stage.cframe("LeftHand");
        assert!(
            close(hand.position, before.position, 1e-3),
            "{weight}: {hand:?}"
        );
    }
}

#[test]
fn a_position_leaves_the_wrist_and_a_rotation_the_place() {
    let mut posing = Posing::new();
    let control = posing.solved("Position", ARM, reach());
    // Studio's. It aims as the hand was turned before, so the hand comes to rest at the
    // target once its pose is its own.
    let hand = posing.stage.cframe("LeftHand");
    assert!(
        close(hand.position, [-1.167, 3.788, -1.315], 2e-3),
        "{hand:?}"
    );
    for _ in 0..20 {
        posing.step();
    }
    let hand = posing.stage.cframe("LeftHand");
    assert!(close(hand.position, [-1.2, 3.6, -1.2], 2e-3), "{hand:?}");
    let wrist = chain(&posing.stage.model, control)[2][1];
    assert_turned(wrist, CFrame::IDENTITY, 0.05);

    let mut posing = Posing::new();
    let control = posing.solved("Rotation", ARM, reach());
    let hand = posing.stage.cframe("LeftHand");
    assert_turned(hand, reach(), 0.1);
    assert!(close(hand.position, [-1.473, 2.325, 0.0], 1e-3), "{hand:?}");
    // Studio's.
    assert_turned(posing.joint(control, 1), degrees(-0.04, 0.026, 0.419), 3.0);
}

#[test]
fn a_look_is_shared_out_over_the_chain_as_studio_shares_it() {
    let mut posing = Posing::new();
    let control = posing.solved("LookAt", ["Head", "Head"], at(5.0, 6.0, -5.0));
    assert_eq!(chain(&posing.stage.model, control).len(), 1);
    let studios = degrees(12.659, -43.991, 5.131);
    assert_turned(posing.stage.cframe("Head"), studios, 0.05);

    let mut posing = Posing::new();
    posing.solved("LookAt", ["UpperTorso", "Head"], at(5.0, 6.0, -5.0));
    let torso = posing.stage.cframe("UpperTorso");
    assert_turned(torso, degrees(5.332, -22.262, 1.050), 0.05);
    let head = posing.stage.cframe("Head");
    assert_turned(head, degrees(12.415, -43.444, 4.962), 0.1);

    // The end's offset says what of it looks: here its left side, from a stud to its right.
    let mut posing = Posing::new();
    let control = posing.control("LookAt", ["Head", "Head"], at(5.0, 5.0, -5.0));
    let offset = at(1.0, 0.0, 0.0) * degrees(0.0, 90.0, 0.0);
    posing.set(control, "EndEffectorOffset", Value::CFrame(offset));
    posing.step();
    let eye = posing.stage.cframe("Head") * offset;
    let to = eye.point_to_object([5.0, 5.0, -5.0]);
    assert!(
        to[2] < 0.0 && to[0].abs() < 1e-2 && to[1].abs() < 1e-2,
        "{to:?}"
    );

    // At half a weight the look is half of the way round.
    let mut posing = Posing::new();
    let control = posing.control("LookAt", ["Head", "Head"], at(5.0, 6.0, -5.0));
    posing.set(control, "Weight", Value::Number(0.5));
    posing.step();
    let head = posing.stage.cframe("Head");
    assert_turned(head, degrees(5.332, -22.262, 1.050), 0.1);
}

#[test]
fn the_offsets_are_of_the_target_and_of_the_end() {
    let quarter = at(-1.2, 3.6, -1.0) * degrees(0.0, 90.0, 0.0);
    // Studio's.
    let along = at(0.3, 0.0, 0.0);
    let turned = along * degrees(0.0, 0.0, 90.0);
    for (name, offset, place, turn) in [
        ("Offset", along, [-1.2, 3.6, -1.3], [0.0, 90.0, 0.0]),
        (
            "EndEffectorOffset",
            turned,
            [-1.2, 3.9, -1.0],
            [-90.0, 90.0, 0.0],
        ),
    ] {
        let mut posing = Posing::new();
        let control = posing.control("Transform", ARM, quarter);
        posing.set(control, name, Value::CFrame(offset));
        posing.step();
        let hand = posing.stage.cframe("LeftHand");
        assert!(close(hand.position, place, 2e-3), "{name}: {hand:?}");
        let [x, y, z] = turn;
        assert_turned(hand, degrees(x, y, z), 0.1);
    }
}

#[test]
fn a_chain_bends_towards_its_pole() {
    // Studio's: where the elbow is for three poles.
    for (pole, elbow) in [
        ([-1.0, 8.0, 0.0], [-1.153, 4.446, -0.807]),
        ([-9.0, 3.8, -0.5], [-1.711, 3.884, -0.53]),
        ([-1.0, 3.8, -9.0], [-0.736, 4.291, -0.855]),
    ] {
        let mut posing = Posing::new();
        let control = posing.control("Transform", ARM, reach());
        let pole = posing.mark("Pole", CFrame::from_position(pole));
        posing.set(control, "Pole", Value::Instance(Some(pole)));
        posing.step();
        let at = posing.joint(control, 2).position;
        assert!(close(at, elbow, 3e-3), "{at:?} is not {elbow:?}");
        let hand = posing.stage.cframe("LeftHand");
        assert!(close(hand.position, [-1.2, 3.6, -1.2], 1e-3), "{hand:?}");
    }
}

/// How far the middle joint of a chain of three is ahead of the line between its ends.
fn ahead(posing: &Posing, control: InstanceId) -> f32 {
    let [start, middle, end] = [1, 2, 3].map(|index| posing.joint(control, index).position);
    let line = sub(end, start);
    let share = dot(sub(middle, start), line) / dot(line, line);
    start[2] + share * line[2] - middle[2]
}

#[test]
fn a_knee_with_no_pole_and_no_limits_stays_on_the_side_it_is_on() {
    for target in [at(-0.5, 1.2, -0.8), at(-0.5, 0.9, 0.0), at(-0.5, 0.8, 0.6)] {
        for bent in [-20.0_f32, 20.0] {
            let mut posing = Posing::new();
            let control = posing.control("Transform", LEG, target);
            // So far that the line to the target does not go past the knee.
            posing.turn("LeftUpperLeg", degrees(-4.0 * f64::from(bent), 0.0, 0.0));
            posing.turn("LeftLowerLeg", degrees(5.0 * f64::from(bent), 0.0, 0.0));
            posing.step();
            let foot = posing.stage.cframe("LeftFoot");
            assert!(close(foot.position, target.position, 2e-3), "{foot:?}");
            let knee = ahead(&posing, control);
            assert!(knee * bent < -2.0, "{bent}: {knee} ahead for {target:?}");
        }
    }
    // Studio's: a leg that hangs straight has its knee go back for a foot put ahead.
    let mut posing = Posing::new();
    let control = posing.solved("Transform", LEG, at(-0.5, 1.2, -0.8));
    assert!(ahead(&posing, control) < -0.4);
    // And one straight in line with its target stays so.
    let mut posing = Posing::new();
    let control = posing.solved("Transform", LEG, at(-0.498, 0.9, 0.0));
    assert!(ahead(&posing, control).abs() < 1e-3);
}

#[test]
fn a_knee_of_our_own_character_goes_forwards_and_its_elbow_out_or_up() {
    for target in [at(-0.5, 1.2, -0.8), at(-0.5, 0.9, 0.0), at(-0.5, 0.8, 0.6)] {
        for bent in [0.0, 3.0, 20.0] {
            let mut posing = Posing::own();
            let control = posing.control("Transform", LEG, target);
            posing.turn("LeftLowerLeg", degrees(bent, 0.0, 0.0));
            posing.step();
            let knee = ahead(&posing, control);
            assert!(knee > 0.03, "{bent}: {knee} ahead for {target:?}");
            let (axis, angle) = chain(&posing.stage.model, control)[1][1].to_axis_angle();
            let angle = -angle.to_degrees() * f64::from(axis[0]);
            assert!((4.9..120.1).contains(&angle), "{angle}");
        }
    }
    let mut posing = Posing::own();
    let control = posing.solved("Transform", ARM, reach());
    let [shoulder, elbow, wrist] = [1, 2, 3].map(|index| posing.joint(control, index).position);
    let level = (shoulder[1] + wrist[1]) / 2.0;
    assert!(elbow[1] > level + 0.05, "{elbow:?} is not over {level}");

    // A constraint of the game's own on the joint counts in place of ours, and the place
    // can have none count.
    let mut posing = Posing::own();
    let range = [
        ("LimitsEnabled", Value::Bool(true)),
        ("LowerAngle", Value::Number(0.0)),
        ("UpperAngle", Value::Number(120.0)),
    ];
    posing.limit("HingeConstraint", "LeftLowerLeg", CFrame::IDENTITY, &range);
    let control = posing.solved("Transform", LEG, at(-0.5, 1.2, -0.2));
    assert!(ahead(&posing, control) < 0.0);
    let mut posing = Posing::own();
    let workspace = posing.stage.model.service("Workspace").unwrap();
    let off = Value::enum_item("IKControlConstraintSupport", 1);
    let name = "IKControlConstraintSupport";
    let model = &mut posing.stage.model;
    model.set_unchecked(workspace, name, off).unwrap();
    let control = posing.solved("Transform", LEG, at(-0.5, 1.2, -0.8));
    assert!(ahead(&posing, control) < -0.4);
}

#[test]
fn a_target_out_of_reach_is_pointed_at() {
    let mut posing = Posing::new();
    let control = posing.solved("Transform", ARM, at(-5.0, 5.0, -5.0));
    // Studio's.
    let wrist = posing.joint(control, 3).position;
    assert!(close(wrist, [-2.041, 4.328, -1.327], 3e-3), "{wrist:?}");
    assert_turned(posing.stage.cframe("LeftHand"), CFrame::IDENTITY, 0.1);
}

#[test]
fn the_higher_priority_has_the_last_word() {
    for (first, second, wins) in [(0, 0, 1), (1, 0, 0), (0, 1, 1)] {
        let mut posing = Posing::new();
        let places = [at(-1.2, 3.6, -1.2), at(-2.0, 3.6, -0.9)];
        let ids = places.map(|place| posing.control("Transform", ARM, place));
        for (id, priority) in ids.into_iter().zip([first, second]) {
            posing.set(id, "Priority", Value::Int(priority));
        }
        posing.step();
        let hand = posing.stage.cframe("LeftHand").position;
        let want = places[wins].position;
        assert!(close(hand, want, 1e-3), "{first} {second}: {hand:?}");
    }
}

#[test]
fn a_smoothed_target_is_neared_as_a_damped_spring_nears_it() {
    let mut posing = Posing::new();
    let control = posing.control("Transform", ARM, reach());
    posing.set(control, "SmoothTime", Value::Number(0.5));
    // As in Studio, a new one sets out from the joint above the chain: here the waist.
    let waist = [0.0, 2.591, 0.0];
    assert_neared(&mut posing, control, waist);
    // One that is switched on again sets out from where the animation has the hand.
    posing.set(control, "Enabled", Value::Bool(false));
    posing.step();
    for part in ["LeftUpperArm", "LeftLowerArm", "LeftHand"] {
        posing.turn(part, CFrame::IDENTITY);
    }
    posing.set(control, "Enabled", Value::Bool(true));
    let wrist = posing.joint(control, 3).position;
    assert_neared(&mut posing, control, wrist);
    // One that lacks its target for a while goes on from where it was.
    let target = posing.stage.model.read(control).instance("Target");
    posing.set(control, "Target", Value::Instance(None));
    posing.step();
    posing.set(control, "Target", Value::Instance(target));
    posing.step();
    let [raw, now] = posing.controls.aimed(control).unwrap();
    assert!(close(now.position, raw.position, 0.01), "{now:?}");

    // So does one whose chain hangs from what no joint moves.
    let mut posing = Posing::new();
    let whole = ["LowerTorso", "LeftHand"];
    let control = posing.control("Transform", whole, reach());
    posing.set(control, "SmoothTime", Value::Number(0.5));
    let wrist = [-1.473, 2.457, 0.0];
    posing.step();
    let [_, now] = posing.controls.aimed(control).unwrap();
    assert!(close(now.position, wrist, 0.01), "{now:?}");
}

/// Steps until a smoothed target is at rest, and checks that it goes there from a place as
/// a damped spring does.
fn assert_neared(posing: &mut Posing, control: InstanceId, start: [f32; 3]) {
    let mut before = 0.0;
    for step in 1..=150 {
        posing.step();
        // A real animation would put the arm back; the target does not depend on it here.
        let [raw, now] = posing.controls.aimed(control).unwrap();
        let whole = length(sub(raw.position, start));
        let gone = length(sub(now.position, start)) / whole;
        let time = f64::from(step) / 60.0 * 4.0;
        let wanted = 1.0 - (1.0 + time) * (-time).exp();
        assert!(
            (f64::from(gone) - wanted).abs() < 1e-3,
            "{step}: {gone}, not {wanted}"
        );
        assert!(gone > before && gone <= 1.0);
        before = gone;
    }
}

#[test]
fn a_moving_rig_leaves_no_smoothed_hand_behind() {
    let mut posing = Posing::new();
    let target = posing.stage.part("HumanoidRootPart");
    let control = posing.control("Position", ARM, CFrame::IDENTITY);
    let attachment = child(&mut posing.stage.model, "Attachment", "Hold", target);
    posing.set(attachment, "CFrame", Value::CFrame(at(-1.2, 0.4, -1.2)));
    posing.set(control, "Target", Value::Instance(Some(attachment)));
    posing.set(control, "SmoothTime", Value::Number(0.3));
    for _ in 0..200 {
        posing.step();
    }
    posing
        .stage
        .set_root(at(500.0, 3.191, 0.0) * degrees(0.0, 90.0, 0.0));
    posing.step();
    let hand = posing.stage.cframe("LeftHand").position;
    assert!(close(hand, [498.8, 3.591, 1.2], 2e-2), "{hand:?}");
}

#[test]
fn a_joint_keeps_to_its_hinge_and_to_its_cone() {
    let number = |n: f64| Value::Number(n);
    // A knee that bends one way only, for a foot it can put where it should be.
    let mut posing = Posing::new();
    let range = [
        ("LimitsEnabled", Value::Bool(true)),
        ("LowerAngle", number(-120.0)),
        ("UpperAngle", number(0.0)),
    ];
    posing.limit("HingeConstraint", "LeftLowerLeg", CFrame::IDENTITY, &range);
    let control = posing.solved("Transform", LEG, at(-0.5, 1.2, -0.8));
    let foot = posing.stage.cframe("LeftFoot").position;
    assert!(close(foot, [-0.5, 1.2, -0.8], 2e-3), "{foot:?}");
    let (axis, angle) = chain(&posing.stage.model, control)[1][1].to_axis_angle();
    assert!(axis[0] < -0.999, "{axis:?}");
    assert!((angle.to_degrees() - 103.75).abs() < 0.5, "{angle}");

    // An elbow that may bend 40 degrees leaves the hand short. In Studio too one that hangs
    // straight hardly bends.
    let mut posing = Posing::new();
    let range = [
        ("LimitsEnabled", Value::Bool(true)),
        ("LowerAngle", number(0.0)),
        ("UpperAngle", number(40.0)),
    ];
    posing.limit("HingeConstraint", "LeftLowerArm", CFrame::IDENTITY, &range);
    let control = posing.solved("Position", ARM, at(-1.2, 3.6, -0.6));
    let (axis, angle) = chain(&posing.stage.model, control)[1][1].to_axis_angle();
    assert!(
        (angle < 1e-3 || axis[0] > 0.999) && angle.to_degrees() < 40.1,
        "{axis:?} {angle}"
    );
    let short = length(sub(
        posing.stage.cframe("LeftHand").position,
        [-1.2, 3.6, -0.6],
    ));
    assert!(short > 0.3, "{short}");

    // A neck, in Studio: 5 degrees aside and from -10 to 30 about the vertical.
    let cone = [
        ("LimitsEnabled", Value::Bool(true)),
        ("UpperAngle", number(5.0)),
        ("TwistLimitsEnabled", Value::Bool(true)),
        ("TwistLowerAngle", number(-10.0)),
        ("TwistUpperAngle", number(30.0)),
    ];
    for (x, twist) in [(5.0, -10.0), (-5.0, 30.0)] {
        let mut posing = Posing::new();
        let up = degrees(0.0, 0.0, 90.0);
        posing.limit("BallSocketConstraint", "Head", up, &cone);
        posing.solved("LookAt", ["Head", "Head"], at(x, 6.0, -5.0));
        let head = posing.stage.cframe("Head");
        let aside = CFrame::between_directions(head.up_vector(), [0.0, 1.0, 0.0]);
        let (_, off) = aside.to_axis_angle();
        assert!(off.to_degrees() < 5.05, "{off}");
        let (axis, angle) = (aside * head).to_axis_angle();
        let turned = angle.to_degrees() * f64::from(axis[1].signum());
        assert!((turned - twist).abs() < 1.0, "{turned} is not {twist}");
    }

    // With the place's support for them off, nothing is kept to.
    let mut posing = Posing::new();
    let workspace = posing.stage.model.service("Workspace").unwrap();
    let off = Value::enum_item("IKControlConstraintSupport", 1);
    let name = "IKControlConstraintSupport";
    posing
        .stage
        .model
        .set_unchecked(workspace, name, off)
        .unwrap();
    posing.limit(
        "BallSocketConstraint",
        "Head",
        degrees(0.0, 0.0, 90.0),
        &cone,
    );
    posing.solved("LookAt", ["Head", "Head"], at(5.0, 6.0, -5.0));
    assert_turned(
        posing.stage.cframe("Head"),
        degrees(12.659, -43.991, 5.131),
        0.05,
    );
}

/// A base with five pieces a stud long standing on it, each joined to the one before.
fn tower(class: &str) -> (Posing, Vec<InstanceId>) {
    let mut posing = Posing::new();
    let workspace = posing.stage.model.service("Workspace").unwrap();
    let model = &mut posing.stage.model;
    let tower = child(model, "Model", "Tower", workspace);
    let base = child(model, "Part", "Base", tower);
    model.set(base, "Size", Value::Vector3([1.0; 3])).unwrap();
    model
        .set(base, "CFrame", Value::CFrame(at(0.0, 1.0, 0.0)))
        .unwrap();
    let controller = child(model, "AnimationController", "Controller", tower);
    child(model, "Animator", "Animator", controller);
    let mut pieces = Vec::new();
    let mut before = base;
    let up = Value::CFrame(at(0.0, 0.5, 0.0));
    for index in 0..5 {
        let name = format!("B{}", index + 1);
        if class == "Bone" {
            let bone = child(model, "Bone", &name, before);
            let rise = if index == 0 { 0.5 } else { 1.0 };
            model
                .set(bone, "CFrame", Value::CFrame(at(0.0, rise, 0.0)))
                .unwrap();
            before = bone;
        } else {
            let part = child(model, "Part", &name, tower);
            let place = at(0.0, 2.0 + index as f32, 0.0);
            model.set(part, "CFrame", Value::CFrame(place)).unwrap();
            let down = Value::CFrame(at(0.0, -0.5, 0.0));
            let joint = child(model, class, "Joint", part);
            if class == "Motor6D" {
                model
                    .set(joint, "Part0", Value::Instance(Some(before)))
                    .unwrap();
                model
                    .set(joint, "Part1", Value::Instance(Some(part)))
                    .unwrap();
                model.set(joint, "C0", up.clone()).unwrap();
                model.set(joint, "C1", down).unwrap();
            } else {
                for (name, on, seat) in [
                    ("Attachment0", before, up.clone()),
                    ("Attachment1", part, down),
                ] {
                    let attachment = child(model, "Attachment", name, on);
                    model.set(attachment, "CFrame", seat).unwrap();
                    model
                        .set(joint, name, Value::Instance(Some(attachment)))
                        .unwrap();
                }
            }
            before = part;
        }
        pieces.push(before);
    }
    let control = child(model, "IKControl", "IK", controller);
    for (name, value) in [
        ("Type", Value::enum_item("IKControlType", 0)),
        ("ChainRoot", Value::Instance(Some(pieces[0]))),
        ("EndEffector", Value::Instance(Some(pieces[4]))),
        ("SmoothTime", Value::Number(0.0)),
    ] {
        model.set(control, name, value).unwrap();
    }
    pieces.push(control);
    (posing, pieces)
}

#[test]
fn a_long_chain_of_joints_constraints_or_bones_reaches_from_standing_straight() {
    for class in ["Motor6D", "AnimationConstraint", "Bone"] {
        for goal in [[1.5, 2.5, 1.0], [0.0, 3.0, 0.0], [0.5, 5.0, 0.0]] {
            let (mut posing, pieces) = tower(class);
            let control = pieces[5];
            let target = posing.mark("Goal", CFrame::from_position(goal));
            posing.set(control, "Target", Value::Instance(Some(target)));
            posing.step();
            let nodes = chain(&posing.stage.model, control);
            assert_eq!(nodes.len(), 5);
            // A bone's end is the bone; a part's is the middle of it, past its joint.
            let past = if class == "Bone" { 0.0 } else { 0.5 };
            let end = nodes[4][0].point_to_world([0.0, past, 0.0]);
            if goal[0] == 0.0 {
                // In line with its goal it stays straight, as in Studio.
                assert!(end[0].abs() + end[2].abs() < 1e-3, "{class}: {end:?}");
                continue;
            }
            assert!(close(end, goal, 2e-3), "{class}: {end:?} is not {goal:?}");
            for two in nodes.windows(2) {
                let bone = length(sub(two[1][0].position, two[0][0].position));
                assert!((bone - 1.0).abs() < 1e-3, "{class}: {bone}");
            }
            let pole = posing.mark("Pole", at(0.0, 3.0, 30.0));
            posing.set(control, "Pole", Value::Instance(Some(pole)));
            posing.step();
            let nodes = chain(&posing.stage.model, control);
            let furthest = nodes
                .iter()
                .map(|n| n[0].position[2])
                .fold(f32::MIN, f32::max);
            assert!(furthest > 0.25, "{class}: {furthest}");
        }
    }
}

#[test]
fn what_is_held_in_a_hand_can_be_the_end_or_the_target() {
    let mut posing = Posing::new();
    let hand = posing.stage.part("RightHand");
    let character = posing.stage.character;
    let model = &mut posing.stage.model;
    let tool = child(model, "Model", "Tool", character);
    let handle = child(model, "Part", "Handle", tool);
    let weld = child(model, "Weld", "RightGrip", hand);
    model
        .set(weld, "Part0", Value::Instance(Some(hand)))
        .unwrap();
    model
        .set(weld, "Part1", Value::Instance(Some(handle)))
        .unwrap();
    let held = posing.stage.cframe("RightHand") * at(0.0, 0.0, -1.0);
    posing.set(handle, "CFrame", Value::CFrame(held));
    // The tip of the tool goes to a place, and the other hand to the tool, in one step.
    let tip = child(&mut posing.stage.model, "Attachment", "Tip", handle);
    posing.set(tip, "CFrame", Value::CFrame(at(0.0, 0.0, -0.5)));
    let right = ["RightUpperArm", "RightHand"];
    let aim = posing.control("Transform", right, at(-0.4, 3.4, -1.4));
    posing.set(aim, "EndEffector", Value::Instance(Some(tip)));
    let other = posing.control("Transform", ARM, CFrame::IDENTITY);
    posing.set(other, "Target", Value::Instance(Some(handle)));
    posing.step();
    let carried = posing.stage.cframe("RightHand") * at(0.0, 0.0, -1.0);
    let point = carried.point_to_world([0.0, 0.0, -0.5]);
    assert!(close(point, [-0.4, 3.4, -1.4], 2e-3), "{point:?}");
    let left = posing.stage.cframe("LeftHand").position;
    let (want, off) = (carried.position, length(sub(left, carried.position)));
    assert!(off < 2e-3, "{left:?} is not {want:?}");
}

#[test]
fn a_control_that_lacks_something_does_nothing() {
    let missing = |name: &'static str| (name, Value::Instance(None));
    let finite = |x: f32| Value::CFrame(at(x, 0.0, 0.0));
    for (name, value) in [
        missing("Target"),
        missing("EndEffector"),
        missing("ChainRoot"),
        ("Enabled", Value::Bool(false)),
        ("Offset", finite(f32::NAN)),
        ("EndEffectorOffset", finite(f32::INFINITY)),
    ] {
        let mut posing = Posing::new();
        let control = posing.control("Transform", ARM, reach());
        posing.set(control, name, value);
        let before = posing.stage.cframe("LeftHand");
        posing.step();
        assert_eq!(posing.stage.cframe("LeftHand"), before, "{name}");
        assert!(posing.controls.joints().is_empty());
        assert!(posing.controls.aimed(control).is_none());
        let has_chain = !matches!(name, "EndEffector" | "ChainRoot");
        assert_eq!(!chain(&posing.stage.model, control).is_empty(), has_chain);
    }
    // No `Animator`, a target with no place, and a shoulder that is off.
    let mut posing = Posing::new();
    let control = posing.control("Transform", ARM, reach());
    let humanoid = posing.humanoid();
    let before = posing.stage.cframe("LeftHand");
    posing.set(control, "Target", Value::Instance(Some(humanoid)));
    posing.step();
    assert!(posing.controls.joints().is_empty());
    let animator = posing
        .stage
        .model
        .find_first_child_of_class(humanoid, "Animator");
    posing
        .stage
        .model
        .destroy(animator.unwrap().unwrap())
        .unwrap();
    posing.step();
    assert!(posing.controls.joints().is_empty());
    assert_eq!(posing.stage.cframe("LeftHand"), before);

    let mut posing = Posing::new();
    posing.control("Transform", ["HumanoidRootPart", "LeftHand"], reach());
    let arm = posing.stage.part("LeftUpperArm");
    let shoulder = posing.stage.model.find_first_child_of_class(arm, "Motor6D");
    posing.set(shoulder.unwrap().unwrap(), "Enabled", Value::Bool(false));
    posing.step();
    assert!(posing.controls.joints().is_empty());
}

#[test]
fn no_target_however_odd_gives_what_is_no_number() {
    let shoulder = [-0.972, 4.038, 0.0];
    let places = [
        shoulder,
        [-1.473, 3.264, 0.0],
        [-1.473, 2.325, 0.0],
        [1e7, 1e7, -1e7],
        [-0.972, 40.0, 0.0],
        [-0.972, 3.0, 0.0],
    ];
    for kind in ["Transform", "Position", "Rotation", "LookAt"] {
        for place in places {
            for limited in [false, true] {
                let mut posing = Posing::new();
                if limited {
                    let range = [
                        ("LimitsEnabled", Value::Bool(true)),
                        ("LowerAngle", Value::Number(0.0)),
                        ("UpperAngle", Value::Number(140.0)),
                    ];
                    posing.limit("HingeConstraint", "LeftLowerArm", CFrame::IDENTITY, &range);
                }
                let control = posing.control(kind, ARM, CFrame::from_position(place));
                let pole = posing.mark("Pole", CFrame::from_position(shoulder));
                for step in 0..6 {
                    if step == 3 {
                        posing.set(control, "Pole", Value::Instance(Some(pole)));
                    }
                    posing.step();
                }
            }
        }
    }
}
