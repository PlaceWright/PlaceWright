//! Reading animations saved as model files, on small animations built in the test.

use std::f64::consts::FRAC_PI_2;

use placewright_core::value::CFrame;
use placewright_place::{read_animation, read_animation_file, AnimationError};
use placewright_rig::{Animator, Clip, Easing, JointPose, Priority, TrackEvent};
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{Enum, Matrix3, Variant, Vector3};

// Item values of the enums, from the public API.
const LINEAR: u32 = 0;
const CONSTANT: u32 = 1;
const CUBIC_V2: u32 = 5;
const BOUNCE: u32 = 4;
const IN: u32 = 0;
const OUT: u32 = 1;
const IN_OUT: u32 = 2;
const ACTION: u32 = 2;

/// A pose: a part name, a `Transform`, a weight, an easing style and direction.
fn pose(
    name: &str,
    transform: rbx_types::CFrame,
    weight: f32,
    style: u32,
    direction: u32,
) -> InstanceBuilder {
    InstanceBuilder::new("Pose")
        .with_name(name)
        .with_property("CFrame", transform)
        .with_property("Weight", weight)
        .with_property("EasingStyle", Enum::from_u32(style))
        .with_property("EasingDirection", Enum::from_u32(direction))
}

fn moved(x: f32, y: f32, z: f32) -> rbx_types::CFrame {
    rbx_types::CFrame::new(Vector3::new(x, y, z), Matrix3::identity())
}

/// A quarter turn about Y, moved up by `y`.
fn turned(y: f32) -> rbx_types::CFrame {
    let quarter = Matrix3::new(
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(-1.0, 0.0, 0.0),
    );
    rbx_types::CFrame::new(Vector3::new(0.0, y, 0.0), quarter)
}

fn keyframe(name: &str, time: f32) -> InstanceBuilder {
    InstanceBuilder::new("Keyframe")
        .with_name(name)
        .with_property("Time", time)
}

/// The root pose of a keyframe, which keys nothing, holding the others.
fn root(children: Vec<InstanceBuilder>) -> InstanceBuilder {
    pose("HumanoidRootPart", moved(0.0, 0.0, 0.0), 0.0, LINEAR, IN).with_children(children)
}

/// An animation of `LowerTorso`, `UpperTorso` and `Head` over one second.
fn sequence() -> InstanceBuilder {
    let start = keyframe("Keyframe", 0.0).with_child(root(vec![pose(
        "LowerTorso",
        moved(0.0, 0.0, 0.0),
        1.0,
        LINEAR,
        IN,
    )
    .with_children(
        [
            pose("UpperTorso", moved(0.0, 0.0, 0.0), 1.0, CUBIC_V2, OUT).with_child(pose(
                "Head",
                moved(0.0, 0.0, 0.0),
                1.0,
                CONSTANT,
                IN,
            )),
        ],
    )]));
    // A named keyframe with a marker; UpperTorso is only a holder here.
    let middle = keyframe("Hit", 0.5)
        .with_child(
            InstanceBuilder::new("KeyframeMarker")
                .with_name("Step")
                .with_property("Value", "Left"),
        )
        .with_child(root(vec![pose(
            "LowerTorso",
            moved(0.0, 0.0, 0.0),
            0.0,
            LINEAR,
            IN,
        )
        .with_child(
            pose("UpperTorso", moved(0.0, 9.0, 0.0), 0.0, LINEAR, IN).with_child(pose(
                "Head",
                moved(0.0, 0.0, 1.0),
                1.0,
                BOUNCE,
                IN_OUT,
            )),
        )]));
    let end = keyframe("Keyframe", 1.0).with_child(root(vec![pose(
        "LowerTorso",
        turned(1.0),
        1.0,
        LINEAR,
        IN,
    )
    .with_child(
        pose("UpperTorso", moved(0.0, 2.0, 0.0), 1.0, LINEAR, IN).with_child(pose(
            "Head",
            moved(0.0, 0.0, 2.0),
            1.0,
            LINEAR,
            IN,
        )),
    )]));
    // Saved out of time order, which a file may be.
    InstanceBuilder::new("KeyframeSequence")
        .with_name("Swing")
        .with_property("Loop", true)
        .with_property("Priority", Enum::from_u32(ACTION))
        .with_children([end, start, middle])
}

fn binary(top: InstanceBuilder) -> Vec<u8> {
    let dom = WeakDom::new(InstanceBuilder::new("DataModel").with_child(top));
    let mut bytes = Vec::new();
    rbx_binary::to_writer(&mut bytes, &dom, dom.root().children()).unwrap();
    bytes
}

fn xml(top: InstanceBuilder) -> Vec<u8> {
    let dom = WeakDom::new(InstanceBuilder::new("DataModel").with_child(top));
    let mut bytes = Vec::new();
    rbx_xml::to_writer_default(&mut bytes, &dom, dom.root().children()).unwrap();
    bytes
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-5
}

fn at(clip: &Clip, part: &str, time: f64) -> JointPose {
    clip.sample(part, time)
        .unwrap_or_else(|| panic!("{part} is not keyed"))
}

