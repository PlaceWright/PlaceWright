//! A face that moves: where each of a mesh's virtual bones goes in each pose of a face,
//! and where they all go when a face is in several at once.
//!
//! What a pose is, is as [the public reference of
//! `EditableMesh`](https://create.roblox.com/docs/reference/engine/classes/EditableMesh)
//! has it. How poses mix is our own: the public pages say that they blend, and that a
//! corrective pose holds the difference two or three make together.

use crate::bytes::{float, Reader};
use crate::{Frame, MeshError};

/// What a face is moved by: the properties of `FaceControls`, each at the number the
/// `FacsActionUnit` of its name has.
pub const FACE_CONTROLS: [&str; 50] = [
    "ChinRaiserUpperLip",
    "ChinRaiser",
    "FlatPucker",
    "Funneler",
    "LowerLipSuck",
    "LipPresser",
    "LipsTogether",
    "MouthLeft",
    "MouthRight",
    "Pucker",
    "UpperLipSuck",
    "LeftCheekPuff",
    "LeftDimpler",
    "LeftLipCornerDown",
    "LeftLowerLipDepressor",
    "LeftLipCornerPuller",
    "LeftLipStretcher",
    "LeftUpperLipRaiser",
    "RightCheekPuff",
    "RightDimpler",
    "RightLipCornerDown",
    "RightLowerLipDepressor",
    "RightLipCornerPuller",
    "RightLipStretcher",
    "RightUpperLipRaiser",
    "JawDrop",
    "JawLeft",
    "JawRight",
    "Corrugator",
    "LeftBrowLowerer",
    "LeftOuterBrowRaiser",
    "LeftNoseWrinkler",
    "LeftInnerBrowRaiser",
    "RightBrowLowerer",
    "RightOuterBrowRaiser",
    "RightInnerBrowRaiser",
    "RightNoseWrinkler",
    "EyesLookDown",
    "EyesLookLeft",
    "EyesLookUp",
    "EyesLookRight",
    "LeftCheekRaiser",
    "LeftEyeUpperLidRaiser",
    "LeftEyeClosed",
    "RightCheekRaiser",
    "RightEyeUpperLidRaiser",
    "RightEyeClosed",
    "TongueDown",
    "TongueOut",
    "TongueUp",
];

/// One pose of a face: of one control, or the corrective pose of two or three of them
/// together.
#[derive(Clone, Debug, PartialEq)]
pub struct FacePose {
    /// The numbers of its [controls](FACE_CONTROLS), the lowest first.
    pub controls: Vec<u8>,
    /// The bones it moves, by their number in the mesh, each with where it goes from
    /// where it rests.
    pub bones: Vec<(u16, Frame)>,
}

/// A move, and a turn as an axis as long as its angle: numbers that can be added.
type Step = [f32; 6];

fn step_of(frame: &Frame) -> Step {
    let r = &frame.rotation;
    // As a quaternion, from its largest part, so that no part is lost.
    let parts = [
        1.0 + r[0][0] - r[1][1] - r[2][2],
        1.0 - r[0][0] + r[1][1] - r[2][2],
        1.0 - r[0][0] - r[1][1] + r[2][2],
        1.0 + r[0][0] + r[1][1] + r[2][2],
    ];
    let (xy, yz, zx) = (r[1][0] + r[0][1], r[2][1] + r[1][2], r[0][2] + r[2][0]);
    let (x, y, z) = (r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]);
    let rows = [
        [parts[0], xy, zx, x],
        [xy, parts[1], yz, y],
        [zx, yz, parts[2], z],
        [x, y, z, parts[3]],
    ];
    let mut most = 0;
    for part in 1..4 {
        if parts[part] > parts[most] {
            most = part;
        }
    }
    let [x, y, z, w] = rows[most];
    let side = if w < 0.0 { -1.0 } else { 1.0 };
    let half = (x * x + y * y + z * z).sqrt();
    let per = if half > 0.0 {
        side * 2.0 * half.atan2(w.abs()) / half
    } else {
        0.0
    };
    let [a, b, c] = frame.position;
    [a, b, c, x * per, y * per, z * per]
}

