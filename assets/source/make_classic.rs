//! Writes the clips of the older character of six parts into the folder it is given.
//! From the repo root:
//!
//! ```text
//! cargo run -p placewright-rig --example make_classic -- assets/animations/classic
//! ```
//!
//! Each is made from our own clip of the same name for the default rig. An arm or a leg
//! of one stiff part points the way the bent one goes from its top to its hand or foot;
//! the body turns as the chest does, about the hips; and where the feet stand on the
//! ground the body goes up or down until the lower one does.
#![allow(clippy::disallowed_methods)] // Writes the clips; the crate reads no files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use placewright_core::value::CFrame;
use placewright_rig::{bundled, Clip, Easing, JointPose, Rig};

type Error = Box<dyn std::error::Error>;

/// The clips whose feet stand on the ground.
const STANDS: [&str; 9] = [
    "idle", "walk", "wave", "point", "dance", "dance2", "dance3", "laugh", "cheer",
];
/// The clips that go over what the legs do: they move an arm alone.
const ARM_ALONE: [&str; 3] = ["toolnone", "toolslash", "toollunge"];
/// The stiff limbs: each with the first and the last part of the one with joints, and
/// how far its top is from the middle of that first part.
const LIMBS: [(&str, &str, &str, f32); 4] = [
    ("Left Arm", "LeftUpperArm", "LeftHand", 0.419),
    ("Right Arm", "RightUpperArm", "RightHand", 0.419),
    ("Left Leg", "LeftUpperLeg", "LeftFoot", 0.471),
    ("Right Leg", "RightUpperLeg", "RightFoot", 0.471),
];

fn main() -> Result<(), Error> {
    let folder = std::env::args().nth(1).map(PathBuf::from);
    let folder = folder.ok_or("give the folder to write the clips into")?;
    let (modern, classic) = (bundled::default_rig()?, bundled::classic_rig()?);
    for (id, text) in bundled::CLIP_TEXTS {
        let name = id.trim_start_matches("placewright://animations/");
        if name.contains('/') {
            continue;
        }
        let text = convert(&modern, &classic, name, &Clip::parse(text)?)?;
        std::fs::write(folder.join(name).with_extension("anim"), text)?;
    }
    Ok(())
}

/// The text of the clip for the older body.
fn convert(modern: &Rig, classic: &Rig, name: &str, clip: &Clip) -> Result<String, Error> {
    // Every key of any joint is one of the whole body's, with its easing.
    let mut times: BTreeMap<u64, (f64, Easing)> = BTreeMap::new();
    for part in clip.joints() {
        for key in clip.keys(part).unwrap_or_default() {
            times.insert((key.time * 1e6) as u64, (key.time, key.easing));
        }
    }
    let mut out = format!(
        "placewright-animation 1\n\n# {name}, for the older body of six parts. Made by \
         assets/source/make_classic.rs.\n\nname {name}\nlength {}\nlooped {}\npriority {}\n",
        clip.length,
        clip.looped,
        clip.priority.name()
    );
    if let Some(speed) = clip.authored_speed {
        writeln!(out, "authored-speed {speed}")?;
    }
    for (time, easing) in times.into_values() {
        write!(out, "\nat {time}")?;
        if easing != Easing::Linear {
            write!(out, " {}", easing_name(easing))?;
        }
        out.push('\n');
        for (part, turned, moved) in pose(modern, classic, name, clip, time) {
            let [x, y, z] = turned;
            let part = part.replace(' ', "_");
            write!(out, "  {part:<9}  rot {x:.2} {y:.2} {z:.2}")?;
            if moved.iter().any(|n| n.abs() > 5e-4) {
                let [x, y, z] = moved;
                write!(out, "  pos {x:.3} {y:.3} {z:.3}")?;
            }
            out.push('\n');
        }
    }
    Ok(out.replace("-0.00 ", "0.00 ").replace("-0.00\n", "0.00\n"))
}

