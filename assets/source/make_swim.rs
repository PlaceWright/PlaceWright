//! Writes the two swimming clips into the folder it is given. From the repo root:
//!
//! ```text
//! cargo run -p placewright-rig --example make_swim -- assets/animations
//! ```
//!
//! `swim.anim` is a breaststroke, made for a body the character controller lays along
//! the way it swims: the top of the rig leads and its front faces down. `swimidle.anim`
//! treads water upright. Each is a few poses written by hand for the default rig, below,
//! and a smooth closed curve through them. Original work: the poses were posed by eye
//! from what a stroke looks like, and nothing is traced or converted from another
//! animation.
#![allow(clippy::disallowed_methods)] // Writes the clips; the crate reads no files.

use std::fmt::Write as _;
use std::path::PathBuf;

/// Seconds between the keyframes written: close enough that the straight blend between
/// two is not seen.
const KEY_STEP: f64 = 0.05;

/// One arm and one leg at a moment of the cycle, in degrees, for the right side. The
/// left is its mirror image.
#[derive(Clone, Copy)]
struct Limbs {
    /// The part of the cycle gone by, 0 to 1.
    at: f64,
    /// Raised forward, turned in, and out to the side.
    shoulder: [f64; 3],
    elbow: f64,
    wrist: f64,
    /// Drawn up forward, turned in, and out to the side.
    hip: [f64; 3],
    knee: f64,
    ankle: f64,
    /// How far the chest arches back and the head looks up.
    chest: f64,
    head: f64,
}

/// The stroke: the arms stretch ahead, sweep out and back, fold under the chest and
/// shoot forward, while the legs draw up and apart and then whip together.
const STROKE: [Limbs; 6] = [
    Limbs {
        at: 0.0,
        shoulder: [130.0, 0.0, 34.0],
        elbow: 14.0,
        wrist: 0.0,
        hip: [28.0, 0.0, 30.0],
        knee: -46.0,
        ankle: -28.0,
        chest: 2.0,
        head: 14.0,
    },
    Limbs {
        at: 0.2,
        shoulder: [68.0, 8.0, 62.0],
        elbow: 34.0,
        wrist: 0.0,
        hip: [20.0, 0.0, 20.0],
        knee: -42.0,
        ankle: -32.0,
        chest: 4.0,
        head: 22.0,
    },
    Limbs {
        at: 0.35,
        shoulder: [38.0, 14.0, 46.0],
        elbow: 30.0,
        wrist: 5.0,
        hip: [14.0, 0.0, 8.0],
        knee: -42.0,
        ankle: -34.0,
        chest: 8.0,
        head: 32.0,
    },
    Limbs {
        at: 0.5,
        shoulder: [50.0, 34.0, 32.0],
        elbow: 72.0,
        wrist: 5.0,
        hip: [18.0, 0.0, 6.0],
        knee: -50.0,
        ankle: -30.0,
        chest: 8.0,
        head: 36.0,
    },
    Limbs {
        at: 0.65,
        shoulder: [76.0, 30.0, 24.0],
        elbow: 74.0,
        wrist: 0.0,
        hip: [34.0, 0.0, 15.0],
        knee: -62.0,
        ankle: -22.0,
        chest: 5.0,
        head: 30.0,
    },
    Limbs {
        at: 0.82,
        shoulder: [110.0, 10.0, 18.0],
        elbow: 40.0,
        wrist: 0.0,
        hip: [38.0, 0.0, 26.0],
        knee: -60.0,
        ankle: -22.0,
        chest: 2.0,
        head: 18.0,
    },
];

/// Treading water: the chest leans forward over the water, the forearms scull before
/// it and the legs pedal. The left side is half a cycle behind the right.
const TREAD: [Limbs; 4] = [
    Limbs {
        at: 0.0,
        shoulder: [48.0, 34.0, 46.0],
        elbow: 44.0,
        wrist: 0.0,
        hip: [58.0, 0.0, 10.0],
        knee: -62.0,
        ankle: -8.0,
        chest: -24.0,
        head: 20.0,
    },
    Limbs {
        at: 0.25,
        shoulder: [54.0, 26.0, 56.0],
        elbow: 32.0,
        wrist: 6.0,
        hip: [40.0, 0.0, 14.0],
        knee: -30.0,
        ankle: -14.0,
        chest: -22.0,
        head: 18.0,
    },
    Limbs {
        at: 0.5,
        shoulder: [50.0, 32.0, 54.0],
        elbow: 40.0,
        wrist: 0.0,
        hip: [14.0, 0.0, 12.0],
        knee: -34.0,
        ankle: -20.0,
        chest: -24.0,
        head: 20.0,
    },
    Limbs {
        at: 0.75,
        shoulder: [44.0, 40.0, 42.0],
        elbow: 54.0,
        wrist: -6.0,
        hip: [30.0, 0.0, 8.0],
        knee: -78.0,
        ankle: -20.0,
        chest: -22.0,
        head: 18.0,
    },
];

