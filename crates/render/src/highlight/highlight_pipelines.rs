//! The pipelines that number what is highlighted and lay the highlights.

use crate::device::faults::{shader, Faults};
use crate::device::pipeline::{picture_samples, target, triangles, world_depth, Recipe};
use crate::device::shaders::{mark_source, HIGHLIGHT_SOURCE};
use crate::models::model_pipelines;
use crate::parts::block_pipelines::block_buffers;

pub(super) const MARK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Uint;

pub(super) struct Pipelines {
    pub(super) blocks: wgpu::RenderPipeline,
    /// One sided, then both.
    pub(super) models: [wgpu::RenderPipeline; 2],
    pub(super) lay: wgpu::RenderPipeline,
}

pub(super) fn pipelines(
    device: &wgpu::Device,
    layouts: &[wgpu::PipelineLayout; 3],
    flat: wgpu::TextureFormat,
    bends: bool,
    faults: &Faults,
) -> Pipelines {
    let marking = shader(device, "highlight mark", &mark_source(bends), faults);
    let laying = shader(device, "highlight", HIGHLIGHT_SOURCE, faults);
    let [block_layout, model_layout, lay_layout] = layouts;
    let mark = |layout, entry: &str, fragment: &str, buffers: &[_], both: bool| {
        Recipe {
            vertex: entry,
            fragment: Some(fragment),
            buffers,
            primitive: triangles(both),
            depth: world_depth(true),
            multisample: picture_samples(),
            target: target(MARK_FORMAT, None),
            ..Recipe::new("highlight mark", layout, &marking)
        }
        .make(device)
    };
    let premultiplied = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let lay = Recipe {
        fragment: Some("fragment"),
        multisample: picture_samples(),
        target: target(flat, premultiplied),
        ..Recipe::new("highlight", lay_layout, &laying)
    }
    .make(device);
    let model_buffers = model_pipelines::mark_buffers();
    let model = |both| {
        mark(
            model_layout,
            "model",
            "fragment_model",
            &model_buffers,
            both,
        )
    };
    Pipelines {
        blocks: mark(
            block_layout,
            "block",
            "fragment_block",
            &block_buffers(),
            false,
        ),
        models: [model(false), model(true)],
        lay,
    }
}
