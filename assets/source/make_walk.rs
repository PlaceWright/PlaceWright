//! Writes the walk clip to standard output. From the repo root:
//!
//! ```text
//! cargo run -p placewright-rig --example make_walk > assets/animations/walk.anim
//! ```
//!
//! The walk carries the body at 16 studs a second, so while a foot is on the ground
//! it has to move backwards under the body at exactly that speed. This places each
//! ankle along such a path and solves the hip and the knee for it, from the leg
//! lengths of the default rig. Everything else is a few sine waves in step with the
//! legs. Original work; nothing is traced or converted from another animation.

use std::f64::consts::{PI, TAU};

use placewright_rig::bundled;

/// Seconds for one cycle of two steps.
const LENGTH: f64 = 0.5;
/// Studs a second the cycle is made for.
const SPEED: f64 = 16.0;
/// Seconds between keyframes: close enough that a planted foot, which turns three
/// joints at once, stays on the ground between them. A half cycle is a whole number
/// of them, so both legs are keyed alike.
const KEY_STEP: f64 = 0.0125;
/// The part of a cycle one foot spends on the ground.
const STANCE: f64 = 0.15;
/// How far the pelvis sits below its rest height on average, and how far it bobs.
const DROP: f64 = 0.12;
const BOB: f64 = 0.05;
/// How high the ankle lifts in the swing, in studs.
const LIFT: f64 = 0.45;

/// The leg of the default rig, in studs.
struct Leg {
    hip_height: f64,
    upper: f64,
    lower: f64,
    ankle_height: f64,
}

/// A curve from `from` to `to` that leaves and arrives with the given slopes.
fn hermite(from: f64, to: f64, slope: f64, s: f64) -> f64 {
    let (s2, s3) = (s * s, s * s * s);
    (2.0 * s3 - 3.0 * s2 + 1.0) * from
        + (s3 - 2.0 * s2 + s) * slope
        + (-2.0 * s3 + 3.0 * s2) * to
        + (s3 - s2) * slope
}

/// How far below its rest height the pelvis is: lowest in the middle of each stance.
fn pelvis(phase: f64) -> f64 {
    -DROP - BOB * (TAU * (2.0 * phase - STANCE)).cos()
}

/// The hip, knee and ankle angles in degrees for one leg at a phase of 0 to 1, where
/// 0 is its foot touching down.
fn leg_angles(leg: &Leg, phase: f64) -> [f64; 3] {
    // Half the ground a foot covers in one stance. Forward is -Z.
    let reach = SPEED * LENGTH * STANCE / 2.0;
    // Where the ankle is, and how the foot is pitched: toes up is positive.
    let (z, y, pitch) = if phase < STANCE {
        let s = phase / STANCE;
        (-reach + 2.0 * reach * s, leg.ankle_height, 0.0)
    } else {
        let s = (phase - STANCE) / (1.0 - STANCE);
        let z = hermite(reach, -reach, 5.0, s);
        let y = leg.ankle_height + LIFT * (PI * s.powf(0.7)).sin();
        let pitch = if s < 0.55 {
            -40.0 * (PI * s / 0.55).sin()
        } else {
            12.0 * (PI * (s - 0.55) / 0.45).sin()
        };
        (z, y, pitch)
    };

    // The two-bone solve, in the plane the leg swings in.
    // The bob repeats every half cycle, so it is the same at either leg's phase.
    let hip_y = leg.hip_height + pelvis(phase);
    let (forward, down) = (-z, hip_y - y);
    let distance = forward.hypot(down).min((leg.upper + leg.lower) * 0.995);
    let to_ankle = forward.atan2(down);
    let (a, b) = (leg.upper, leg.lower);
    let at_hip = ((a * a + distance * distance - b * b) / (2.0 * a * distance)).acos();
    let at_knee = ((a * a + b * b - distance * distance) / (2.0 * a * b)).acos();
    let hip = (to_ankle + at_hip).to_degrees();
    let knee = -(PI - at_knee).to_degrees();
    [hip, knee, pitch - hip - knee]
}

fn main() {
    let rig = bundled::default_rig().expect("the default rig reads");
    let pivot = |joint: &str| {
        let joint = rig.joints.iter().find(|j| j.name == joint);
        f64::from(joint.expect("the rig has the joint").pivot[1])
    };
    let (hip, knee, ankle) = (pivot("LeftHip"), pivot("LeftKnee"), pivot("LeftAnkle"));
    let leg = Leg {
        hip_height: hip,
        upper: hip - knee,
        lower: knee - ankle,
        ankle_height: ankle - f64::from(rig.lowest()),
    };

    println!("placewright-animation 1");
    println!();
    println!("# Made by assets/source/make_walk.rs; change that, not this.");
    println!("#");
    println!("# One cycle of two steps at {SPEED} studs a second. At this scale it is a run:");
    println!("# each foot is down for {STANCE} of the cycle and moves back under the body at");
    println!("# the authored speed while it is. The left foot lands at 0, the right half a");
    println!("# cycle later.");
    println!();
    println!("name walk");
    println!("length {LENGTH}");
    println!("looped true");
    println!("priority Movement");
    println!("authored-speed {SPEED}");
    println!("authored-hip-height 2.191");

    let keys = (LENGTH / KEY_STEP).round() as u32;
    for key in 0..=keys {
        let time = f64::from(key) * KEY_STEP;
        let phase = (time / LENGTH).fract();
        // How far forward the left leg is, -1 to 1: the arms and the chest follow it.
        let stride = (TAU * (phase - 0.9)).cos();
        let left = leg_angles(&leg, phase);
        let right = leg_angles(&leg, (phase + 0.5).fract());

        println!();
        println!("at {time:.4}");
        let row = |part: &str, rot: [f64; 3], pos: Option<f64>| {
            let [x, y, z] = rot.map(|n| if n.abs() < 0.005 { 0.0 } else { n });
            match pos {
                Some(up) => println!("  {part:<14} rot {x:.2} {y:.2} {z:.2}  pos 0 {up:.3} 0"),
                None => println!("  {part:<14} rot {x:.2} {y:.2} {z:.2}"),
            }
        };
        row("LowerTorso", [0.0; 3], Some(pelvis(phase)));
        row("UpperTorso", [-9.0, 8.0 * stride, 0.0], None);
        row("Head", [6.0, -6.0 * stride, 0.0], None);
        row("LeftUpperArm", [4.0 - 40.0 * stride, 0.0, -4.0], None);
        row("LeftLowerArm", [32.0 - 14.0 * stride, 0.0, 0.0], None);
        row("RightUpperArm", [4.0 + 40.0 * stride, 0.0, 4.0], None);
        row("RightLowerArm", [32.0 + 14.0 * stride, 0.0, 0.0], None);
        row("LeftUpperLeg", [left[0], 0.0, 0.0], None);
        row("LeftLowerLeg", [left[1], 0.0, 0.0], None);
        row("LeftFoot", [left[2], 0.0, 0.0], None);
        row("RightUpperLeg", [right[0], 0.0, 0.0], None);
        row("RightLowerLeg", [right[1], 0.0, 0.0], None);
        row("RightFoot", [right[2], 0.0, 0.0], None);
    }
}
