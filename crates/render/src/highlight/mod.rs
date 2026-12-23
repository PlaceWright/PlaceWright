//! Draws highlights: a fill over the parts each marks and an outline round them all as
//! one shape.
//!
//! The marked blocks and meshes are drawn again into a picture of numbers, one for each
//! highlight, and one pass over the picture then reads those numbers to lay the fills
//! and outlines. So the cost hangs on what is marked and not on how many highlights
//! mark it, and a frame that shows none does nothing here.

mod cover;
mod highlight_pipelines;

use std::ops::Range;

use crate::device::faults::Faults;
use crate::device::later::{Away, Later};
use crate::device::make::{
    bind, bytes, group_layout, picture_pass, pipeline_layout, samples_entry, uniform_buffer,
    uniform_entry,
};
use crate::device::targets::{is_srgb, DEPTH_FORMAT, SAMPLES};
use crate::frame::plan::{Plan, INSTANCE_FLOATS};
use crate::highlight::cover::{bounds, covered, numbers, squares};
use crate::highlight::highlight_pipelines::{pipelines, Pipelines, MARK_FORMAT};
use crate::math::{Mat4, Sides};
use crate::models::model_painter::{ModelPainter, Stand};
use crate::parts::block_pipelines::instance_buffer;
use crate::parts::mesh::meshes;
use crate::{Block, Color, Frame};

/// The most highlights a frame draws: a number is a byte, and 0 is none.
pub const MOST_HIGHLIGHTS: usize = 255;
/// Set in a mark beside the highlight's number where it shows through what is before it.
pub(crate) const ON_TOP: u32 = 256;
/// How wide an outline is, as a share of the picture's height: 3 pixels of 900.
const OUTLINE: f32 = 3.0 / 900.0;
/// The most steps each way an outline is looked for.
const MOST_STEPS: f32 = 4.0;
/// Which float of a block's instance holds its mark, unused by a block drawn as itself.
const BLOCK_MARK: usize = 33;
/// Floats the shader that lays them is told: how far an outline reaches, then two
/// colours for each number.
const LOOKS_FLOATS: usize = 4 + 256 * 8;

/// The numbers of what is marked, as large as the picture is drawn.
struct Targets {
    marks: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// The picture's depth, for the pass that writes the numbers.
    scene: wgpu::BindGroup,
    /// The numbers, for the pass that reads them.
    lay: wgpu::BindGroup,
}

/// What a painter is made from.
pub(crate) struct Setup<'a> {
    /// What the picture is viewed as to be mixed into: sRGB numbers where it can be.
    pub flat: wgpu::TextureFormat,
    pub globals: &'a wgpu::BindGroupLayout,
    pub image: &'a wgpu::BindGroupLayout,
    /// The layout of a mesh's images, and of what bends one if the device does.
    pub maps: (&'a wgpu::BindGroupLayout, Option<&'a wgpu::BindGroupLayout>),
    pub faults: &'a Faults,
}

pub(crate) struct HighlightPainter {
    flat: wgpu::TextureFormat,
    scene_layout: wgpu::BindGroupLayout,
    lay_layout: wgpu::BindGroupLayout,
    pipelines: Later<Pipelines>,
    /// Made when a frame first shows a highlight.
    targets: Option<Targets>,
    looks: wgpu::Buffer,
    instances: wgpu::Buffer,
    room: usize,
    /// The mark of each of the frame's blocks, 0 for none; empty where nothing shows.
    marks: Vec<u32>,
    draws: Vec<(Range<u32>, Range<u32>)>,
    /// The parts of the picture the highlights reach, none over another: left, top,
    /// width and height.
    parts: Vec<[u32; 4]>,
}

