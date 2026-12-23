//! The pipelines that draw custom meshes, and the buffers they read.

use crate::device::faults::{shader, Faults};
use crate::device::make::vertex_buffer;
use crate::device::pipeline::{
    each_corner, each_instance, picture_samples, shadow_depth, target, triangles, world_depth,
    Recipe,
};
use crate::models::model::MODEL_VERTEX_BYTES;

/// Floats in one instance: ten groups of four.
pub(super) const INSTANCE_FLOATS: usize = 40;

/// How a mesh is drawn, which decides its pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Pass {
    Solid,
    /// Solid where the colour image's alpha does not cut it out.
    Cut,
    /// An image on a face of what is solid.
    Over,
    /// Over what is there, hiding nothing.
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Variant {
    pub(super) pass: Pass,
    /// Whether the shader draws the materials' patterns.
    pub(super) patterned: bool,
    pub(super) double_sided: bool,
}

/// What making a pipeline takes.
#[derive(Clone)]
pub(super) struct Maker {
    pub(super) format: wgpu::TextureFormat,
    pub(super) layout: wgpu::PipelineLayout,
}

const CORNER: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x2, 2 => Snorm16x4, 3 => Snorm16x4, 4 => Unorm8x4
];

const INSTANCE: [wgpu::VertexAttribute; 10] = wgpu::vertex_attr_array![
    5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4,
    9 => Float32x4, 10 => Float32x4, 11 => Float32x4, 12 => Float32x4,
    13 => Float32x4, 14 => Float32x4
];

/// The vertex buffers, the first with its first so many attributes.
fn buffers(corner: usize) -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    [
        each_corner(MODEL_VERTEX_BYTES, &CORNER[..corner]),
        each_instance(INSTANCE_FLOATS * 4, &INSTANCE),
    ]
}

/// A buffer with room for so many instances.
pub(super) fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    vertex_buffer(
        device,
        "model instances",
        (room * INSTANCE_FLOATS * 4) as u64,
    )
}

/// The vertex buffers as the pass that marks what is highlighted reads them.
pub(crate) fn mark_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    buffers(2)
}

impl Maker {
    pub(super) fn make(
        &self,
        device: &wgpu::Device,
        variant: Variant,
        shader: &wgpu::ShaderModule,
    ) -> wgpu::RenderPipeline {
        let clear = matches!(variant.pass, Pass::Clear | Pass::Over);
        let cut = variant.pass == Pass::Cut;
        Recipe {
            fragment: Some(if cut { "fragment_cut" } else { "fragment" }),
            buffers: &buffers(CORNER.len()),
            primitive: triangles(variant.double_sided),
            depth: world_depth(!clear),
            multisample: wgpu::MultisampleState {
                // The edge of what is cut out is as smooth as a mesh's own edge.
                alpha_to_coverage_enabled: cut,
                ..picture_samples()
            },
            target: target(
                self.format,
                clear.then_some(wgpu::BlendState::ALPHA_BLENDING),
            ),
            ..Recipe::new("model", &self.layout, shader)
        }
        .make(device)
    }
}

pub(super) fn shadow_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    faults: &Faults,
) -> [[wgpu::RenderPipeline; 2]; 2] {
    let shader = shader(device, "model shadow", source, faults);
    let buffers = buffers(2);
    [false, true].map(|cut| {
        [false, true].map(|double_sided| {
            Recipe {
                fragment: cut.then_some("cut"),
                buffers: &buffers,
                primitive: triangles(double_sided),
                depth: shadow_depth(),
                ..Recipe::new("model shadow", layout, &shader)
            }
            .make(device)
        })
    })
}