fn frame_of(step: &Step) -> Frame {
    let [a, b, c, x, y, z] = *step;
    let angle = (x * x + y * y + z * z).sqrt();
    let position = [a, b, c];
    if angle <= 1e-9 {
        return Frame {
            position,
            ..Frame::IDENTITY
        };
    }
    let [x, y, z] = [x, y, z].map(|n| n / angle);
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    Frame {
        position,
        rotation: [
            [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
            [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
            [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
        ],
    }
}

/// How far a face is in a pose, with each control as far as `shares` has it: as far as
/// all of its controls are at once.
fn share_of(pose: &FacePose, shares: &[f32; 50]) -> f32 {
    let of = |control: &u8| shares.get(usize::from(*control)).copied().unwrap_or(0.0);
    pose.controls.iter().map(of).product()
}

fn is_within(small: &FacePose, large: &FacePose) -> bool {
    small.controls.len() < large.controls.len()
        && small.controls.iter().all(|c| large.controls.contains(c))
}

/// What poses add to each of `bones` bones: for each pose the difference between where
/// it has a bone and where the poses of fewer of its controls together have it.
///
/// So a face wholly in a control's pose is just as that pose has it, and one wholly in
/// the two or three of a corrective pose just as that has it.
pub(crate) fn steps(
    poses: &[FacePose],
    controls: &[(u8, f32)],
    bones: usize,
) -> Vec<Option<Frame>> {
    let mut shares = [0.0; 50];
    for (control, share) in controls {
        if let Some(slot) = shares.get_mut(usize::from(*control)) {
            *slot = if share.is_finite() {
                share.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }
    let mut order: Vec<(&FacePose, f32)> = poses
        .iter()
        .map(|pose| (pose, share_of(pose, &shares)))
        .filter(|(_, share)| *share > 0.0)
        .collect();
    order.sort_by_key(|(pose, _)| pose.controls.len());

    let mut sums: Vec<Option<Step>> = vec![None; bones];
    // What each pose adds when a face is wholly in it. A pose within an active one is
    // active too, so its own is there already.
    let mut added: Vec<Vec<(u16, Step)>> = Vec::with_capacity(order.len());
    for (at, (pose, share)) in order.iter().enumerate() {
        let mut own: Vec<(u16, Step)> = Vec::with_capacity(pose.bones.len());
        for (bone, frame) in &pose.bones {
            let mut step = step_of(frame);
            for (fewer, theirs) in order[..at].iter().zip(&added) {
                let same = theirs.iter().filter(|(other, _)| other == bone);
                for (_, less) in same.filter(|_| is_within(fewer.0, pose)) {
                    for (n, less) in step.iter_mut().zip(less) {
                        *n -= less;
                    }
                }
            }
            if let Some(sum) = sums.get_mut(usize::from(*bone)) {
                let sum = sum.get_or_insert([0.0; 6]);
                for (n, more) in sum.iter_mut().zip(step) {
                    *n += more * share;
                }
            }
            own.push((*bone, step));
        }
        added.push(own);
    }
    let frames = sums.iter().map(|sum| sum.as_ref().map(frame_of));
    frames.collect()
}

/// What the poses of a face begin with, after all that a mesh file of version 4 has. The
/// layout is our own, for the meshes scripts make.
const MARK: &[u8] = b"placewright-face 1\n";

/// Bytes of one bone of a pose: its number, its turn and its place.
const BONE_BYTES: usize = 2 + 12 * 4;

/// Writes the poses of a face, if there are any: how many, then for each its controls
/// and its bones.
pub(crate) fn write(poses: &[FacePose], out: &mut Vec<u8>) {
    if poses.is_empty() {
        return;
    }
    out.extend(MARK);
    out.extend((poses.len() as u32).to_le_bytes());
    for pose in poses {
        out.push(pose.controls.len() as u8);
        out.extend(&pose.controls);
        out.extend((pose.bones.len() as u32).to_le_bytes());
        for (bone, frame) in &pose.bones {
            out.extend(bone.to_le_bytes());
            for number in frame.rotation.iter().flatten().chain(&frame.position) {
                out.extend(number.to_le_bytes());
            }
        }
    }
}

/// Reads the poses of a face where they are what comes next, for a mesh of so many
/// bones. What another program put there is left.
pub(crate) fn read(r: &mut Reader, bones: usize) -> Result<Vec<FacePose>, MeshError> {
    let is_ours = r.clone().take(MARK.len()).is_ok_and(|mark| mark == MARK);
    if !is_ours {
        return Ok(Vec::new());
    }
    r.take(MARK.len())?;
    let mut poses: Vec<FacePose> = Vec::new();
    for _ in 0..r.count()? {
        let count = usize::from(r.u8()?);
        let controls = r.take(count)?.to_vec();
        let known = |control: &u8| usize::from(*control) < FACE_CONTROLS.len();
        // In order and each once, the poses too, as they are written.
        let sound = (1..=3).contains(&count)
            && controls.iter().all(known)
            && controls.windows(2).all(|two| two[0] < two[1])
            && poses.last().is_none_or(|last| last.controls < controls);
        if !sound {
            return Err(MeshError::Damaged("a pose of its face is of nothing"));
        }
        let count = r.count()?;
        let mut moved = Vec::new();
        for record in r.items(count, BONE_BYTES)? {
            let bone = u16::from_le_bytes([record[0], record[1]]);
            let number = |at: usize| float(record, 2 + at * 4);
            let frame = Frame {
                rotation: [0, 1, 2].map(|row| [0, 1, 2].map(|column| number(row * 3 + column))),
                position: [9, 10, 11].map(number),
            };
            if usize::from(bone) >= bones || !frame.is_finite() {
                return Err(MeshError::Damaged("a pose of its face moves no bone"));
            }
            moved.push((bone, frame));
        }
        poses.push(FacePose {
            controls,
            bones: moved,
        });
    }
    Ok(poses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(axis: usize, degrees: f32, position: [f32; 3]) -> Frame {
        let mut step = [position[0], position[1], position[2], 0.0, 0.0, 0.0];
        step[3 + axis] = degrees.to_radians();
        frame_of(&step)
    }

    fn close(a: &Frame, b: &Frame) -> bool {
        let numbers = |f: &Frame| -> Vec<f32> {
            let turn = f.rotation.iter().flatten();
            turn.chain(&f.position).copied().collect()
        };
        let pairs = numbers(a).into_iter().zip(numbers(b));
        pairs.fold(0.0f32, |most, (a, b)| most.max((a - b).abs())) < 1e-4
    }

    fn pose(controls: &[u8], frame: Frame) -> FacePose {
        FacePose {
            controls: controls.to_vec(),
            bones: vec![(0, frame)],
        }
    }

    #[test]
    fn every_turn_is_the_same_as_a_step_and_back() {
        for axis in 0..3 {
            for degrees in [0.0, 0.01, 60.0, 130.0, 179.0, -91.0, -179.0] {
                let frame = turned(axis, degrees, [1.0, 2.0, 3.0]);
                let back = frame_of(&step_of(&frame));
                assert!(close(&frame, &back), "{axis} {degrees}: {back:?}");
            }
        }
    }

    #[test]
    fn a_control_part_way_moves_a_bone_part_way() {
        let jaw = [pose(&[25], turned(0, 40.0, [0.0, -2.0, 0.0]))];
        let half = steps(&jaw, &[(25, 0.5)], 2);
        assert!(close(&half[0].unwrap(), &turned(0, 20.0, [0.0, -1.0, 0.0])));
        assert_eq!(half[1], None);
        assert_eq!(steps(&jaw, &[(26, 1.0)], 1), [None]);
        let past = steps(&jaw, &[(25, 7.0)], 1)[0].unwrap();
        assert!(close(&past, &turned(0, 40.0, [0.0, -2.0, 0.0])));
    }

    #[test]
    fn a_corrective_pose_takes_the_place_of_what_its_controls_add_up_to() {
        let (a, b, c) = (
            turned(0, 30.0, [1.0, 0.0, 0.0]),
            turned(1, 20.0, [0.0, 1.0, 0.0]),
            turned(2, 10.0, [0.0, 0.0, 1.0]),
        );
        let two = turned(1, -50.0, [5.0, 0.0, 0.0]);
        let three = turned(0, 80.0, [0.0, 7.0, 0.0]);
        // In no order, as a file may have them.
        let poses = [
            pose(&[1, 2, 3], three),
            pose(&[1, 2], two),
            pose(&[1], a),
            pose(&[2], b),
            pose(&[3], c),
        ];
        let face = |controls: &[(u8, f32)]| steps(&poses, controls, 1)[0].unwrap();
        assert!(close(&face(&[(1, 1.0)]), &a));
        assert!(close(&face(&[(1, 1.0), (2, 1.0)]), &two));
        assert!(close(&face(&[(1, 1.0), (2, 1.0), (3, 1.0)]), &three));
        // With no corrective of the two they add up.
        assert_eq!(face(&[(1, 1.0), (3, 1.0)]).position, [1.0, 0.0, 1.0]);
        // Half in one of the two is half way to the corrective from the other.
        assert_eq!(face(&[(1, 1.0), (2, 0.5)]).position, [3.0, 0.0, 0.0]);
    }
}
