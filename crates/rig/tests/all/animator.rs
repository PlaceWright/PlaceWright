//! Playback: fading, mixing by weight and priority, looping and ending.

use std::rc::Rc;

use placewright_rig::{Animator, Clip, JointPose, Priority, TrackEvent, DEFAULT_FADE};

/// A clip that holds joint `A` at a turn about X and a height, for a second.
fn hold(name: &str, degrees: f64, height: f64, looped: bool, priority: &str) -> Rc<Clip> {
    let text = format!(
        "placewright-animation 1\nname {name}\nlength 1\nlooped {looped}\npriority {priority}\n\
         at 0\n A rot {degrees} 0 0 pos 0 {height} 0\nat 1\n A rot {degrees} 0 0 pos 0 {height} 0\n"
    );
    Rc::new(Clip::parse(&text).unwrap())
}

/// The turn about X in degrees, and the height, of joint `A`.
fn pose_of(animator: &Animator) -> Option<(f64, f64)> {
    let pose = animator.pose();
    let a = pose.get("A")?;
    let degrees = 2.0 * a.rotation[0].atan2(a.rotation[3]).to_degrees();
    Some((degrees, a.translation[1]))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_track_fades_in_over_the_time_given() {
    let mut animator = Animator::new();
    let track = animator.load(hold("a", 40.0, 2.0, true, "Core"));
    assert_eq!(pose_of(&animator), None);
    animator.play(track, 0.2, 1.0, 1.0);
    assert!(animator.track(track).unwrap().playing);
    assert_eq!(animator.track(track).unwrap().weight, 0.0);

    animator.advance(0.05);
    let (degrees, height) = pose_of(&animator).unwrap();
    assert!(near(animator.track(track).unwrap().weight, 0.25));
    // A quarter of the way from the rest pose.
    assert!(near(height, 0.5));
    assert!((degrees - 10.0).abs() < 0.3, "{degrees}");

    animator.advance(0.15);
    assert!(near(animator.track(track).unwrap().weight, 1.0));
    let (degrees, height) = pose_of(&animator).unwrap();
    assert!(near(degrees, 40.0) && near(height, 2.0));
    animator.advance(1.0);
    assert!(near(animator.track(track).unwrap().weight, 1.0));
}

#[test]
fn a_track_fades_out_then_ends() {
    let mut animator = Animator::new();
    let track = animator.load(hold("a", 40.0, 2.0, true, "Core"));
    animator.play(track, 0.0, 1.0, 1.0);
    assert_eq!(animator.track(track).unwrap().weight, 1.0);

    assert!(animator.stop(track, 0.2));
    assert!(!animator.stop(track, 0.2), "it stops once");
    assert!(!animator.track(track).unwrap().playing);
    assert_eq!(animator.advance(0.1), vec![]);
    assert!(near(pose_of(&animator).unwrap().1, 1.0));
    assert_eq!(animator.advance(0.1), vec![(track, TrackEvent::Ended)]);
    assert_eq!(pose_of(&animator), None);
    assert_eq!(animator.advance(0.1), vec![], "it ends once");
}

#[test]
fn two_tracks_at_half_weight_give_the_pose_between() {
    let mut animator = Animator::new();
    let low = animator.load(hold("a", 20.0, 1.0, true, "Core"));
    let high = animator.load(hold("b", 60.0, 3.0, true, "Core"));
    animator.play(low, 0.0, 0.5, 1.0);
    animator.play(high, 0.0, 0.5, 1.0);
    let (degrees, height) = pose_of(&animator).unwrap();
    assert!(near(height, 2.0));
    assert!((degrees - 40.0).abs() < 1e-6, "{degrees}");

    // Weights that add up to more than one are shares of the whole.
    animator.adjust_weight(low, 1.0, 0.0);
    animator.adjust_weight(high, 3.0, 0.0);
    assert!(near(pose_of(&animator).unwrap().1, 2.5));

    // One track at half weight shares the joint with the rest pose.
    animator.stop(high, 0.0);
    animator.adjust_weight(low, 0.5, 0.0);
    assert!(near(pose_of(&animator).unwrap().1, 0.5));
}

#[test]
fn a_higher_priority_hides_a_lower_one_as_far_as_its_weight_goes() {
    for (name, priority) in [
        ("Idle", Priority::Idle),
        ("Movement", Priority::Movement),
        ("Action", Priority::Action),
        ("Action4", Priority::Action4),
    ] {
        assert_eq!(Priority::from_name(name), Some(priority));
        assert!(priority > Priority::Core);
    }
    assert!(Priority::Core < Priority::Idle && Priority::Idle < Priority::Movement);
    assert!(Priority::Movement < Priority::Action && Priority::Action < Priority::Action2);

    let mut animator = Animator::new();
    let idle = animator.load(hold("idle", 0.0, 1.0, true, "Idle"));
    let walk = animator.load(hold("walk", 0.0, 3.0, true, "Movement"));
    let core = animator.load(hold("core", 0.0, 100.0, true, "Core"));
    animator.play(idle, 0.0, 1.0, 1.0);
    animator.play(core, 0.0, 1.0, 1.0);
    assert!(near(pose_of(&animator).unwrap().1, 1.0), "Idle hides Core");

    // Fading in over a lower track: the lower one fills what the higher leaves.
    animator.play(walk, 0.2, 1.0, 1.0);
    animator.advance(0.05);
    assert!(near(pose_of(&animator).unwrap().1, 0.25 * 3.0 + 0.75 * 1.0));
    animator.advance(0.15);
    assert!(near(pose_of(&animator).unwrap().1, 3.0));

    // A track's priority can be changed while it plays.
    animator.track_mut(idle).unwrap().priority = Priority::Action;
    assert!(near(pose_of(&animator).unwrap().1, 1.0));
}

#[test]
fn a_looped_track_wraps_round_and_says_so() {
    let mut animator = Animator::new();
    let track = animator.load(hold("a", 0.0, 0.0, true, "Core"));
    animator.play(track, 0.0, 1.0, 1.0);
    assert_eq!(animator.advance(0.75), vec![]);
    assert_eq!(animator.advance(0.5), vec![(track, TrackEvent::DidLoop)]);
    assert!(near(animator.track(track).unwrap().time, 0.25));
    assert!(animator.track(track).unwrap().playing);

    // Twice the speed, and backwards.
    animator.adjust_speed(track, -2.0);
    assert_eq!(animator.advance(0.25), vec![(track, TrackEvent::DidLoop)]);
    assert!(near(animator.track(track).unwrap().time, 0.75));
}

#[test]
fn a_track_that_does_not_loop_holds_its_end_and_fades_out() {
    let mut animator = Animator::new();
    let track = animator.load(hold("a", 0.0, 2.0, false, "Action"));
    animator.play(track, 0.0, 1.0, 1.0);
    assert_eq!(animator.advance(0.9), vec![]);
    assert_eq!(animator.advance(0.2), vec![(track, TrackEvent::Stopped)]);
    let state = animator.track(track).unwrap();
    assert!(!state.playing);
    assert_eq!(state.time, 1.0);
    // The last pose holds while it fades, from the next call on.
    assert!(near(pose_of(&animator).unwrap().1, 2.0));
    assert_eq!(animator.advance(DEFAULT_FADE / 2.0), vec![]);
    assert!(near(pose_of(&animator).unwrap().1, 1.0));
    assert_eq!(
        animator.advance(DEFAULT_FADE),
        vec![(track, TrackEvent::Ended)]
    );

    // Played again, it starts from the beginning.
    animator.play(track, 0.0, 1.0, 1.0);
    assert_eq!(animator.track(track).unwrap().time, 0.0);
    assert!(near(pose_of(&animator).unwrap().1, 2.0));
}

#[test]
fn a_removed_track_moves_nothing() {
    let mut animator = Animator::new();
    let track = animator.load(hold("a", 0.0, 2.0, true, "Core"));
    animator.play(track, 0.0, 1.0, 1.0);
    animator.remove(track);
    assert_eq!(pose_of(&animator), None);
    assert!(animator.track(track).is_none());
    assert_eq!(JointPose::blend(&[]), JointPose::REST);
}
