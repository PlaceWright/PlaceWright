//! The default clips: what they hold, and what the walk does to the feet.

mod support;

use placewright_core::Value;
use placewright_rig::{bundled, Clip, Easing, JointPose, Priority};
use support::{clip, Stage};

fn same(a: JointPose, b: JointPose) -> bool {
    let turn: f64 = a.rotation.iter().zip(b.rotation).map(|(x, y)| x * y).sum();
    let moved = a.translation.iter().zip(b.translation);
    turn.abs() > 1.0 - 1e-9 && moved.into_iter().all(|(x, y)| (x - y).abs() < 1e-9)
}

#[test]
fn each_clip_has_its_stated_length_loop_and_priority() {
    let stated = [
        (bundled::IDLE, "idle", 3.0, true, Priority::Idle),
        (bundled::WALK, "walk", 0.5, true, Priority::Movement),
        (bundled::JUMP, "jump", 0.3, false, Priority::Action),
        (bundled::FALL, "fall", 0.6, true, Priority::Action),
        (bundled::SWIM, "swim", 1.0, true, Priority::Movement),
        (
            bundled::SWIM_IDLE,
            "swimidle",
            3.0,
            true,
            Priority::Movement,
        ),
        (bundled::CLIMB, "climb", 0.6, true, Priority::Movement),
        (bundled::SIT, "sit", 3.0, true, Priority::Movement),
        (bundled::TOOL_NONE, "toolnone", 1.0, true, Priority::Action),
        (
            bundled::TOOL_SLASH,
            "toolslash",
            0.45,
            false,
            Priority::Action2,
        ),
        (
            bundled::TOOL_LUNGE,
            "toollunge",
            0.6,
            false,
            Priority::Action2,
        ),
        (bundled::WAVE, "wave", 1.9, false, Priority::Action),
        (bundled::POINT, "point", 1.6, false, Priority::Action),
        (bundled::DANCE, "dance", 1.6, true, Priority::Action),
        (bundled::DANCE_2, "dance2", 2.0, true, Priority::Action),
        (bundled::DANCE_3, "dance3", 1.2, true, Priority::Action),
        (bundled::LAUGH, "laugh", 2.4, false, Priority::Action),
        (bundled::CHEER, "cheer", 2.0, false, Priority::Action),
    ];
    assert_eq!(stated.len() * 2, bundled::CLIP_TEXTS.len());
    for (id, name, length, looped, priority) in stated {
        let clip = clip(id);
        assert_eq!(clip.name, name);
        assert_eq!(clip.length, length, "{name}");
        assert_eq!(clip.looped, looped, "{name}");
        assert_eq!(clip.priority, priority, "{name}");
        // The older character's is the same, for its own body.
        let other = support::clip(&id.replace("animations/", "animations/classic/"));
        assert_eq!(other.name, name);
        assert_eq!(other.length, length, "{name}");
        assert_eq!(other.looped, looped, "{name}");
        assert_eq!(other.priority, priority, "{name}");
        assert_eq!(other.authored_speed, clip.authored_speed, "{name}");
    }
    assert_eq!(clip(bundled::WALK).authored_speed, Some(16.0));
    assert_eq!(clip(bundled::SWIM).authored_speed, Some(11.5));
    assert_eq!(clip(bundled::IDLE).authored_speed, None);
}

#[test]
fn the_clips_move_only_joints_the_rig_has_and_never_the_root() {
    let (modern, classic) = (bundled::default_rig(), bundled::classic_rig());
    let (modern, classic) = (modern.unwrap(), classic.unwrap());
    for (id, clip) in bundled::clips().unwrap() {
        let older = id.contains("/classic/");
        let rig = if older { &classic } else { &modern };
        for part in clip.joints() {
            assert!(rig.joint_of(part).is_some(), "{id} moves {part}");
        }
    }
}

#[test]
fn a_looped_clip_ends_on_the_pose_it_starts_on() {
    for (id, clip) in bundled::clips().unwrap() {
        if !clip.looped {
            continue;
        }
        let names: Vec<_> = clip.joints().cloned().collect();
        for part in names {
            let first = clip.sample(&part, 0.0).unwrap();
            let last = clip.sample(&part, clip.length).unwrap();
            // The walk is written to two decimals of a degree.
            let turn: f64 = first
                .rotation
                .iter()
                .zip(last.rotation)
                .map(|(x, y)| x * y)
                .sum();
            assert!(turn.abs() > 1.0 - 1e-7, "{id} {part}");
            assert_eq!(first.translation, last.translation, "{id} {part}");
        }
    }
}

