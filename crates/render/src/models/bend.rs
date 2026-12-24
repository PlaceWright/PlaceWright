//! Bending custom meshes to where their bones are, on the device: what its shaders are
//! told, and the box round what comes of it.

use placewright_mesh::{Frame, Mesh, Pose};

use crate::device::make::{bind, buffer_of};
use crate::models::held::HeldMesh;
use crate::{Model, Transform};

/// Floats one bone is told in: three rows of four.
pub(super) const BONE_FLOATS: usize = 12;

/// What bends a mesh, made ready for the device.
#[derive(Clone, Debug)]
pub(crate) struct Bend {
    /// For each corner its four bones, two bytes each, then its shares of them.
    pub shares: Vec<u8>,
    /// The box round what each bone moves with the mesh as it was made, if it moves
    /// anything.
    pub boxes: Vec<Option<[[f32; 3]; 2]>>,
}

impl Bend {
    /// `from` has the mesh's vertex that each corner is.
    pub fn new(mesh: &Mesh, from: &[u32]) -> Bend {
        let mut shares = Vec::with_capacity(from.len() * 16);
        for vertex in from {
            let of = mesh.weights.get(*vertex as usize).copied();
            let of = of.unwrap_or([(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]);
            for (bone, _) in of {
                // One the mesh has not moves nothing, as on the processor.
                let bone = usize::from(bone).min(mesh.bones.len()) as u16;
                shares.extend(bone.to_le_bytes());
            }
            for (_, share) in of {
                let share = (share.clamp(0.0, 1.0) * 65535.0).round() as u16;
                shares.extend(share.to_le_bytes());
            }
        }
        let mut boxes: Vec<Option<[[f32; 3]; 2]>> = vec![None; mesh.bones.len()];
        for (vertex, of) in mesh.vertices.iter().zip(&mesh.weights) {
            for (bone, _) in of.iter().filter(|(_, share)| *share > 0.0) {
                let Some(room) = boxes.get_mut(usize::from(*bone)) else {
                    continue;
                };
                let [low, high] = room.get_or_insert([vertex.position; 2]);
                for axis in 0..3 {
                    low[axis] = low[axis].min(vertex.position[axis]);
                    high[axis] = high[axis].max(vertex.position[axis]);
                }
            }
        }
        Bend { shares, boxes }
    }

    /// A box that holds the mesh with its bones so: every corner is somewhere between
    /// where its bones would each have it.
    pub fn bounds(&self, moved: &[Frame]) -> Option<([f32; 3], [f32; 3])> {
        let mut round: Option<([f32; 3], [f32; 3])> = None;
        for (own, bone) in self.boxes.iter().zip(moved) {
            let Some([low, high]) = own else {
                continue;
            };
            let (mut from, mut to) = (bone.position, bone.position);
            for row in 0..3 {
                for axis in 0..3 {
                    let ends = [low, high].map(|end| bone.rotation[row][axis] * end[axis]);
                    from[row] += ends[0].min(ends[1]);
                    to[row] += ends[0].max(ends[1]);
                }
            }
            let (all_low, all_high) = round.get_or_insert((from, to));
            for axis in 0..3 {
                all_low[axis] = all_low[axis].min(from[axis]);
                all_high[axis] = all_high[axis].max(to[axis]);
            }
        }
        round
    }
}

/// Adds the bones to what the shaders are told, and one that moves nothing after them.
pub(super) fn tell(bones: &mut Vec<f32>, moved: &[Frame]) {
    for bone in moved.iter().chain([&Frame::IDENTITY]) {
        for (row, place) in bone.rotation.iter().zip(bone.position) {
            bones.extend(row);
            bones.push(place);
        }
    }
}

/// Where a model has its bones, as the mesh takes it.
pub(super) fn pose_of(model: &Model, stretch: [f32; 3]) -> Pose {
    let frame = |bone: &Transform| Frame {
        position: bone.position,
        rotation: bone.rotation,
    };
    Pose {
        bones: model
            .pose
            .iter()
            .map(|(name, bone)| (name.clone(), frame(bone)))
            .collect(),
        scale: stretch,
        face: model.face.clone(),
    }
}

/// The bones of a frame on the device, and what is bound to bend each mesh by them.
pub(super) struct Bones {
    pub layout: wgpu::BindGroupLayout,
    buffer: wgpu::Buffer,
    /// How many floats the buffer has room for.
    room: usize,
    /// How often the buffer has been made anew: a mesh's group is made again after.
    made: u64,
    /// The shares of a mesh that is not bent.
    none: wgpu::Buffer,
    /// What is bound for such a mesh.
    unbent: wgpu::BindGroup,
}

fn storage(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
    buffer_of(device, label, size as u64, usage)
}

fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shares: &wgpu::Buffer,
    bones: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let bound = [shares.as_entire_binding(), bones.as_entire_binding()];
    bind(device, "bones", layout, bound)
}