/// The turn about Y of a pose, in radians.
fn yaw(pose: &JointPose) -> f64 {
    let frame = CFrame::from_quaternion([0.0; 3], pose.rotation);
    frame.to_euler_xyz_radians()[1]
}

#[test]
fn the_sequence_gives_the_clip_its_name_length_loop_and_priority() {
    let clip = read_animation(&binary(sequence())).unwrap();
    assert_eq!(clip.name, "Swing");
    assert!(close(clip.length, 1.0));
    assert!(clip.looped);
    assert_eq!(clip.priority, Priority::Action);
    let joints: Vec<_> = clip.joints().map(|j| j.to_string()).collect();
    assert_eq!(joints, ["Head", "LowerTorso", "UpperTorso"]);
}

#[test]
fn a_pose_keys_the_joint_named_after_its_part_with_its_transform() {
    let clip = read_animation(&binary(sequence())).unwrap();
    let end = at(&clip, "LowerTorso", 1.0);
    assert!(close(end.translation[1], 1.0));
    assert!(close(yaw(&end), FRAC_PI_2));
    let middle = at(&clip, "LowerTorso", 0.5);
    assert!(close(middle.translation[1], 0.5));
    assert!(close(yaw(&middle), FRAC_PI_2 / 2.0));
}

#[test]
fn a_pose_of_weight_zero_keys_nothing_but_holds_the_poses_under_it() {
    let clip = read_animation(&binary(sequence())).unwrap();
    let times: Vec<f64> = clip
        .keys("UpperTorso")
        .unwrap()
        .iter()
        .map(|k| k.time)
        .collect();
    assert_eq!(times, [0.0, 1.0]);
    assert!(clip.keys("HumanoidRootPart").is_none());
    // Head, under the weightless UpperTorso, is keyed at the middle.
    let head: Vec<f64> = clip.keys("Head").unwrap().iter().map(|k| k.time).collect();
    assert_eq!(head, [0.0, 0.5, 1.0]);
}

#[test]
fn easing_follows_the_pose_with_in_and_out_the_other_way_round() {
    let clip = read_animation(&binary(sequence())).unwrap();
    // CubicV2 Out on UpperTorso at 0: a cubic ease in, so an eighth of the way at
    // half time.
    assert_eq!(clip.keys("UpperTorso").unwrap()[0].easing, Easing::CubicIn);
    assert!(close(
        at(&clip, "UpperTorso", 0.5).translation[1],
        2.0 * 0.125
    ));
    // Constant on Head at 0 holds until the next key.
    assert_eq!(clip.keys("Head").unwrap()[0].easing, Easing::Constant);
    assert!(close(at(&clip, "Head", 0.49).translation[2], 0.0));
    assert!(close(at(&clip, "Head", 0.5).translation[2], 1.0));
    // Bounce InOut at the middle.
    assert_eq!(clip.keys("Head").unwrap()[1].easing, Easing::BounceInOut);
    assert!(close(at(&clip, "Head", 0.75).translation[2], 1.5));

    let direction = |style: u32, direction: u32| {
        let start = keyframe("Keyframe", 0.0).with_child(pose(
            "Head",
            moved(0.0, 0.0, 0.0),
            1.0,
            style,
            direction,
        ));
        let end = keyframe("Keyframe", 1.0).with_child(pose(
            "Head",
            moved(0.0, 0.0, 0.0),
            1.0,
            LINEAR,
            IN,
        ));
        let file = binary(InstanceBuilder::new("KeyframeSequence").with_children([start, end]));
        read_animation(&file).unwrap().keys("Head").unwrap()[0].easing
    };
    assert_eq!(direction(CUBIC_V2, IN), Easing::CubicOut);
    assert_eq!(direction(CUBIC_V2, IN_OUT), Easing::CubicInOut);
    assert_eq!(direction(BOUNCE, OUT), Easing::BounceIn);
    assert_eq!(direction(LINEAR, OUT), Easing::Linear);
}

#[test]
fn named_keyframes_and_markers_become_the_clips_markers() {
    let clip = read_animation(&binary(sequence())).unwrap();
    let markers: Vec<_> = clip
        .markers
        .iter()
        .map(|m| (m.time, m.name.as_str(), m.value.as_deref()))
        .collect();
    assert_eq!(markers, [(0.5, "Hit", None), (0.5, "Step", Some("Left"))]);
}

#[test]
fn a_looped_animation_loops_and_reports_its_markers_each_time_round() {
    let clip = read_animation(&binary(sequence())).unwrap();
    let mut animator = Animator::new();
    let track = animator.load(std::rc::Rc::new(clip));
    animator.play(track, 0.0, 1.0, 1.0);
    let mut events = Vec::new();
    for _ in 0..160 {
        events.extend(animator.advance(1.0 / 60.0).into_iter().map(|(_, e)| e));
    }
    let loops = events.iter().filter(|e| **e == TrackEvent::DidLoop).count();
    let reached = events
        .iter()
        .filter(|e| **e == TrackEvent::Reached(0))
        .count();
    assert_eq!(loops, 2);
    assert_eq!(reached, 3);
    assert!(animator.track(track).unwrap().playing);
    // After 8/3 seconds it is two thirds through its third time round.
    let time = animator.track(track).unwrap().time;
    assert!((time - 2.0 / 3.0).abs() < 1e-6, "{time}");
}

