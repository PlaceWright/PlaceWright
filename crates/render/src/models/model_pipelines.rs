//! The pipelines that draw custom meshes, and the buffers they read.

#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

use crate::device::faults::{shader, Faults};
use crate::device::later::Later;
use crate::device::make::vertex_buffer;
use crate::device::pipeline::{
    each_corner, each_instance, picture_samples, shadow_depth, target, triangles, world_depth,
    Recipe,
};
use crate::models::model::MODEL_VERTEX_BYTES;

/// Floats in one instance: six groups of four.
pub(super) const INSTANCE_FLOATS: usize = 24;

/// How a mesh is drawn, which decides its pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Pass {
    Solid,
    /// Solid where the colour image's alpha does not cut it out.
    Cut,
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

/// A pipeline made once a frame first wants it.
pub(super) struct Pipeline {
    pub(super) made: Later<wgpu::RenderPipeline>,
    /// As `Blocks::warmed`.
    #[cfg(target_arch = "wasm32")]
    pub(super) warmed: Option<Rc<std::cell::Cell<bool>>>,
}

impl Pipeline {
    /// Whether making it here costs no wait for its shader.
    pub(super) fn may_make(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(warmed) = &self.warmed {
            return warmed.get();
        }
        true
    }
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

const INSTANCE: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4,
    9 => Float32x4, 10 => Float32x4
];

/// The vertex buffers, each with its first so many attributes.
fn buffers(corner: usize, instance: usize) -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    [
        each_corner(MODEL_VERTEX_BYTES, &CORNER[..corner]),
        each_instance(INSTANCE_FLOATS * 4, &INSTANCE[..instance]),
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
    buffers(2, INSTANCE.len())
}

impl Maker {
    pub(super) fn with_descriptor<R>(
        &self,
        variant: Variant,
        shader: &wgpu::ShaderModule,
        with: impl FnOnce(&wgpu::RenderPipelineDescriptor<'_>) -> R,
    ) -> R {
        let clear = variant.pass == Pass::Clear;
        let cut = variant.pass == Pass::Cut;
        Recipe {
            fragment: Some(if cut { "fragment_cut" } else { "fragment" }),
            buffers: &buffers(CORNER.len(), INSTANCE.len()),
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
        .with_descriptor(with)
    }
}

pub(super) fn shadow_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    faults: &Faults,
) -> [[wgpu::RenderPipeline; 2]; 2] {
    let shader = shader(device, "model shadow", source, faults);
    let buffers = buffers(2, 4);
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