type Posed = Vec<(&'static str, [f64; 3], [f32; 3])>;

/// Each joint of the older body at a moment: the angles and the distance its joint has.
fn pose(modern: &Rig, classic: &Rig, name: &str, clip: &Clip, time: f64) -> Posed {
    let body = stand(modern, clip, time);
    let moves: BTreeSet<&str> = clip.joints().map(|part| &**part).collect();
    let mut out = Posed::new();
    let mut put = |part: &'static str, turned: CFrame| {
        let Some(joint) = classic.joint_of(part) else {
            return;
        };
        // Seen along the joint's own axes.
        let axes = classic.c0(joint).with_position([0.0; 3]);
        let seen = axes.inverse().times(&turned).times(&axes);
        let angles = seen.to_euler_xyz_radians().map(f64::to_degrees);
        out.push((part, angles, seen.position));
    };

    let alone = ARM_ALONE.contains(&name);
    let chest = turn_of(&body["UpperTorso"]);
    let torso = if alone { CFrame::IDENTITY } else { chest };
    let limbs = LIMBS.map(|(part, first, last, top)| {
        let first_at = body[first];
        let top = first_at.point_to_world([0.0, top, 0.0]);
        // Sitting is told by the thighs alone: a stiff leg lies along the seat.
        let end = if name == "sit" && part.ends_with("Leg") {
            first_at.point_to_world([0.0, -1.0, 0.0])
        } else {
            body[last].position
        };
        (
            part,
            first,
            towards([0, 1, 2].map(|axis| end[axis] - top[axis])),
        )
    });
    if !alone {
        // The body turns about the hips, which go where those of the other body go.
        let hips = body["LowerTorso"].point_to_world([0.0, -0.2, 0.0]);
        let raised = torso.vector_to_world([0.0, 1.0, 0.0]);
        let mut moved = [hips[0] + raised[0], 0.0, hips[2] + raised[2]];
        moved[1] = if STANDS.contains(&name) {
            // How far under the hips the lower of the two soles is.
            let sole = |side: f32, leg: &CFrame| {
                let hip = torso.vector_to_world([side, 0.0, 0.0])[1];
                let corner = |x: f32, z: f32| leg.vector_to_world([x, -2.0, z])[1];
                let corners = [(0.0, -0.5), (0.0, 0.5), (-side, -0.5), (-side, 0.5)];
                let lowest = corners.map(|(x, z)| corner(x, z));
                hip + lowest.into_iter().fold(f32::INFINITY, f32::min)
            };
            let lower = sole(-1.0, &limbs[2].2).min(sole(1.0, &limbs[3].2));
            raised[1] - 3.0 - lower
        } else {
            hips[1] - 2.191 + raised[1] - 1.0
        };
        put("Torso", torso.with_position(moved));
        let head = turn_of(&body["Head"]);
        put("Head", torso.inverse().times(&head));
    }
    for (part, first, limb) in limbs {
        if !alone || moves.contains(first) {
            put(part, torso.inverse().times(&limb));
        }
    }
    out
}

/// Where each part of the default rig is at a moment of the clip.
fn stand(rig: &Rig, clip: &Clip, time: f64) -> BTreeMap<String, CFrame> {
    let at = |name: &str| rig.part(name).map_or([0.0; 3], |part| part.position);
    let mut placed = BTreeMap::new();
    placed.insert(rig.root.clone(), CFrame::from_position(at(&rig.root)));
    for joint in &rig.joints {
        let parent = placed[&joint.parent];
        let moved = clip.sample(&joint.child, time);
        let moved = moved.map_or(CFrame::IDENTITY, |pose: JointPose| pose.to_cframe());
        let child = parent.times(&rig.c0(joint)).times(&moved);
        placed.insert(joint.child.clone(), child.times(&rig.c1(joint).inverse()));
    }
    placed
}

fn turn_of(frame: &CFrame) -> CFrame {
    frame.with_position([0.0; 3])
}

/// The shortest turn that takes a limb hanging down to that direction.
fn towards(direction: [f32; 3]) -> CFrame {
    let [x, y, z] = direction.map(f64::from);
    let length = (x * x + y * y + z * z).sqrt();
    // The axis is (0, -1, 0) cross the direction.
    let (axis, down) = ([-z, 0.0, x], (-y / length).clamp(-1.0, 1.0));
    if (axis[0] * axis[0] + axis[2] * axis[2]).sqrt() < 1e-6 * length {
        return CFrame::from_axis_angle([1.0, 0.0, 0.0], down.acos());
    }
    CFrame::from_axis_angle(axis.map(|n| n as f32), down.acos())
}

/// An easing as the clip format names it.
fn easing_name(easing: Easing) -> String {
    let mut name = String::new();
    for letter in format!("{easing:?}").chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push('-');
        }
        name.push(letter.to_ascii_lowercase());
    }
    name
}
