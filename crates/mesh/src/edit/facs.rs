//! The poses of a face, as `EditableMesh` has them: one for each `FacsActionUnit`, and
//! corrective ones for two or three of those together.

use std::collections::HashMap;

use super::bones::sound;
use super::{EditMesh, Id, Kind, Outcome};
use crate::{FacePose, Frame, FACE_CONTROLS};

/// The controls of a pose in the order they are kept in, if there is such a pose.
fn sorted(controls: &[u8]) -> Outcome<Vec<u8>> {
    let mut sorted = controls.to_vec();
    sorted.sort_unstable();
    let named: Option<Vec<&str>> = sorted
        .iter()
        .map(|control| FACE_CONTROLS.get(usize::from(*control)).copied())
        .collect();
    let named = named.ok_or("there is no such FacsActionUnit")?;
    if controls.len() == 1 {
        return Ok(sorted);
    }
    if !matches!(controls.len(), 2 | 3) || sorted.windows(2).any(|two| two[0] == two[1]) {
        return Err("a corrective pose is of 2 or 3 different FacsActionUnits".to_owned());
    }
    let has = |side: &str| named.iter().any(|name| name.starts_with(side));
    if has("Left") && has("Right") {
        return Err("a corrective pose cannot be of both a left and a right unit".to_owned());
    }
    Ok(sorted)
}

impl EditMesh {
    fn virtual_bone(&self, id: Id) -> Outcome<u32> {
        if !self.bone(id)?.is_virtual {
            return Err(format!("{} is not a virtual bone", id.told()));
        }
        self.number(id, Kind::Bone)
    }

    /// Sets where each bone of a pose goes, in place of what the pose was. One of no
    /// bones is no pose.
    pub fn set_face_pose(&mut self, controls: &[u8], bones: &[(Id, Frame)]) -> Outcome<()> {
        let controls = sorted(controls)?;
        let mut pose: Vec<(u32, Frame)> = Vec::with_capacity(bones.len());
        for (bone, frame) in bones {
            let number = self.virtual_bone(*bone)?;
            if pose.iter().any(|(other, _)| *other == number) {
                return Err(format!("{} is there twice", bone.told()));
            }
            pose.push((number, sound(*frame)?));
        }
        if pose.is_empty() {
            self.face.remove(&controls);
        } else {
            self.face.insert(controls, pose);
        }
        Ok(())
    }

    /// Sets where one bone goes in the pose of a control, and leaves the others.
    pub fn set_face_bone(&mut self, control: u8, bone: Id, frame: Frame) -> Outcome<()> {
        let (controls, frame) = (sorted(&[control])?, sound(frame)?);
        let number = self.virtual_bone(bone)?;
        let pose = self.face.entry(controls).or_default();
        match pose.iter_mut().find(|(other, _)| *other == number) {
            Some((_, old)) => *old = frame,
            None => pose.push((number, frame)),
        }
        Ok(())
    }

    /// The bones of a pose, with where each goes; none for one that is not set.
    pub fn face_pose(&self, controls: &[u8]) -> Outcome<Vec<(Id, Frame)>> {
        let pose = self.face.get(&sorted(controls)?);
        let bones = pose.into_iter().flatten();
        let named = bones.map(|(bone, frame)| (Id::new(Kind::Bone, *bone), *frame));
        Ok(named.collect())
    }

    /// The controls of every pose there is.
    pub fn faces_posed(&self) -> impl Iterator<Item = &[u8]> {
        self.face.keys().map(Vec::as_slice)
    }

    /// Takes a bone out of every pose.
    pub(super) fn leave_face(&mut self, bone: u32) {
        self.face.retain(|_, pose| {
            pose.retain(|(other, _)| *other != bone);
            !pose.is_empty()
        });
    }

    // ----- To and from a mesh -----

    /// The poses as a mesh has them, given which of its bones each of ours is.
    pub(super) fn face_poses(&self, place: &HashMap<u32, u16>) -> Vec<FacePose> {
        let of = |(controls, pose): (&Vec<u8>, &Vec<(u32, Frame)>)| FacePose {
            controls: controls.clone(),
            bones: pose
                .iter()
                .filter_map(|(bone, frame)| Some((*place.get(bone)?, *frame)))
                .collect(),
        };
        self.face.iter().map(of).collect()
    }

    /// Takes the poses of a mesh, given the number of each of its bones. What moves
    /// a face is virtual.
    pub(super) fn take_poses(&mut self, poses: &[FacePose], bones: &[u32]) {
        for pose in poses {
            let mut taken = Vec::new();
            for (bone, frame) in &pose.bones {
                let Some(number) = bones.get(usize::from(*bone)) else {
                    continue;
                };
                if let Some(bone) = self.bones.get_mut(*number) {
                    bone.is_virtual = true;
                }
                taken.push((*number, *frame));
            }
            if let (Ok(controls), false) = (sorted(&pose.controls), taken.is_empty()) {
                self.face.insert(controls, taken);
            }
        }
    }
}
