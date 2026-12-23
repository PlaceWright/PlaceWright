//! The pipelines that draw blocks, and the buffers they read.

#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

use crate::device::later::Later;
use crate::device::make::vertex_buffer;
use crate::device::pipeline::{
    each_corner, each_instance, picture_samples, target, triangles, world_depth, Recipe,
};
use crate::frame::plan::{INSTANCE_FLOATS, VERTEX_FLOATS};

/// The two pipelines that draw blocks.
pub(crate) struct BlockPipelines {
    /// Draws what hides the things behind it.
    pub(crate) solid: wgpu::RenderPipeline,
    /// Draws over what is there and hides nothing.
    pub(crate) overlay: wgpu::RenderPipeline,
}

/// What the block pipelines are made from.
pub(crate) struct BlockMaker {
    pub(crate) layout: wgpu::PipelineLayout,
    pub(crate) shader: wgpu::ShaderModule,
    pub(crate) format: wgpu::TextureFormat,
    /// Whether the shader draws the materials' patterns.
    pub(crate) patterned: bool,
}

impl BlockMaker {
    /// Calls `with` with the descriptor of a block pipeline that does or does not
    /// write depth.
    fn with_descriptor<R>(
        &self,
        writes_depth: bool,
        with: impl FnOnce(&wgpu::RenderPipelineDescriptor<'_>) -> R,
    ) -> R {
        Recipe {
            fragment: Some("fragment"),
            buffers: &block_buffers(),
            primitive: triangles(false),
            depth: world_depth(writes_depth),
            multisample: picture_samples(),
            target: target(self.format, Some(wgpu::BlendState::ALPHA_BLENDING)),
            ..Recipe::new(
                match (self.patterned, writes_depth) {
                    (true, true) => "solid",
                    (true, false) => "overlay",
                    (false, true) => "plain solid",
                    (false, false) => "plain overlay",
                },
                &self.layout,
                &self.shader,
            )
        }
        .with_descriptor(with)
    }

    fn make(&self, device: &wgpu::Device) -> BlockPipelines {
        let make = |writes_depth| {
            self.with_descriptor(writes_depth, |descriptor| {
                device.create_render_pipeline(descriptor)
            })
        };
        BlockPipelines {
            solid: make(true),
            overlay: make(false),
        }
    }
}

/// A pair of block pipelines, made later: on the host's runner, where it was given
/// one; in a browser once the shader has been compiled away from the page.
pub(crate) struct Blocks {
    pub(crate) made: Later<BlockPipelines>,
    /// Whether frames need them: the plain ones always, the patterned ones once a
    /// frame has held a block to draw with a pattern. Until then they are not waited
    /// for.
    pub(crate) wanted: bool,
    /// In a browser, whether the shader has been compiled away from the page; see
    /// [`crate::device::warm`]. `None` for a shader made where it is first needed.
    #[cfg(target_arch = "wasm32")]
    warmed: Option<Rc<std::cell::Cell<bool>>>,
}

impl Blocks {
    /// Readies the pipelines to be made from `maker`, whose shader is `code` and whose
    /// layout's bind groups have the entries `groups`. In a browser the shader starts
    /// compiling away from the page at once.
    #[cfg_attr(not(target_arch = "wasm32"), allow(unused_variables))]
    pub(crate) fn new(
        device: &wgpu::Device,
        maker: BlockMaker,
        code: &str,
        groups: &[&[wgpu::BindGroupLayoutEntry]],
    ) -> Self {
        #[cfg(target_arch = "wasm32")]
        let warmed = maker.with_descriptor(true, |descriptor| {
            crate::device::warm::start(device, code, descriptor, groups)
        });
        let device = device.clone();
        let wanted = !maker.patterned;
        Blocks {
            wanted,
            made: Later::new(Box::new(move || maker.make(&device))),
            #[cfg(target_arch = "wasm32")]
            warmed,
        }
    }

    /// Whether making the pipelines here costs no wait for their shader.
    pub(crate) fn may_make(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(warmed) = &self.warmed {
            return warmed.get();
        }
        true
    }

    /// Whether what frames need has been made, taking in what the runner has finished.
    pub(crate) fn poll(&mut self) -> bool {
        self.made.poll() || !self.wanted
    }

    pub(crate) fn made(&self) -> Option<&BlockPipelines> {
        self.made.get()
    }
}

/// The block mesh's vertex buffers: the corners, then each instance.
pub(crate) fn block_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    const CORNER: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
    const INSTANCE: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
        6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4,
        10 => Float32x4
    ];
    [
        each_corner(VERTEX_FLOATS * 4, &CORNER),
        each_instance(INSTANCE_FLOATS * 4, &INSTANCE),
    ]
}

pub(crate) fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    vertex_buffer(device, "instances", (room * INSTANCE_FLOATS * 4) as u64)
}