impl Bones {
    pub fn new(device: &wgpu::Device) -> Bones {
        let entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let entries = [entry(0), entry(1)];
        let layout = crate::device::make::group_layout(device, "bones", &entries);
        let room = 32 * BONE_FLOATS;
        let buffer = storage(device, "bones", room * 4);
        let none = storage(device, "no bones", 16);
        Bones {
            unbent: group(device, &layout, &none, &buffer),
            layout,
            buffer,
            room,
            made: 0,
            none,
        }
    }

    /// Sends a frame's bones, and readies what is bound for the meshes they bend.
    pub fn send<'m>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bones: &[f32],
        meshes: impl Iterator<Item = &'m mut HeldMesh>,
    ) {
        if bones.len() > self.room {
            self.room = bones.len().next_power_of_two();
            self.buffer = storage(device, "bones", self.room * 4);
            self.made += 1;
            self.unbent = group(device, &self.layout, &self.none, &self.buffer);
        }
        for mesh in meshes {
            let Some(bend) = &mut mesh.bend else {
                continue;
            };
            if bend.bound.as_ref().map(|(made, _)| *made) != Some(self.made) {
                let bound = group(device, &self.layout, &bend.shares, &self.buffer);
                bend.bound = Some((self.made, bound));
            }
        }
        if !bones.is_empty() {
            queue.write_buffer(&self.buffer, 0, &crate::device::make::bytes(bones));
        }
    }

    /// What is bound to draw a mesh.
    pub fn bound<'a>(&'a self, mesh: &'a HeldMesh) -> &'a wgpu::BindGroup {
        let bend = mesh.bend.as_ref().and_then(|bend| bend.bound.as_ref());
        bend.map_or(&self.unbent, |(_, bound)| bound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_mesh::{Bone, Vertex};

    /// Two corners, a stud apart along X, each moved by a bone of its own.
    fn arm() -> Mesh {
        let vertex = |x: f32| Vertex {
            position: [x, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            ..Default::default()
        };
        let bone = |name: &str, x: f32| Bone {
            name: name.to_owned(),
            parent: None,
            rest: Frame {
                position: [x, 0.0, 0.0],
                ..Frame::IDENTITY
            },
        };
        Mesh {
            vertices: vec![vertex(0.0), vertex(1.0), vertex(0.5)],
            triangles: vec![[0, 1, 2]],
            lesser: Vec::new(),
            face: Vec::new(),
            bones: vec![bone("a", 0.0), bone("b", 1.0)],
            weights: vec![
                [(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)],
                [(1, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)],
                [(0, 0.5), (1, 0.5), (0, 0.0), (0, 0.0)],
            ],
        }
    }

    #[test]
    fn the_box_round_a_bent_mesh_holds_every_corner_of_it() {
        let mesh = arm();
        let turned = Frame {
            position: [3.0, 2.0, 0.0],
            rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        };
        let pose = Pose {
            bones: vec![("b".into(), turned)],
            scale: [1.0; 3],
            ..Pose::default()
        };
        let bend = Bend::new(&mesh, &[0, 1, 2]);
        let (low, high) = bend.bounds(&mesh.moved(&pose)).unwrap();
        for vertex in mesh.posed(&pose).vertices {
            for axis in 0..3 {
                assert!(vertex.position[axis] >= low[axis] - 1e-5);
                assert!(vertex.position[axis] <= high[axis] + 1e-5);
            }
        }
    }

    #[test]
    fn a_corner_is_told_its_bones_and_its_shares() {
        let bend = Bend::new(&arm(), &[2]);
        let halves: Vec<u16> = bend
            .shares
            .chunks(2)
            .map(|two| u16::from_le_bytes([two[0], two[1]]))
            .collect();
        assert_eq!(halves, [0, 1, 0, 0, 32768, 32768, 0, 0]);
    }

    #[test]
    fn a_bone_is_told_as_the_rows_that_place_a_point() {
        let mut told = Vec::new();
        let bone = Frame {
            position: [1.0, 2.0, 3.0],
            ..Frame::IDENTITY
        };
        tell(&mut told, &[bone]);
        assert_eq!(told.len(), 2 * BONE_FLOATS);
        assert_eq!(told[..8], [1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 2.0]);
    }
}