/// A clip to write.
struct Clip {
    name: &'static str,
    about: &'static str,
    length: f64,
    priority: &'static str,
    speed: Option<f64>,
    poses: &'static [Limbs],
    /// How far through the cycle the left side is ahead of the right.
    left_ahead: f64,
    /// How far the chest turns from side to side.
    sway: f64,
}

const CLIPS: [Clip; 2] = [
    Clip {
        name: "swim",
        about: "One breaststroke, along the top of the rig with its front down.",
        length: 1.0,
        priority: "Movement",
        speed: Some(11.5),
        poses: &STROKE,
        left_ahead: 0.0,
        sway: 0.0,
    },
    Clip {
        name: "swimidle",
        about: "Treading water, upright.",
        length: 3.0,
        priority: "Movement",
        speed: None,
        poses: &TREAD,
        left_ahead: 0.5,
        sway: 6.0,
    },
];

/// The value of a closed smooth curve through the poses at a part of the cycle.
fn curve(poses: &[Limbs], phase: f64, value: impl Fn(&Limbs) -> f64) -> f64 {
    let count = poses.len();
    let phase = phase.rem_euclid(1.0);
    // Pose `i`, counted round the cycle, and when it is.
    let pose = |i: usize| {
        let turns = (i / count) as f64 - 1.0;
        (poses[i % count].at + turns, value(&poses[i % count]))
    };
    let next = (count..=2 * count)
        .find(|&i| pose(i).0 > phase)
        .expect("a pose of the next cycle follows");
    let slope = |i: usize| {
        let ((t0, v0), (t1, v1)) = (pose(i - 1), pose(i + 1));
        (v1 - v0) / (t1 - t0)
    };
    let ((t0, v0), (t1, v1)) = (pose(next - 1), pose(next));
    let span = t1 - t0;
    let s = (phase - t0) / span;
    let (s2, s3) = (s * s, s * s * s);
    (2.0 * s3 - 3.0 * s2 + 1.0) * v0
        + (s3 - 2.0 * s2 + s) * span * slope(next - 1)
        + (-2.0 * s3 + 3.0 * s2) * v1
        + (s3 - s2) * span * slope(next)
}

fn row(out: &mut String, part: &str, angles: [f64; 3]) {
    let [x, y, z] = angles.map(|n| if n.abs() < 0.005 { 0.0 } else { n });
    let _ = writeln!(out, "  {part:<14} rot {x:.2} {y:.2} {z:.2}");
}

fn text(clip: &Clip) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "placewright-animation 1\n\n# Made by assets/source/make_swim.rs; change that, not this.\n#\n# {}\n\nname {}\nlength {}\nlooped true\npriority {}\n",
        clip.about, clip.name, clip.length, clip.priority
    );
    if let Some(speed) = clip.speed {
        let _ = writeln!(out, "authored-speed {speed}");
    }
    let _ = writeln!(out, "authored-hip-height 2.191");
    let keys = (clip.length / KEY_STEP).round() as u32;
    for key in 0..=keys {
        let time = f64::from(key) * KEY_STEP;
        let phase = (time / clip.length).fract();
        let _ = write!(out, "\nat {time:.2}\n");
        let both = |value: fn(&Limbs) -> f64| curve(clip.poses, phase, value);
        let sway = clip.sway * (std::f64::consts::TAU * phase).sin();
        row(&mut out, "UpperTorso", [both(|p| p.chest), sway, 0.0]);
        row(&mut out, "Head", [both(|p| p.head), -sway, 0.0]);
        for (side, sign, ahead) in [("Left", -1.0, clip.left_ahead), ("Right", 1.0, 0.0)] {
            let at = |value: &dyn Fn(&Limbs) -> f64| curve(clip.poses, phase + ahead, value);
            // Mirrored: a turn about the way across is the same, the others opposite.
            let joint = |of: fn(&Limbs) -> [f64; 3]| {
                [
                    at(&|p| of(p)[0]),
                    sign * at(&|p| of(p)[1]),
                    sign * at(&|p| of(p)[2]),
                ]
            };
            let hinge = |of: fn(&Limbs) -> f64| [at(&of), 0.0, 0.0];
            row(&mut out, &format!("{side}UpperArm"), joint(|p| p.shoulder));
            row(&mut out, &format!("{side}LowerArm"), hinge(|p| p.elbow));
            row(&mut out, &format!("{side}Hand"), hinge(|p| p.wrist));
            row(&mut out, &format!("{side}UpperLeg"), joint(|p| p.hip));
            row(&mut out, &format!("{side}LowerLeg"), hinge(|p| p.knee));
            row(&mut out, &format!("{side}Foot"), hinge(|p| p.ankle));
        }
    }
    out
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder to write to"));
    for clip in &CLIPS {
        let path = folder.join(clip.name).with_extension("anim");
        std::fs::write(&path, text(clip)).expect("the clip is written");
    }
}
