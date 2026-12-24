//! The skeleton of a mesh that is edited, and which bones move each vertex.

use std::collections::HashMap;

use super::{finite, EditMesh, Id, Kind, Outcome};
use crate::{Bone, Frame};

/// The most bones of a mesh, and that move one vertex.
const MOST_BONES: usize = 256;
const MOST_OF_A_VERTEX: usize = 4;

const LONGEST_NAME: usize = 100;

#[derive(Clone, Debug)]
pub(super) struct EditBone {
    name: String,
    /// The number of the bone it hangs from, 0 for none.
    parent: u32,
    rest: Frame,
    pub(super) is_virtual: bool,
}

/// What a bone is made with.
#[derive(Clone, Debug)]
pub struct NewBone {
    pub name: String,
    pub parent: Option<Id>,
    /// Where it is in the mesh's own space.
    pub rest: Frame,
    /// Whether only what moves a face may move it.
    pub is_virtual: bool,
}

pub(super) fn sound(frame: Frame) -> Outcome<Frame> {
    if frame.is_finite() {
        Ok(frame)
    } else {
        Err("a bone's CFrame must be finite".to_owned())
    }
}

impl EditMesh {
    pub fn add_bone(&mut self, bone: NewBone) -> Outcome<Id> {
        self.may_change()?;
        if self.bones.len() >= MOST_BONES {
            return Err(format!("a mesh has at most {MOST_BONES} bones"));
        }
        self.may_be_named(&bone.name, 0)?;
        let parent = match bone.parent {
            Some(parent) => self.number(parent, Kind::Bone)?,
            None => 0,
        };
        let made = EditBone {
            name: bone.name,
            parent,
            rest: sound(bone.rest)?,
            is_virtual: bone.is_virtual,
        };
        Ok(Id::new(Kind::Bone, self.bones.add(made)))
    }

    fn may_be_named(&self, name: &str, own: u32) -> Outcome<()> {
        if name.chars().count() > LONGEST_NAME {
            return Err(format!(
                "a bone's name has at most {LONGEST_NAME} characters"
            ));
        }
        let taken = |(number, bone): (u32, &EditBone)| number != own && bone.name == name;
        if self.bones.iter().any(taken) {
            return Err(format!("the mesh has a bone named {name} already"));
        }
        Ok(())
    }

    pub(super) fn bone(&self, id: Id) -> Outcome<&EditBone> {
        let number = self.number(id, Kind::Bone)?;
        Ok(self.bones.get(number).ok_or("the bone is gone")?)
    }

    fn bone_mut(&mut self, id: Id) -> Outcome<&mut EditBone> {
        let number = self.number(id, Kind::Bone)?;
        Ok(self.bones.get_mut(number).ok_or("the bone is gone")?)
    }

    pub fn bone_named(&self, name: &str) -> Outcome<Id> {
        let found = self.bones.iter().find(|(_, bone)| bone.name == name);
        let id = found.map(|(number, _)| Id::new(Kind::Bone, number));
        id.ok_or_else(|| format!("the mesh has no bone named {name}"))
    }

    pub fn bone_name(&self, id: Id) -> Outcome<String> {
        self.bone(id).map(|bone| bone.name.clone())
    }

    pub fn set_bone_name(&mut self, id: Id, name: &str) -> Outcome<()> {
        self.may_be_named(name, self.number(id, Kind::Bone)?)?;
        name.clone_into(&mut self.bone_mut(id)?.name);
        Ok(())
    }

    pub fn bone_rest(&self, id: Id) -> Outcome<Frame> {
        self.bone(id).map(|bone| bone.rest)
    }

    pub fn set_bone_rest(&mut self, id: Id, rest: Frame) -> Outcome<()> {
        self.bone_mut(id)?.rest = sound(rest)?;
        Ok(())
    }

    pub fn bone_is_virtual(&self, id: Id) -> Outcome<bool> {
        self.bone(id).map(|bone| bone.is_virtual)
    }

    pub fn set_bone_is_virtual(&mut self, id: Id, is_virtual: bool) -> Outcome<()> {
        self.bone_mut(id)?.is_virtual = is_virtual;
        if !is_virtual {
            self.leave_face(self.number(id, Kind::Bone)?);
        }
        Ok(())
    }

    /// The bone one hangs from.
    pub fn bone_parent(&self, id: Id) -> Outcome<Option<Id>> {
        let parent = self.bone(id)?.parent;
        Ok((parent != 0).then(|| Id::new(Kind::Bone, parent)))
    }

    pub fn set_bone_parent(&mut self, id: Id, parent: Option<Id>) -> Outcome<()> {
        let own = self.number(id, Kind::Bone)?;
        let parent = match parent {
            Some(parent) => self.number(parent, Kind::Bone)?,
            None => 0,
        };
        let mut up = parent;
        while let Some(bone) = self.bones.get(up) {
            if up == own {
                return Err("a bone cannot hang from itself".to_owned());
            }
            up = bone.parent;
        }
        self.bone_mut(id)?.parent = parent;
        Ok(())
    }