#[test]
fn the_jump_ends_on_the_falls_first_pose() {
    let (jump, fall) = (clip(bundled::JUMP), clip(bundled::FALL));
    let names: Vec<_> = fall.joints().cloned().collect();
    for part in names {
        let end = jump
            .sample(&part, jump.length)
            .expect("the jump moves it too");
        assert!(same(end, fall.sample(&part, 0.0).unwrap()), "{part}");
    }
}

#[test]
fn the_swim_strokes_both_sides_alike_and_treading_water_pedals() {
    // A breaststroke is its own mirror image; a tread is its own, half a cycle later.
    for (id, behind) in [(bundled::SWIM, 0.0), (bundled::SWIM_IDLE, 0.5)] {
        let clip = clip(id);
        for part in ["UpperArm", "LowerArm", "UpperLeg", "LowerLeg"] {
            for key in 0..20 {
                let time = clip.length * f64::from(key) / 20.0;
                let other = (time + clip.length * behind) % clip.length;
                let left = clip.sample(&format!("Left{part}"), other).unwrap();
                let right = clip.sample(&format!("Right{part}"), time).unwrap();
                let [x, y, z, w] = right.rotation;
                let mirrored = [x, -y, -z, w];
                let turn: f64 = left.rotation.iter().zip(mirrored).map(|(a, b)| a * b).sum();
                assert!(turn.abs() > 1.0 - 1e-6, "{id} {part} at {time}");
            }
        }
    }
    // The hands reach ahead of the head, along the top of the body, once a stroke, and
    // sweep back below it.
    let swim = clip(bundled::SWIM);
    let mut stage = Stage::new();
    let mut reach = |time: f64| {
        stage.pose(&swim, time);
        stage.cframe("RightHand").position[1] - stage.cframe("Head").position[1]
    };
    assert!(reach(0.0) > 0.0, "{}", reach(0.0));
    assert!(reach(0.4) < -0.3, "{}", reach(0.4));
}

#[test]
fn the_idle_does_not_move_the_legs() {
    let idle = clip(bundled::IDLE);
    for part in idle.joints() {
        assert!(!part.contains("Leg") && !part.contains("Foot"), "{part}");
        assert_ne!(&**part, "LowerTorso");
    }
}

#[test]
fn a_clip_gives_the_expected_pose_at_a_time() {
    let idle = clip(bundled::IDLE);
    // On a keyframe: exactly what the file says.
    let chest = idle.sample("UpperTorso", 1.5).unwrap();
    assert!(same(
        chest,
        JointPose::from_degrees([-1.5, 2.0, 0.0], [0.0, 0.03, 0.0])
    ));
    // Half way along an eased stretch is half way; a quarter is an eighth.
    let half = idle.sample("UpperTorso", 0.75).unwrap();
    assert!((half.translation[1] - 0.015).abs() < 1e-12);
    let quarter = idle.sample("UpperTorso", 0.375).unwrap();
    assert!((quarter.translation[1] - 0.03 * Easing::CubicInOut.apply(0.25)).abs() < 1e-12);
    assert!((Easing::CubicInOut.apply(0.25) - 0.0625).abs() < 1e-12);
    // Outside the clip the nearest keyframe holds, and an unknown joint is not moved.
    assert!(same(
        idle.sample("UpperTorso", 99.0).unwrap(),
        idle.sample("UpperTorso", 3.0).unwrap()
    ));
    assert!(idle.sample("LeftFoot", 1.0).is_none());

    // The jump throws the arms up: at 0.12 seconds the shoulder is turned 150 degrees.
    let jump = clip(bundled::JUMP);
    let arm = jump.sample("RightUpperArm", 0.12).unwrap();
    assert!(same(
        arm,
        JointPose::from_degrees([150.0, 0.0, 10.0], [0.0; 3])
    ));
}