#[test]
fn the_xml_format_reads_the_same() {
    let from_binary = read_animation(&binary(sequence())).unwrap();
    let from_xml = read_animation(&xml(sequence())).unwrap();
    assert_eq!(from_binary, from_xml);
}

#[test]
fn what_is_not_an_animation_is_refused_plainly() {
    let curve = binary(InstanceBuilder::new("CurveAnimation").with_name("Curves"));
    assert_eq!(read_animation(&curve), Err(AnimationError::NoKeyframes));

    let folder = binary(InstanceBuilder::new("Folder"));
    assert_eq!(read_animation(&folder), Err(AnimationError::NoAnimation));
    let empty = binary(InstanceBuilder::new("KeyframeSequence"));
    assert_eq!(read_animation(&empty), Err(AnimationError::NoKeyframes));
    assert_eq!(
        read_animation(b"not a model"),
        Err(AnimationError::UnknownFormat)
    );
    let mut cut = binary(sequence());
    cut.truncate(cut.len() / 2);
    assert!(matches!(
        read_animation(&cut),
        Err(AnimationError::Malformed { .. })
    ));
}

#[test]
fn a_number_pose_keys_the_control_of_the_face_it_is_named_after() {
    let face = InstanceBuilder::new("Folder")
        .with_name("FaceControls")
        .with_child(
            InstanceBuilder::new("NumberPose")
                .with_name("JawDrop")
                .with_property("Value", Variant::Float64(0.5)),
        );
    let start = keyframe("Keyframe", 0.0)
        .with_child(pose("Head", moved(0.0, 0.0, 0.0), 1.0, LINEAR, IN).with_child(face));
    let end =
        keyframe("Keyframe", 1.0).with_child(pose("Head", moved(0.0, 0.0, 0.0), 1.0, LINEAR, IN));
    let file = binary(InstanceBuilder::new("KeyframeSequence").with_children([start, end]));
    let classes = placewright_testkit::places::classes();
    let read = read_animation_file(&file, &classes).unwrap();
    assert_eq!(read.clip.joints().count(), 1);
    let numbers: Vec<_> = read.clip.numbers_at(0.5).collect();
    assert_eq!(numbers, [(&"JawDrop".into(), 0.5)]);
    assert!(read.report.ignored_classes.is_empty(), "{:?}", read.report);
}

/// A curve's keys as a file holds them.
fn keys(bytes: Vec<u8>) -> Variant {
    Variant::BinaryString(bytes.into())
}

#[test]
fn a_curve_animation_moves_the_joints_its_folders_name() {
    use placewright_rig::curve::{write_floats, write_markers, FloatKey, Interpolation, MarkerKey};
    let line = |to: f64| {
        let linear = Interpolation::Linear;
        keys(write_floats(&[
            FloatKey::new(0.0, 0.0, linear),
            FloatKey::new(2.0, to, linear),
        ]))
    };
    let axis = |name: &str, to: f64| {
        InstanceBuilder::new("FloatCurve")
            .with_name(name)
            .with_property("ValuesAndTimes", line(to))
    };
    let marks = |name: &str, time: f64, value: &str| {
        let value = value.to_owned();
        InstanceBuilder::new("MarkerCurve")
            .with_name(name)
            .with_property(
                "ValuesAndTimes",
                keys(write_markers(&[MarkerKey { time, value }])),
            )
    };
    let curves = || {
        let torso = InstanceBuilder::new("Folder")
            .with_name("UpperTorso")
            .with_child(
                InstanceBuilder::new("Vector3Curve")
                    .with_name("Position")
                    .with_child(axis("Y", 4.0)),
            );
        let head = InstanceBuilder::new("Folder").with_name("Head").with_child(
            InstanceBuilder::new("EulerRotationCurve")
                .with_name("Rotation")
                .with_child(axis("Y", FRAC_PI_2)),
        );
        InstanceBuilder::new("CurveAnimation")
            .with_name("Curves")
            .with_child(torso.with_child(head))
            .with_child(marks("Step", 1.0, "Left"))
            .with_child(marks("NamedKeyframeEvent", 0.5, "Hit"))
    };
    for file in [binary(curves()), xml(curves())] {
        let clip = read_animation(&file).unwrap();
        assert!(close(clip.length, 2.0), "{}", clip.length);
        assert!(clip.looped);
        assert!(close(at(&clip, "UpperTorso", 1.0).translation[1], 2.0));
        assert!(close(yaw(&at(&clip, "Head", 1.0)), FRAC_PI_2 / 2.0));
        let markers: Vec<_> = clip
            .markers
            .iter()
            .map(|m| (m.time, m.name.as_str(), m.value.as_deref()))
            .collect();
        assert_eq!(markers, [(0.5, "Hit", None), (1.0, "Step", Some("Left"))]);
    }
}
