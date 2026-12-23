//! The pipelines that draw blocks, and the buffers they read.

#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

use crate::device::later::Later;
use crate::device::targets::{DEPTH_FORMAT, SAMPLES};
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
        let buffers = block_buffers();
        let targets = [Some(wgpu::ColorTargetState {
            format: self.format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        with(&wgpu::RenderPipelineDescriptor {
            label: Some(match (self.patterned, writes_depth) {
                (true, true) => "solid",
                (true, false) => "overlay",
                (false, true) => "plain solid",
                (false, false) => "plain overlay",
            }),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(writes_depth),
                // Depth runs from 1 near to 0 far. Equal passes, so a surface draws
                // over the face it lies on.
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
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
        Blocks {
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
        Some(wgpu::VertexBufferLayout {
            array_stride: VERTEX_FLOATS as u64 * 4,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &CORNER,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: INSTANCE_FLOATS as u64 * 4,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE,
        }),
    ]
}

pub(crate) fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: (room * INSTANCE_FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
