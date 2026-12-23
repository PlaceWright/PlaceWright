//! What a pose moves: bones, `AnimationConstraint`s and faces as well as joints, a rig
//! of another height, and a script's own pose where no track moves a joint. And a track
//! that waits for its clip, or follows another.

mod support;

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};
use placewright_rig::curve::{FloatKey, Interpolation};
use placewright_rig::{
    apply_pose, build_sequence, read_clip, Animator, Clip, NumberChannel, Posed, TrackEvent,
};
use support::Stage;

fn hold(joint: &str, height: f64) -> Clip {
    Clip::parse(&format!(
        "placewright-animation 1\nlength 1\nlooped true\nauthored-hip-height 2\n\
         at 0\n {joint} pos 0 {height} 0\n"
    ))
    .unwrap()
}

fn transform(stage: &Stage, id: InstanceId) -> [f32; 3] {
    match stage.model.get(id, "Transform") {
        Ok(Value::CFrame(frame)) => frame.position,
        other => panic!("{other:?}"),
    }
}

fn add(stage: &mut Stage, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = stage.model.create(class).unwrap();
    stage.model.set(id, "Name", Value::string(name)).unwrap();
    stage.model.set_parent(id, Some(parent)).unwrap();
    id
}

#[test]
fn a_pose_moves_bones_constraints_and_faces() {
    let mut stage = Stage::new();
    let (head, torso) = (stage.part("Head"), stage.part("UpperTorso"));
    let bone = add(&mut stage, "Bone", "Tail", torso);
    let face = add(&mut stage, "FaceControls", "FaceControls", head);
    let constraint = add(&mut stage, "AnimationConstraint", "Joint", torso);
    let seats = [
        add(&mut stage, "Attachment", "A", torso),
        add(&mut stage, "Attachment", "B", head),
    ];
    for (name, seat) in ["Attachment0", "Attachment1"].into_iter().zip(seats) {
        let seat = Value::Instance(Some(seat));
        stage.model.set(constraint, name, seat).unwrap();
    }

    let mut clip = hold("Tail", 1.0);
    let head_clip = hold("Head", 2.0);
    clip.add_key("Head", head_clip.keys("Head").unwrap()[0]);
    let jaw = FloatKey::new(0.0, 0.5, Interpolation::Linear);
    clip.set_number("JawDrop", NumberChannel::Curve(vec![jaw]));

    let mut animator = Animator::new();
    let track = animator.load(Rc::new(clip));
    animator.play(track, 0.0, 1.0, 1.0);
    let mut posed = Posed::default();
    let character = stage.character;
    let mut pose = |stage: &mut Stage, animator: &Animator| {
        let (joints, numbers) = (animator.pose(), animator.numbers());
        apply_pose(&mut stage.model, character, &joints, &numbers, &mut posed);
    };
    pose(&mut stage, &animator);
    assert_eq!(transform(&stage, bone), [0.0, 1.0, 0.0]);
    assert_eq!(transform(&stage, constraint), [0.0, 2.0, 0.0]);
    let jaw = |stage: &Stage| stage.model.read(face).any_number("JawDrop");
    assert_eq!(jaw(&stage), Some(0.5));

    // What the track moved goes back to rest once, and is a script's from then on.
    animator.stop(track, 0.0);
    animator.advance(0.1);
    pose(&mut stage, &animator);
    assert_eq!(transform(&stage, bone), [0.0; 3]);
    assert_eq!(jaw(&stage), Some(0.0));
    let own = Value::CFrame(CFrame::from_position([3.0, 0.0, 0.0]));
    stage.model.set(bone, "Transform", own).unwrap();
    pose(&mut stage, &animator);
    assert_eq!(transform(&stage, bone), [3.0, 0.0, 0.0]);
}

#[test]
fn a_clip_moves_a_taller_rig_further() {
    let mut animator = Animator::new();
    let track = animator.load(Rc::new(hold("Head", 1.0)));
    animator.play(track, 0.0, 1.0, 1.0);
    assert_eq!(animator.pose()["Head"].translation[1], 1.0);
    animator.hip_height = Some(3.0);
    assert_eq!(animator.pose()["Head"].translation[1], 1.5);
}

