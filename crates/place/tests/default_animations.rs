//! Plays the default R15 animations of the Roblox avatar on our default rig, to check
//! that animations made in Studio for an R15 character work on it.
//!
//! The files are Roblox's and are never in the repo: the test reads them from the
//! folder `PLACEWRIGHT_ROBLOX_ANIMATIONS` names, and without it prints a note and
//! passes. Nothing about their contents is
//! written here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, Value};
use placewright_place::read_animation_file;
use placewright_rig::{bundled, joints, Animator, TrackEvent};

const STEP: f64 = 1.0 / 60.0;

const FILES: [&str; 18] = [
    "walk",
    "run",
    "idle1",
    "idle2",
    "jump",
    "fall",
    "climb",
    "sit",
    "swim",
    "swimidle",
    "toolnone",
    "toolslash",
    "toollunge",
    "wave",
    "point",
    "cheer",
    "laugh",
    "dance1",
];

fn cframe(model: &DataModel, id: placewright_core::InstanceId, name: &str) -> CFrame {
    match model.get(id, name) {
        Ok(Value::CFrame(cframe)) => cframe,
        other => panic!("{name} is {other:?}"),
    }
}

fn near(a: &CFrame, b: &CFrame) -> bool {
    let rows = a.rotation.iter().flatten().zip(b.rotation.iter().flatten());
    a.position
        .iter()
        .zip(b.position)
        .all(|(x, y)| (x - y).abs() < 1e-3)
        && rows.into_iter().all(|(x, y)| (x - y).abs() < 1e-3)
}

/// Plays one file on a rig of its own. Gives what there is to say about it and what
/// was wrong with it.
fn play(folder: &Path, name: &str) -> (String, Vec<String>) {
    let mut said = String::new();
    let mut failures = Vec::new();
    let rig = bundled::default_rig().unwrap();
    let bytes = match std::fs::read(folder.join(format!("{name}.rbxm"))) {
        Ok(bytes) => bytes,
        Err(error) => {
            failures.push(format!("{name}: cannot read: {error}"));
            return (said, failures);
        }
    };
    let classes = placewright_testkit::places::classes();
    let (clip, report) = match read_animation_file(&bytes, &classes) {
        Ok(read) => (read.clip, read.report),
        Err(error) => {
            failures.push(format!("{name}: {error}"));
            return (said, failures);
        }
    };
    let (matched, unmatched): (Vec<_>, BTreeSet<_>) = {
        let all: Vec<String> = clip.joints().map(|j| j.to_string()).collect();
        let unmatched = all
            .iter()
            .filter(|j| rig.joint_of(j).is_none())
            .cloned()
            .collect();
        (
            all.into_iter()
                .filter(|j| rig.joint_of(j).is_some())
                .collect(),
            unmatched,
        )
    };
    let _ = writeln!(
        said,
        "{name}: {:.3} s, looped {}, {}, {} joints of ours, {} poses of no joint of ours, {} markers, left out {:?}",
        clip.length,
        clip.looped,
        clip.priority.name(),
        matched.len(),
        unmatched.len(),
        clip.markers.len(),
        report.ignored_classes,
    );
    if matched.is_empty() {
        failures.push(format!("{name}: moves no joint of ours"));
        return (said, failures);
    }

    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let character = rig.build(&mut model).unwrap();
    model.set_parent(character, Some(workspace)).unwrap();
    let root = model
        .find_first_child(character, "HumanoidRootPart")
        .unwrap()
        .unwrap();
    model
        .set(
            root,
            "CFrame",
            Value::CFrame(CFrame::from_position([0.0, 3.0, 0.0])),
        )
        .unwrap();
    model.take_pending();

    let looped = clip.looped;
    let length = clip.length;
    let mut animator = Animator::new();
    let track = animator.load(Rc::new(clip));
    animator.play(track, 0.0, 1.0, 1.0);
    let steps = ((length * if looped { 2.5 } else { 1.0 }) / STEP).ceil() as usize + 30;
    let mut posed = joints::Posed::default();
    let mut events: BTreeMap<&str, usize> = BTreeMap::new();
    let mut farthest = 0.0f32;
    let mut problem = None;
    for step in 0..steps {
        for (_, event) in animator.advance(STEP) {
            let label = match event {
                TrackEvent::DidLoop => "loop",
                TrackEvent::Stopped => "stopped",
                TrackEvent::Ended => "ended",
                TrackEvent::Reached(_) => "marker",
            };
            *events.entry(label).or_default() += 1;
        }
        let pose = animator.pose();
        if let Some((part, _)) = pose.iter().find(|(_, p)| {
            !p.rotation
                .iter()
                .chain(&p.translation)
                .all(|n| n.is_finite())
        }) {
            problem = Some(format!("step {step}: {part} is not a number"));
            break;
        }
        joints::apply_pose(
            &mut model,
            character,
            &pose,
            &animator.numbers(),
            &mut posed,
        );
        joints::assemble(&mut model);
        let base = cframe(&model, root, "CFrame");
        for joint in joints::joints_under(&model, character) {
            let held = cframe(&model, joint.part1, "CFrame");
            let from = cframe(&model, joint.part0, "CFrame");
            let wanted = from
                .times(&joint.c0)
                .times(&joint.transform)
                .times(&joint.c1.inverse());
            if !near(&held, &wanted) {
                problem = Some(format!("step {step}: a joint came apart"));
            }
            let away: f32 = held
                .position
                .iter()
                .zip(base.position)
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f32>()
                .sqrt();
            farthest = farthest.max(away);
        }
        if problem.is_some() {
            break;
        }
    }
    let _ = writeln!(
        said,
        "    played {steps} steps: {events:?}, farthest part {farthest:.2} studs from the root"
    );
    if let Some(problem) = problem {
        failures.push(format!("{name}: {problem}"));
    }
    if farthest > 6.0 {
        failures.push(format!(
            "{name}: a part went {farthest:.2} studs from the root"
        ));
    }
    if looped && events.get("loop").copied().unwrap_or(0) < 2 {
        failures.push(format!("{name}: looped but did not loop twice"));
    }
    if !looped && (events.get("stopped") != Some(&1) || events.get("ended") != Some(&1)) {
        failures.push(format!("{name}: did not stop and end once: {events:?}"));
    }
    if looped != animator.track(track).unwrap().playing {
        failures.push(format!("{name}: playing at the end is not {looped}"));
    }
    (said, failures)
}

#[test]
fn the_default_r15_animations_play_on_our_rig() {
    let Some(folder) = std::env::var_os("PLACEWRIGHT_ROBLOX_ANIMATIONS").map(PathBuf::from) else {
        println!("SKIPPED: PLACEWRIGHT_ROBLOX_ANIMATIONS names no folder");
        return;
    };
    // Each file is played on a thread of its own; what they say is kept in the files' order.
    let played: Vec<(String, Vec<String>)> = std::thread::scope(|scope| {
        let threads: Vec<_> = FILES
            .iter()
            .map(|name| {
                let folder = &folder;
                scope.spawn(move || play(folder, name))
            })
            .collect();
        threads
            .into_iter()
            .zip(FILES)
            .map(|(thread, name)| match thread.join() {
                Ok(played) => played,
                Err(_) => (String::new(), vec![format!("{name}: panicked")]),
            })
            .collect()
    });
    let mut failures = Vec::new();
    for (said, failed) in played {
        print!("{said}");
        failures.extend(failed);
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