    /// Removes a bone. What hung from it hangs from what it hung from, and no vertex is
    /// moved by it.
    pub fn remove_bone(&mut self, id: Id) -> Outcome<()> {
        self.may_change()?;
        let own = self.number(id, Kind::Bone)?;
        let gone = self.bones.remove(own).ok_or("the bone is gone")?;
        self.leave_face(own);
        for number in self.bones.numbers().collect::<Vec<_>>() {
            if let Some(bone) = self.bones.get_mut(number).filter(|b| b.parent == own) {
                bone.parent = gone.parent;
            }
        }
        for number in self.vertices.numbers().collect::<Vec<_>>() {
            let Some(point) = self.vertices.get_mut(number) else {
                continue;
            };
            while let Some(at) = point.bones.iter().position(|bone| *bone == own) {
                point.bones.remove(at);
                if at < point.weights.len() {
                    point.weights.remove(at);
                }
            }
        }
        Ok(())
    }

    pub fn vertex_bones(&self, vertex: Id) -> Outcome<Vec<Id>> {
        let number = self.number(vertex, Kind::Vertex)?;
        let bones = self.vertices.get(number).map(|point| &point.bones);
        let ids = bones.into_iter().flatten().map(|n| Id::new(Kind::Bone, *n));
        Ok(ids.collect())
    }

    pub fn vertex_weights(&self, vertex: Id) -> Outcome<Vec<f32>> {
        let number = self.number(vertex, Kind::Vertex)?;
        let point = self.vertices.get(number);
        Ok(point.map(|point| point.weights.clone()).unwrap_or_default())
    }

    /// Says which bones move a vertex, each by nothing until its share is given.
    pub fn set_vertex_bones(&mut self, vertex: Id, bones: &[Id]) -> Outcome<()> {
        let number = self.number(vertex, Kind::Vertex)?;
        if bones.len() > MOST_OF_A_VERTEX {
            return Err(format!("a vertex has at most {MOST_OF_A_VERTEX} bones"));
        }
        let bones: Outcome<Vec<u32>> = bones
            .iter()
            .map(|id| self.number(*id, Kind::Bone))
            .collect();
        let bones = bones?;
        if let Some(point) = self.vertices.get_mut(number) {
            point.weights.resize(bones.len(), 0.0);
            point.bones = bones;
        }
        Ok(())
    }

    pub fn set_vertex_weights(&mut self, vertex: Id, weights: &[f32]) -> Outcome<()> {
        let number = self.number(vertex, Kind::Vertex)?;
        if weights
            .iter()
            .any(|share| !share.is_finite() || *share < 0.0)
        {
            return Err("a weight must be zero or more".to_owned());
        }
        if let Some(point) = self.vertices.get_mut(number) {
            if point.bones.len() != weights.len() {
                return Err(format!("the vertex has {} bones", point.bones.len()));
            }
            point.weights = weights.to_vec();
        }
        Ok(())
    }

    // ----- To and from a mesh -----

    /// The skeleton, a parent always before its children, and which of it each bone is.
    pub(super) fn skeleton(&self) -> (Vec<Bone>, HashMap<u32, u16>) {
        let (mut bones, mut place) = (Vec::new(), HashMap::new());
        let mut left: Vec<(u32, &EditBone)> = self.bones.iter().collect();
        while !left.is_empty() {
            let before = left.len();
            left.retain(|(number, bone)| {
                let parent = place.get(&bone.parent).map(|at: &u16| usize::from(*at));
                if parent.is_none() && bone.parent != 0 {
                    return true;
                }
                place.insert(*number, bones.len() as u16);
                bones.push(Bone {
                    name: bone.name.clone(),
                    parent,
                    rest: bone.rest,
                });
                false
            });
            if left.len() == before {
                break;
            }
        }
        (bones, place)
    }

    /// Takes a skeleton, and gives the number of each of its bones. Of two of one name
    /// the later is given another.
    pub(super) fn take_skeleton(&mut self, bones: &[Bone]) -> Vec<u32> {
        let mut numbers: Vec<u32> = Vec::with_capacity(bones.len());
        for (at, bone) in bones.iter().enumerate() {
            let taken = self.bones.values().any(|other| other.name == bone.name);
            let name = if taken {
                format!("{}_{at}", bone.name)
            } else {
                bone.name.clone()
            };
            let parent = bone.parent.and_then(|parent| numbers.get(parent));
            numbers.push(self.bones.add(EditBone {
                name,
                parent: parent.copied().unwrap_or(0),
                rest: bone.rest,
                is_virtual: false,
            }));
        }
        numbers
    }

    /// What moves a vertex, as a mesh has it: shares that add up to 1. One that nothing
    /// moves goes with the first bone.
    pub(super) fn influence(&self, vertex: u32, place: &HashMap<u32, u16>) -> [(u16, f32); 4] {
        let mut out = [(0, 0.0); 4];
        let point = self.vertices.get(vertex);
        let pairs = point
            .into_iter()
            .flat_map(|p| p.bones.iter().zip(&p.weights));
        for (slot, (bone, share)) in out.iter_mut().zip(pairs) {
            *slot = (place.get(bone).copied().unwrap_or(0), *share);
        }
        match finite([out.iter().map(|(_, share)| share).sum::<f32>()]) {
            Ok([whole]) if whole > 0.0 => out.map(|(bone, share)| (bone, share / whole)),
            _ => [(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)],
        }
    }
}