#[test]
fn the_text_format_reads_keys_easing_and_errors() {
    let clip = Clip::parse(
        "placewright-animation 1\nname t\nlength 2\nat 0 constant\n A rot 0 90 0\n\
         at 1\n A pos 1 2 3\n B rot 10 0 0 pos 0 1 0\nat 2 # the end\n A\n",
    )
    .unwrap();
    assert_eq!(clip.keys("A").unwrap().len(), 3);
    assert_eq!(clip.keys("B").unwrap().len(), 1);
    // Constant easing holds until the next keyframe.
    let held = clip.sample("A", 0.99).unwrap();
    assert!(same(
        held,
        JointPose::from_degrees([0.0, 90.0, 0.0], [0.0; 3])
    ));
    assert_eq!(clip.sample("A", 1.5).unwrap().translation, [0.5, 1.0, 1.5]);
    assert!(!clip.looped);

    let fails = |body: &str| {
        let text = format!("placewright-animation 1\n{body}");
        Clip::parse(&text).unwrap_err().to_string()
    };
    assert_eq!(fails("name t\n"), "a clip needs a length above zero");
    assert_eq!(
        fails("length 1\nat 0\nat 0\n"),
        "line 4: a keyframe must come after the one before it"
    );
    assert_eq!(
        fails("length 1\nat 2\n"),
        "the last keyframe is after the end of the clip"
    );
    assert_eq!(
        fails("length 1\nat 0 bouncy\n"),
        "line 3: unknown easing `bouncy`"
    );
    assert_eq!(
        fails("length 1\npriority High\n"),
        "line 3: unknown priority `High`"
    );
    assert_eq!(
        fails("length 1\nat 0\n A rot 1 2\n"),
        "line 4: an angle expected"
    );
}

/// Where a foot is at a time in the walk, with the root part at its rest place, so
/// the ground is Y = 0 and forward is -Z.
fn foot(stage: &mut Stage, walk: &Clip, name: &str, time: f64) -> ([f32; 3], f32) {
    stage.pose(walk, time);
    let at = stage.cframe(name);
    (at.position, at.rotation[1][1])
}

#[test]
fn a_planted_foot_moves_back_at_the_walk_speed() {
    // Tolerances: the speed of a planted foot over any 1/120 second is within 5% of
    // the authored 16 studs a second, and over the whole stance within 1%; the sole
    // stays within 0.02 studs of the ground and within 2 degrees of flat.
    let walk = clip(bundled::WALK);
    let speed = walk.authored_speed.unwrap();
    let mut stage = Stage::new();
    let resting = stage.rig.part("LeftFoot").unwrap().position[1];
    // Each foot is down for 0.15 of the cycle: the left from 0, the right from half.
    let stance = walk.length * 0.15;
    for (name, start) in [("LeftFoot", 0.0), ("RightFoot", walk.length / 2.0)] {
        let steps = 12;
        let dt = stance / f64::from(steps);
        let mut last = foot(&mut stage, &walk, name, start).0;
        let first = last;
        for step in 1..=steps {
            let time = start + dt * f64::from(step);
            let (at, up) = foot(&mut stage, &walk, name, time);
            let back = f64::from(at[2] - last[2]) / dt;
            assert!(
                (back - speed).abs() < speed * 0.05,
                "{name} at {time}: {back}"
            );
            // The foot's centre is as far above its sole as when the rig stands.
            assert!(
                (at[1] - resting).abs() < 0.02,
                "{name} at {time}: height {}",
                at[1]
            );
            assert!(up > 2f32.to_radians().cos(), "{name} at {time}: tilted");
            last = at;
        }
        let whole = f64::from(last[2] - first[2]) / stance;
        assert!((whole - speed).abs() < speed * 0.01, "{name}: {whole}");
    }
}

#[test]
fn the_walk_never_has_both_feet_down_and_lifts_each_clear() {
    let walk = clip(bundled::WALK);
    let mut stage = Stage::new();
    let resting = stage.rig.part("LeftFoot").unwrap().position[1];
    let mut highest = 0f32;
    for step in 0..100 {
        let time = walk.length * f64::from(step) / 100.0;
        let left = foot(&mut stage, &walk, "LeftFoot", time).0[1];
        let right = foot(&mut stage, &walk, "RightFoot", time).0[1];
        assert!(
            left.min(right) > resting - 0.02,
            "a foot is under the ground at {time}"
        );
        assert!(
            left.max(right) > resting + 0.15,
            "both feet are down at {time}"
        );
        highest = highest.max(left);
    }
    assert!(highest > 0.45, "the swinging foot lifts only to {highest}");
}

#[test]
fn every_easing_starts_at_the_start_and_ends_at_the_end() {
    use placewright_rig::Easing;
    let source = "placewright-animation 1\nlength 1\nat 0 elastic-out\n  Head pos 0 0 0\nat 1 bounce-in-out\n  Head pos 0 0 1\n";
    let clip = placewright_rig::Clip::parse(source).unwrap();
    let keys = clip.keys("Head").unwrap();
    assert_eq!(keys[0].easing, Easing::ElasticOut);
    assert_eq!(keys[1].easing, Easing::BounceInOut);
    for easing in [
        Easing::Linear,
        Easing::CubicIn,
        Easing::CubicOut,
        Easing::CubicInOut,
        Easing::ElasticIn,
        Easing::ElasticOut,
        Easing::ElasticInOut,
        Easing::BounceIn,
        Easing::BounceOut,
        Easing::BounceInOut,
    ] {
        assert!(easing.apply(0.0).abs() < 1e-9, "{easing:?}");
        assert!((easing.apply(1.0) - 1.0).abs() < 1e-9, "{easing:?}");
    }
    // An elastic out passes its end before it settles.
    assert!((0..100).any(|i| Easing::ElasticOut.apply(f64::from(i) / 100.0) > 1.0));
}