#[test]
fn a_looped_clip_of_one_pose_is_held_and_another_stops() {
    for looped in [true, false] {
        let mut clip = hold("Head", 1.0);
        clip.length = 0.0;
        clip.looped = looped;
        let mut animator = Animator::new();
        let track = animator.load(Rc::new(clip));
        animator.play(track, 0.0, 1.0, 1.0);
        for _ in 0..10 {
            animator.advance(0.1);
        }
        assert_eq!(animator.track(track).unwrap().playing, looped);
        assert_eq!(animator.pose().is_empty(), !looped);
    }
}

#[test]
fn a_track_waits_for_its_clip_and_then_plays_from_where_it_was_put() {
    let mut animator = Animator::new();
    let track = animator.load(Rc::new(Clip::empty("later")));
    animator.track_mut(track).unwrap().wait_for_clip();
    animator.play(track, 0.1, 1.0, 1.0);
    for _ in 0..10 {
        assert_eq!(animator.advance(0.1), vec![]);
    }
    let waiting = animator.track_mut(track).unwrap();
    assert!(waiting.playing && waiting.time == 0.0 && waiting.weight == 1.0);
    waiting.seek(0.5);
    waiting.set_clip(Rc::new(hold("Head", 1.0)));
    animator.advance(0.25);
    assert_eq!(animator.track(track).unwrap().time, 0.75);
    assert_eq!(animator.pose().len(), 1);
}

#[test]
fn a_track_that_follows_reports_each_marker_once() {
    let mut clip = hold("Head", 1.0);
    for time in [0.0, 0.3, 0.5] {
        clip.markers.push(placewright_rig::Marker {
            time,
            name: "Step".to_owned(),
            value: None,
        });
    }
    let mut animator = Animator::new();
    let track = animator.load(Rc::new(clip));
    let heard = |events: Vec<(_, TrackEvent)>| events.into_iter().map(|(_, e)| e).collect();
    // The other side's track is a little way in when this one hears of it.
    animator.track_mut(track).unwrap().follow(true, 0.05);
    let events: Vec<_> = heard(animator.advance(0.1));
    assert_eq!(events, [TrackEvent::Reached(0)]);
    // Put forward over a marker, then back over it.
    animator.track_mut(track).unwrap().follow(true, 0.35);
    let events: Vec<_> = heard(animator.advance(0.01));
    assert_eq!(events, [TrackEvent::Reached(1)]);
    animator.track_mut(track).unwrap().follow(true, 0.25);
    let events: Vec<_> = heard(animator.advance(0.2));
    assert_eq!(events, []);
    let events: Vec<_> = heard(animator.advance(0.1));
    assert_eq!(events, [TrackEvent::Reached(2)]);
    assert!(animator.track_mut(track).unwrap().follow(false, 0.6));
}

#[test]
fn a_clip_written_as_a_sequence_reads_back_the_same() {
    let mut stage = Stage::new();
    for name in ["idle", "walk", "jump"] {
        let clip = support::clip(&format!("placewright://animations/{name}"));
        let sequence = build_sequence(&mut stage.model, &clip).unwrap();
        let (back, report) = read_clip(&stage.model, sequence);
        assert_eq!(report, Default::default());
        assert_eq!(back.length, clip.length);
        assert_eq!(back.looped, clip.looped);
        assert_eq!(back.priority, clip.priority);
        assert_eq!(
            back.joints().collect::<Vec<_>>(),
            clip.joints().collect::<Vec<_>>()
        );
        for step in 0..20 {
            let time = clip.length * f64::from(step) / 20.0;
            let theirs: BTreeMap<_, _> = back.pose_at(time).collect();
            for (joint, pose) in clip.pose_at(time) {
                let other = theirs[joint];
                let same = pose.rotation.iter().zip(other.rotation);
                let turned: f64 = same.map(|(a, b)| a * b).sum();
                assert!(turned.abs() > 0.99999, "{name} {joint} at {time}");
            }
        }
    }
}
