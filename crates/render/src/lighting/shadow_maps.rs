//! The shadow maps on the device, the sun's and the lights', and the pipelines that
//! draw blocks into them.

use crate::device::faults::{shader, Faults};
use crate::device::make::{
    bind_whole, bytes, layers_of, layers_view, pipeline_layout, uniform_buffer,
};
use crate::device::pipeline::{depth, shadow_depth, triangles, Recipe};
use crate::device::shaders::SHADOW_SOURCE;
use crate::device::targets::DEPTH_FORMAT;
use crate::math::Mat4;
use crate::parts::block_pipelines::block_buffers;

/// The side of each of the sun's shadow maps, in texels.
pub(crate) const SHADOW_SIZE: u32 = 2048;

/// One shadow map: what is drawn into, and what tells the shadow pass where it lies.
pub(crate) struct ShadowMap {
    pub view: wgpu::TextureView,
    pub place: wgpu::Buffer,
    pub group: wgpu::BindGroup,
}

impl ShadowMap {
    /// Tells the shadow pass how the world maps into this map.
    pub fn send(&self, queue: &wgpu::Queue, matrix: &Mat4) {
        queue.write_buffer(&self.place, 0, &bytes(matrix.iter().flatten()));
    }

    /// The pass that draws into it, kept what it held if `keep`.
    pub fn pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        label: &str,
        keep: bool,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> wgpu::RenderPass<'e> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.view,
                depth_ops: Some(wgpu::Operations {
                    load: if keep {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(1.0)
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            ..Default::default()
        })
    }
}

/// So many shadow maps of `side` texels each way, layers of one texture: all of them
/// at once, to be bound, and each to be drawn into, its group laid out as `layout`.
pub(crate) fn shadow_maps(
    device: &wgpu::Device,
    label: &str,
    [side, layers]: [u32; 2],
    layout: &wgpu::BindGroupLayout,
) -> (wgpu::TextureView, Vec<ShadowMap>) {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let texture = layers_of(device, label, [side, side, layers], 1, DEPTH_FORMAT, usage);
    let all = layers_view(&texture, label);
    let maps = (0..layers)
        .map(|layer| {
            let place = uniform_buffer(device, label, 64);
            ShadowMap {
                view: texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some(label),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                }),
                group: bind_whole(device, label, layout, &place),
                place,
            }
        })
        .collect();
    (all, maps)
}

/// The pipelines that draw the depth of blocks into a shadow map, and that clear the
/// part of one a pass is held to.
pub(crate) fn shadow_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    faults: &Faults,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let shader = shader(device, "shadow", SHADOW_SOURCE, faults);
    let layout = pipeline_layout(device, "shadow", &[layout]);
    let drawn = Recipe {
        buffers: &block_buffers(),
        // Only the faces turned to the sun are drawn, so a shadow starts at the face that
        // casts it. A lit face does not shade itself because shade fades in over
        // `SHADOW_GAP` studs.
        primitive: triangles(false),
        depth: shadow_depth(),
        ..Recipe::new("shadow", &layout, &shader)
    };
    let clear = Recipe {
        vertex: "clear",
        depth: Some(depth(true, wgpu::CompareFunction::Always)),
        ..Recipe::new("shadow clear", &layout, &shader)
    };
    (drawn.make(device), clear.make(device))
}
