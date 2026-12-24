//! Custom meshes and their images on the device.

use std::ops::Range;

use wgpu::util::DeviceExt;

use crate::device::make::{layers_of, write_patch};
use crate::models::bend::Bend;
use crate::{ModelMap, ModelMesh};

pub(super) struct HeldMesh {
    pub(super) id: u32,
    pub(super) vertices: wgpu::Buffer,
    pub(super) indices: wgpu::Buffer,
    pub(super) levels: Vec<Range<u32>>,
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
    pub(super) bends: Option<Box<placewright_mesh::Mesh>>,
    pub(super) bend: Option<HeldBend>,
}

/// What the device bends a mesh by.
pub(super) struct HeldBend {
    pub(super) bend: Bend,
    pub(super) shares: wgpu::Buffer,
    /// What is bound to bend it, and for which of the bones' buffers.
    pub(super) bound: Option<(u64, wgpu::BindGroup)>,
}

/// `bends` is whether the device bends it.
pub(super) fn hold_mesh(
    device: &wgpu::Device,
    id: u32,
    mesh: ModelMesh,
    bends: bool,
) -> Option<HeldMesh> {
    if mesh.indices.is_empty() {
        return None;
    }
    let buffer = |label, contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage,
        })
    };
    let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    Some(HeldMesh {
        id,
        vertices: buffer("model", &mesh.vertices, wgpu::BufferUsages::VERTEX),
        indices: buffer("model corners", &indices, wgpu::BufferUsages::INDEX),
        levels: mesh.levels,
        low: mesh.low,
        high: mesh.high,
        bends: mesh.bends,
        bend: mesh.bend.filter(|_| bends).map(|bend| HeldBend {
            shares: buffer("shares", &bend.shares, wgpu::BufferUsages::STORAGE),
            bend: Bend {
                shares: Vec::new(),
                ..bend
            },
            bound: None,
        }),
    })
}

pub(super) fn hold_map(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    map: &ModelMap,
) -> wgpu::TextureView {
    let (width, height) = map.levels.first().map_or((1, 1), |(w, h, _)| (*w, *h));
    let levels = map.levels.len().max(1) as u32;
    let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    let size = [width, height, 1];
    let texture = layers_of(
        device,
        "model image",
        size,
        levels,
        map.kind.format(),
        usage,
    );
    for (level, (width, height, pixels)) in map.levels.iter().enumerate() {
        write_patch(
            queue,
            &texture,
            level as u32,
            [0; 3],
            [*width, *height],
            pixels,
        );
    }
    texture.create_view(&Default::default())
}
