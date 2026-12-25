//! The pipelines that draw terrain.

use crate::device::faults::{shader, Faults};
use crate::device::make::pipeline_layout;
use crate::device::pipeline::{
    each_corner, each_instance, picture_samples, shadow_depth, strip, target, triangles,
    world_depth, Recipe,
};
use crate::terrain::fitter::Fitter;
use crate::terrain::grass::BLADE_BYTES;
use crate::terrain::vertices::TERRAIN_VERTEX_BYTES;

/// The pipelines that draw terrain, made from its shader.
pub(crate) struct Pipelines {
    pub(super) ground: wgpu::RenderPipeline,
    pub(super) grass: wgpu::RenderPipeline,
    pub(super) water: wgpu::RenderPipeline,
    pub(super) shadow: wgpu::RenderPipeline,
    /// What draws an image at a layer's size.
    pub(super) fitter: Fitter,
}

/// What the terrain's pipelines are made from.
pub(super) struct PipelineMaker {
    /// Where a shader that does not compile is told.
    pub(super) faults: Faults,
    pub(super) format: wgpu::TextureFormat,
    pub(super) globals: wgpu::BindGroupLayout,
    pub(super) shadow_layout: wgpu::BindGroupLayout,
    pub(super) sky_layout: wgpu::BindGroupLayout,
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) depth_layout: wgpu::BindGroupLayout,
    pub(super) source: String,
    pub(super) shadow_source: &'static str,
}

impl PipelineMaker {
    pub(super) fn make(&self, device: &wgpu::Device) -> Pipelines {
        let module = |label: &str, source: &str| shader(device, label, source, &self.faults);
        let shader = module("terrain", &self.source);
        let shadow_shader = module("terrain shadow", self.shadow_source);
        const CORNER: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Uint8x4];
        const BLADE: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
        let corners = [each_corner(TERRAIN_VERTEX_BYTES, &CORNER)];
        let blades = [each_instance(BLADE_BYTES, &BLADE)];
        let ground_layout = pipeline_layout(device, "terrain", &[&self.globals, &self.layout]);
        let water_groups = [
            &self.globals,
            &self.layout,
            &self.sky_layout,
            &self.depth_layout,
        ];
        let water_layout = pipeline_layout(device, "water", &water_groups);
        let ground = Recipe {
            fragment: Some("ground"),
            buffers: &corners,
            primitive: triangles(false),
            depth: world_depth(true),
            multisample: picture_samples(),
            target: target(self.format, None),
            ..Recipe::new("terrain", &ground_layout, &shader)
        }
        .make(device);
        let grass = Recipe {
            vertex: "grass_vertex",
            fragment: Some("grass"),
            buffers: &blades,
            // A blade is seen from both sides.
            primitive: strip(),
            depth: world_depth(true),
            multisample: picture_samples(),
            target: target(self.format, None),
            ..Recipe::new("grass", &ground_layout, &shader)
        }
        .make(device);
        let water = Recipe {
            vertex: "water_vertex",
            fragment: Some("water"),
            buffers: &corners,
            // Water is seen from below too.
            primitive: triangles(true),
            depth: world_depth(false),
            multisample: picture_samples(),
            target: target(self.format, Some(wgpu::BlendState::ALPHA_BLENDING)),
            ..Recipe::new("water", &water_layout, &shader)
        }
        .make(device);
        let shadow_layout = pipeline_layout(device, "terrain shadow", &[&self.shadow_layout]);
        let shadow = Recipe {
            buffers: &corners,
            // The faces turned to the sun, as for blocks.
            primitive: triangles(false),
            depth: shadow_depth(),
            ..Recipe::new("terrain shadow", &shadow_layout, &shadow_shader)
        }
        .make(device);
        Pipelines {
            ground,
            grass,
            water,
            shadow,
            fitter: Fitter::new(device, &self.faults),
        }
    }
}
