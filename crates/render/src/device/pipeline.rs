//! How a pipeline is made: what the painters' pipelines share is stated once here, and
//! a [`Recipe`] says what is its own.

use crate::device::targets::{DEPTH_FORMAT, SAMPLES};

/// What a pipeline is made from. [`Recipe::new`] gives one that draws triangles, both
/// sides of them, with no buffers, no depth and one sample a pixel, into nothing.
pub(crate) struct Recipe<'a> {
    pub label: &'a str,
    pub layout: &'a wgpu::PipelineLayout,
    pub module: &'a wgpu::ShaderModule,
    /// The entry that places a corner.
    pub vertex: &'a str,
    /// The entry that colours a pixel, or `None` for depth alone.
    pub fragment: Option<&'a str>,
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    pub primitive: wgpu::PrimitiveState,
    pub depth: Option<wgpu::DepthStencilState>,
    pub multisample: wgpu::MultisampleState,
    /// What the pixels go into. See [`target`].
    pub target: Option<wgpu::ColorTargetState>,
}

impl<'a> Recipe<'a> {
    pub fn new(
        label: &'a str,
        layout: &'a wgpu::PipelineLayout,
        module: &'a wgpu::ShaderModule,
    ) -> Recipe<'a> {
        Recipe {
            label,
            layout,
            module,
            vertex: "vertex",
            fragment: None,
            buffers: &[],
            primitive: Default::default(),
            depth: None,
            multisample: Default::default(),
            target: None,
        }
    }

    /// Calls `with` with the descriptor the device takes, which a browser is also given
    /// to compile the shader away from the page.
    pub fn with_descriptor<R>(
        &self,
        with: impl FnOnce(&wgpu::RenderPipelineDescriptor<'_>) -> R,
    ) -> R {
        let targets = self.target.clone().map(Some);
        with(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(self.layout),
            vertex: wgpu::VertexState {
                module: self.module,
                entry_point: Some(self.vertex),
                compilation_options: Default::default(),
                buffers: self.buffers,
            },
            primitive: self.primitive,
            depth_stencil: self.depth.clone(),
            multisample: self.multisample,
            fragment: self.fragment.map(|entry| wgpu::FragmentState {
                module: self.module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: targets.as_slice(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    pub fn make(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        self.with_descriptor(|descriptor| device.create_render_pipeline(descriptor))
    }
}

/// A target of every channel, mixed with what is there by `blend` or put in its place.
pub(crate) fn target(
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format,
        blend,
        write_mask: wgpu::ColorWrites::ALL,
    })
}

/// A depth compared with what is there, and put in its place if `writes`.
pub(crate) fn depth(writes: bool, compare: wgpu::CompareFunction) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(writes),
        depth_compare: Some(compare),
        stencil: Default::default(),
        bias: Default::default(),
    }
}

/// The depth of what is drawn in the world. Depth runs from 1 near to 0 far. Equal
/// passes, so a surface draws over the face it lies on.
pub(crate) fn world_depth(writes: bool) -> Option<wgpu::DepthStencilState> {
    Some(depth(writes, wgpu::CompareFunction::GreaterEqual))
}

/// The depth of what is drawn into a shadow map, which runs from 0 nearest the light
/// to 1.
pub(crate) fn shadow_depth() -> Option<wgpu::DepthStencilState> {
    Some(depth(true, wgpu::CompareFunction::LessEqual))
}

/// The samples of the picture the world is drawn into.
pub(crate) fn picture_samples() -> wgpu::MultisampleState {
    wgpu::MultisampleState {
        count: SAMPLES,
        ..Default::default()
    }
}

/// Triangles seen from the front alone, or from both sides.
pub(crate) fn triangles(both_sides: bool) -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        cull_mode: (!both_sides).then_some(wgpu::Face::Back),
        ..Default::default()
    }
}

/// A strip of triangles, seen from both sides.
pub(crate) fn strip() -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        topology: wgpu::PrimitiveTopology::TriangleStrip,
        ..Default::default()
    }
}

/// A buffer read once for each corner.
pub(crate) fn each_corner(
    bytes: usize,
    attributes: &[wgpu::VertexAttribute],
) -> Option<wgpu::VertexBufferLayout<'_>> {
    Some(wgpu::VertexBufferLayout {
        array_stride: bytes as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes,
    })
}

/// A buffer read once for each instance.
pub(crate) fn each_instance(
    bytes: usize,
    attributes: &[wgpu::VertexAttribute],
) -> Option<wgpu::VertexBufferLayout<'_>> {
    Some(wgpu::VertexBufferLayout {
        array_stride: bytes as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes,
    })
}

/// A pipeline that draws one triangle over the whole of its target. One `over` the
/// world's picture is drawn only where nothing in it is nearer than the far plane.
pub(crate) fn full_screen(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (module, entry): (&wgpu::ShaderModule, &str),
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
    over: bool,
) -> wgpu::RenderPipeline {
    let mut recipe = Recipe {
        fragment: Some(entry),
        target: target(format, blend),
        ..Recipe::new(label, layout, module)
    };
    if over {
        recipe.depth = Some(depth(false, wgpu::CompareFunction::Equal));
        recipe.multisample = picture_samples();
    }
    recipe.make(device)
}