#[test]
fn a_dance_and_a_cheer_keep_both_feet_on_the_ground() {
    for id in [
        bundled::DANCE,
        bundled::DANCE_2,
        bundled::DANCE_3,
        bundled::CHEER,
    ] {
        let clip = clip(id);
        let mut stage = Stage::new();
        for key in 0..=20 {
            let time = clip.length * f64::from(key) / 20.0;
            stage.pose(&clip, time);
            for foot in ["LeftFoot", "RightFoot"] {
                let [x, y, z] = stage.cframe(foot).position;
                // Where the rest pose has it.
                assert!((y - 0.156).abs() < 0.05, "{id} {foot} at {time}: {y}");
                assert!(
                    (x.abs() - 0.498).abs() < 0.03 && z.abs() < 0.08,
                    "{id} {foot} at {time}: {x} {z}"
                );
            }
        }
    }
}

#[test]
fn an_older_character_walks_and_dances_on_the_ground() {
    // The lowest corner of its two legs is on the ground, and neither leg leaves the
    // body by more than the step it takes.
    for id in [
        bundled::classic::IDLE,
        bundled::classic::WALK,
        bundled::classic::DANCE,
        bundled::classic::CHEER,
    ] {
        let clip = clip(id);
        let mut stage = Stage::of(bundled::classic_rig().unwrap());
        for key in 0..=40 {
            stage.pose(&clip, clip.length * f64::from(key) / 40.0);
            let mut lowest = f32::INFINITY;
            for leg in ["Left Leg", "Right Leg"] {
                let at = stage.cframe(leg);
                for corner in 0..8 {
                    let side = |bit: i32| if corner & bit == 0 { -0.5 } else { 0.5 };
                    let corner = [side(1), 2.0 * side(2), side(4)];
                    lowest = lowest.min(at.point_to_world(corner)[1]);
                }
            }
            assert!(lowest.abs() < 0.08, "{id} at key {key}: {lowest}");
        }
    }
    // The two legs of the walk swing against each other.
    let walk = clip(bundled::classic::WALK);
    let mut stage = Stage::of(bundled::classic_rig().unwrap());
    let mut apart = |time: f64| {
        stage.pose(&walk, time);
        stage.cframe("Left Leg").position[2] - stage.cframe("Right Leg").position[2]
    };
    let (first, second) = (apart(0.0), apart(0.25));
    assert!(
        (first + second).abs() < 0.01 && first.abs() > 0.2,
        "{first} {second}"
    );
}

#[test]
fn an_older_characters_joints_are_in_the_part_above_and_turned() {
    let stage = Stage::of(bundled::classic_rig().unwrap());
    let shoulder = stage
        .model
        .find_first_child(stage.part("Torso"), "Right Shoulder");
    let shoulder = shoulder.unwrap().expect("the shoulder is in the torso");
    let Ok(Value::CFrame(c0)) = stage.model.get(shoulder, "C0") else {
        panic!("no C0");
    };
    assert!(support::close(c0.position, [1.0, 0.5, 0.0], 1e-6));
    // About its own Z the arm swings forward.
    assert!(support::close(c0.back_vector(), [1.0, 0.0, 0.0], 1e-6));
    let arm = stage.cframe("Right Arm");
    assert!(support::close(arm.position, [1.5, 3.0, 0.0], 1e-5));
    assert!(support::close(arm.up_vector(), [0.0, 1.0, 0.0], 1e-6));
}

#[test]
fn a_default_animation_of_the_platform_has_one_of_ours() {
    for (theirs, ours) in [
        ("rbxassetid://507765644", bundled::CLIMB),
        ("http://www.roblox.com/asset/?id=2506281703", bundled::SIT),
        ("rbxassetid://180435571", bundled::classic::IDLE),
        ("rbxassetid://180426354", bundled::classic::WALK),
    ] {
        assert_eq!(bundled::replacement(theirs), Some(ours));
    }
    assert_eq!(bundled::replacement("rbxassetid://1"), None);
}