/// How much of something of this transparency shows.
fn shows(transparency: f32) -> f32 {
    if transparency.is_finite() {
        1.0 - transparency.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl HighlightPainter {
    pub fn new(device: &wgpu::Device, setup: Setup<'_>) -> HighlightPainter {
        let scene_entry = samples_entry(0, wgpu::TextureSampleType::Depth);
        let scene_layout = group_layout(device, "highlight scene", &[scene_entry]);
        let lay_entries = [
            uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
            samples_entry(1, wgpu::TextureSampleType::Uint),
        ];
        let lay_layout = group_layout(device, "highlights", &lay_entries);
        let (maps, bend) = setup.maps;
        let mut models = vec![setup.globals, maps, &scene_layout];
        models.extend(bend);
        let bends = bend.is_some();
        let layouts = [
            &[setup.globals, setup.image, &scene_layout][..],
            &models,
            &[&lay_layout],
        ]
        .map(|groups| pipeline_layout(device, "highlight", groups));
        let pipelines = {
            let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
            let flat = setup.flat;
            Later::new(Box::new(move || {
                pipelines(&device, &layouts, flat, bends, &faults)
            }))
        };
        HighlightPainter {
            flat: setup.flat,
            scene_layout,
            lay_layout,
            pipelines,
            targets: None,
            looks: uniform_buffer(device, "highlights", LOOKS_FLOATS * 4),
            instances: instance_buffer(device, 16),
            room: 16,
            marks: Vec::new(),
            draws: Vec::new(),
            parts: Vec::new(),
        }
    }

    /// Why the pipelines could not be made, if they could not.
    pub fn failed(&self) -> Option<&str> {
        self.pipelines.failed()
    }

    /// Readies the pipelines if `frame` has a highlight: elsewhere if there is somewhere,
    /// else here if `more` says so. Says how many still wait.
    pub fn prepare(
        &mut self,
        frame: &Frame,
        away: Option<&Away>,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        if frame.highlights.is_empty() {
            return 0;
        }
        match away {
            Some(away) => self.pipelines.start(away),
            None if self.pipelines.waits() && more() => {
                self.pipelines.now();
            }
            None => {}
        }
        usize::from(!self.pipelines.poll())
    }

    /// As [`prepare`](Self::prepare), waiting for them.
    pub fn prepare_all(&mut self, frame: &Frame) {
        if !frame.highlights.is_empty() && self.pipelines.waits() {
            self.pipelines.now();
        }
    }

    /// The picture's depth is another now.
    pub fn forget_targets(&mut self) {
        self.targets = None;
    }

    /// Numbers the frame's highlights, and gives the mark of each block, or none where
    /// no highlight has anything to show.
    pub fn number(&mut self, queue: &wgpu::Queue, frame: &Frame, size: [u32; 2]) -> &[u32] {
        self.marks.clear();
        let highlights = &frame.highlights[..frame.highlights.len().min(MOST_HIGHLIGHTS)];
        let any = highlights.iter().any(|highlight| {
            let clear = [highlight.fill_transparency, highlight.outline_transparency];
            !highlight.blocks.is_empty() && clear.map(shows) != [0.0; 2]
        });
        if !any {
            return &self.marks;
        }
        let eye = frame.camera.transform.position;
        let numbers = numbers(highlights, &frame.blocks, eye);
        self.marks.resize(frame.blocks.len(), 0);
        let mut looks = vec![0.0; LOOKS_FLOATS];
        let width = OUTLINE * size[1] as f32;
        let step = ((width + 0.5) / MOST_STEPS).ceil().max(1.0);
        let steps = ((width + 0.5) / step).ceil();
        looks[..3].copy_from_slice(&[width, step, steps]);
        // Where the picture cannot be viewed as plain numbers it is mixed in linear
        // light, and takes linear colours.
        let linear = is_srgb(self.flat);
        let color = |color: Color, transparency: f32| {
            let [r, g, b] = color.channels(linear);
            [r, g, b, shows(transparency)]
        };
        for (highlight, number) in highlights.iter().zip(numbers) {
            let at = 4 + number as usize * 8;
            let fill = color(highlight.fill, highlight.fill_transparency);
            let outline = color(highlight.outline, highlight.outline_transparency);
            looks[at..at + 4].copy_from_slice(&fill);
            looks[at + 4..at + 8].copy_from_slice(&outline);
            let mark = number | if highlight.on_top { ON_TOP } else { 0 };
            for block in &highlight.blocks {
                // A part that cannot be seen at all is not highlighted.
                let seen = |block: &&Block| shows(block.transparency) > 0.0;
                if frame.blocks.get(*block).filter(seen).is_some() {
                    self.marks[*block] = mark;
                }
            }
        }
        queue.write_buffer(&self.looks, 0, &bytes(&looks));
        &self.marks
    }

    /// Lays out what is marked, once the meshes are planned. Says whether any of it is
    /// in view.
    pub fn plan(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Frame,
        models: &ModelPainter,
        view: &Mat4,
        size: [u32; 2],
    ) -> bool {
        self.draws.clear();
        if self.marks.is_empty() {
            return false;
        }
        let sides = Sides::new(view);
        let mut boxes = models.marked(&sides);
        let mut blocks: Vec<(&Block, u32)> = Vec::new();
        for (block, mark) in frame.blocks.iter().zip(&self.marks) {
            let sized = block.size.iter().all(|n| n.is_finite() && *n > 0.0);
            if *mark == 0 || !sized || models.stand(block) != Stand::Block {
                continue;
            }
            let (low, high) = bounds(block);
            if sides.hold(low, high) {
                boxes.push((low, high));
                blocks.push((block, *mark));
            }
        }
        let margin = OUTLINE * size[1] as f32 + 2.0;
        let areas = boxes
            .into_iter()
            .filter_map(|each| covered(each, view, size, margin));
        self.parts = squares(areas, size);
        if self.parts.is_empty() {
            return false;
        }

        blocks.sort_by_key(|(block, _)| block.shape);
        let mut plan = Plan::default();
        for same in blocks.chunk_by(|a, b| a.0.shape == b.0.shape) {
            let start = plan.count();
            for (block, mark) in same {
                let at = plan.instances.len() + BLOCK_MARK;
                plan.push_block(block);
                plan.instances[at] = *mark as f32;
            }
            self.draws
                .push((meshes().whole(same[0].0.shape), start..plan.count()));
        }
        let count = plan.instances.len() / INSTANCE_FLOATS;
        if count > self.room {
            self.room = count.next_power_of_two();
            self.instances = instance_buffer(device, self.room);
        }
        queue.write_buffer(&self.instances, 0, &bytes(&plan.instances));
        true
    }

    /// Whether what draws them is made.
    pub fn ready(&self) -> bool {
        self.pipelines.get().is_some()
    }

    fn make_targets(&self, device: &wgpu::Device, depth: &wgpu::TextureView) -> Targets {
        let size = depth.texture().size();
        let target = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: SAMPLES,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let marks = target(
            "highlight marks",
            MARK_FORMAT,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let scene = wgpu::BindingResource::TextureView(depth);
        let scene = bind(device, "highlight scene", &self.scene_layout, [scene]);
        let told = [
            self.looks.as_entire_binding(),
            wgpu::BindingResource::TextureView(&marks),
        ];
        let lay = bind(device, "highlights", &self.lay_layout, told);
        Targets {
            depth: target(
                "highlight depth",
                DEPTH_FORMAT,
                wgpu::TextureUsages::empty(),
            ),
            marks,
            scene,
            lay,
        }
    }

    /// Draws what was planned over the picture `color`, viewed as the format this was
    /// set up with. `depth` is the picture's own.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        [globals, white]: [&wgpu::BindGroup; 2],
        mesh: &wgpu::Buffer,
        models: &ModelPainter,
        view: &Mat4,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        mark: &mut dyn FnMut(&mut wgpu::RenderPass<'_>, &'static str),
    ) {
        if self.targets.is_none() {
            self.targets = Some(self.make_targets(device, depth));
        }
        let (Some(pipelines), Some(targets)) = (self.pipelines.get(), &self.targets) else {
            return;
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("highlight marks"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.marks,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, globals, &[]);
            pass.set_bind_group(1, white, &[]);
            pass.set_bind_group(2, &targets.scene, &[]);
            pass.set_pipeline(&pipelines.blocks);
            pass.set_vertex_buffer(0, mesh.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (vertices, instances) in &self.draws {
                pass.draw(vertices.clone(), instances.clone());
            }
            models.draw_marked(&mut pass, view, &pipelines.models);
            mark(&mut pass, "highlight marks");
        }
        let mut pass = picture_pass(encoder, "highlights", color, wgpu::LoadOp::Load, None);
        mark(&mut pass, "between passes");
        pass.set_pipeline(&pipelines.lay);
        pass.set_bind_group(0, &targets.lay, &[]);
        for [left, top, width, height] in &self.parts {
            pass.set_scissor_rect(*left, *top, *width, *height);
            pass.draw(0..3, 0..1);
        }
        mark(&mut pass, "highlights");
    }
}
