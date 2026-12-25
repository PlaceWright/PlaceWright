//! The pipelines that draw quads.

use crate::device::faults::{shader, Faults};
use crate::device::make::pipeline_layout;
use crate::device::pipeline::{depth, each_instance, picture_samples, strip, target, Recipe};
use crate::device::shaders::GUI_SOURCE;
use crate::gui::gui_painter::Setup;
use crate::gui::quads::QUAD_BYTES;

/// What a group is drawn into: sRGB numbers, alpha premultiplied.
pub(super) const GROUP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub(super) struct Pipelines {
    pub(super) screen: wgpu::RenderPipeline,
    pub(super) group: wgpu::RenderPipeline,
    pub(super) world: wgpu::RenderPipeline,
    pub(super) on_top: wgpu::RenderPipeline,
}

/// The pipelines that draw quads into each kind of target.
pub(super) fn pipelines(
    device: &wgpu::Device,
    layouts: &[wgpu::BindGroupLayout; 3],
    setup: Setup,
    faults: &Faults,
) -> Pipelines {
    let shader = shader(device, "gui", GUI_SOURCE, faults);
    let layout = pipeline_layout(device, "gui", &layouts.each_ref());
    const QUAD: [wgpu::VertexAttribute; 8] = [
        attribute(0, wgpu::VertexFormat::Float32x4),
        attribute(1, wgpu::VertexFormat::Float32x4),
        attribute(2, wgpu::VertexFormat::Float32x4),
        attribute(3, wgpu::VertexFormat::Float32x4),
        attribute(4, wgpu::VertexFormat::Float32x4),
        attribute(5, wgpu::VertexFormat::Float32x4),
        attribute(6, wgpu::VertexFormat::Float32x4),
        attribute(7, wgpu::VertexFormat::Uint32x4),
    ];
    // `against` is what a target with depth compares, and which way it leans.
    let make = |label, format, against: Option<(wgpu::CompareFunction, wgpu::DepthBiasState)>| {
        let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let mut recipe = Recipe {
            fragment: Some("fragment"),
            buffers: &[each_instance(QUAD_BYTES, &QUAD)],
            // Seen from both sides.
            primitive: strip(),
            target: target(format, blend),
            ..Recipe::new(label, &layout, &shader)
        };
        if let Some((compare, bias)) = against {
            recipe.depth = Some(wgpu::DepthStencilState {
                bias,
                ..depth(false, compare)
            });
            recipe.multisample = picture_samples();
        }
        recipe.make(device)
    };
    // Depth is 1 near and 0 far, so a lean towards the eye is up: enough that a layer
    // on a block's face is not hidden by it.
    let lean = wgpu::DepthBiasState {
        constant: 64,
        slope_scale: 1.0,
        clamp: 0.0,
    };
    Pipelines {
        screen: make("gui screen", setup.screen, None),
        group: make("gui group", GROUP_FORMAT, None),
        world: make(
            "gui world",
            setup.world,
            Some((wgpu::CompareFunction::GreaterEqual, lean)),
        ),
        on_top: make(
            "gui on top",
            setup.world,
            Some((wgpu::CompareFunction::Always, Default::default())),
        ),
    }
}

/// The quad's four floats or whole numbers at `location`, in order.
const fn attribute(location: u32, format: wgpu::VertexFormat) -> wgpu::VertexAttribute {
    wgpu::VertexAttribute {
        format,
        offset: location as u64 * 16,
        shader_location: location,
    }
}
