//! Draws highlights: a fill over the parts each marks and an outline round them all as
//! one shape.
//!
//! The marked blocks and meshes are drawn again into a picture of numbers, one for each
//! highlight, and one pass over the picture then reads those numbers to lay the fills
//! and outlines. So the cost hangs on what is marked and not on how many highlights
//! mark it, and a frame that shows none does nothing here.

use std::ops::Range;

use crate::device::later::{Later, Runner};
use crate::device::wgpu_renderer::{
    block_buffers, instance_buffer, is_srgb, shader, Faults, SAMPLES,
};
use crate::frame::plan::{srgb_to_linear, Plan, INSTANCE_FLOATS};
use crate::math::{self, Mat4};
use crate::models::model_painter::{self, ModelPainter, Stand};
use crate::parts::mesh::meshes;
use crate::terrain::Sides;
use crate::{Block, Color, Frame, Highlight};

/// The most highlights a frame draws: a number is a byte, and 0 is none.
pub const MOST_HIGHLIGHTS: usize = 255;
/// Set in a mark beside the highlight's number where it shows through what is before it.
const ON_TOP: u32 = 256;
/// How wide an outline is, as a share of the picture's height: 3 pixels of 900.
const OUTLINE: f32 = 3.0 / 900.0;
/// The most steps each way an outline is looked for.
const MOST_STEPS: f32 = 4.0;
/// The side of the squares the picture is parted in, in pixels, to lay highlights only
/// where there are any.
const SQUARE: u32 = 32;
/// Which float of a block's instance holds its mark, unused by a block drawn as itself.
const BLOCK_MARK: usize = 33;
const MARK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Uint;
/// Floats the shader that lays them is told: how far an outline reaches, then two
/// colours for each number.
const LOOKS_FLOATS: usize = 4 + 256 * 8;

/// The shader that numbers what is marked.
pub(crate) fn mark_source() -> String {
    [
        "diagnostic(off, derivative_uniformity);",
        include_str!("../frame/globals.wgsl"),
        &format!(
            "const NEAR: f32 = {:?};\nconst FAR: f32 = {:?};\nconst ON_TOP: u32 = {ON_TOP}u;",
            math::NEAR,
            math::FAR
        ),
        &model_painter::shader_constants(),
        include_str!("highlight_mark.wgsl"),
    ]
    .join("\n")
}

/// The shader that lays the highlights over the picture.
pub(crate) const SOURCE: &str = include_str!("highlight.wgsl");

struct Pipelines {
    blocks: wgpu::RenderPipeline,
    /// One sided, then both.
    models: [wgpu::RenderPipeline; 2],
    lay: wgpu::RenderPipeline,
}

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
    pub depth: wgpu::TextureFormat,
    pub globals: &'a wgpu::BindGroupLayout,
    pub image: &'a wgpu::BindGroupLayout,
    pub maps: &'a wgpu::BindGroupLayout,
    pub faults: &'a Faults,
}

pub(crate) struct HighlightPainter {
    flat: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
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

/// How far `eye` is from the nearest point of a block, 0 inside it.
fn distance(block: &Block, eye: [f32; 3]) -> f32 {
    let at = &block.transform;
    let off = [0, 1, 2].map(|i| eye[i] - at.position[i]);
    (0..3)
        .map(|axis| {
            let along: f32 = (0..3).map(|row| at.rotation[row][axis] * off[row]).sum();
            let beyond = (along.abs() - block.size[axis] / 2.0).max(0.0);
            beyond * beyond
        })
        .sum::<f32>()
        .sqrt()
}

/// The numbers of a frame's highlights, from the front, 1 the nearest: those that show
/// through everything before those that do not, each before what it is inside, and
/// otherwise by how near the nearest thing it marks is. By the highlight's place in the
/// frame.
fn numbers(highlights: &[Highlight], blocks: &[Block], eye: [f32; 3]) -> Vec<u32> {
    let away = |highlight: &Highlight| {
        let of = highlight.blocks.iter().filter_map(|at| blocks.get(*at));
        of.map(|block| distance(block, eye))
            .fold(f32::INFINITY, f32::min)
    };
    let mut keys: Vec<(bool, f32, usize)> =
        highlights.iter().map(|h| (!h.on_top, away(h), 0)).collect();
    // One inside another is no farther than it, and deeper.
    for (at, highlight) in highlights.iter().enumerate() {
        let (mut outer, mut deep) = (highlight.inside, 0);
        while let Some(this) = outer.filter(|_| deep < highlights.len()) {
            deep += 1;
            keys[at].1 = highlights.get(this).map_or(keys[at].1, |h| {
                outer = h.inside;
                keys[at].1.min(away(h))
            });
            if this >= highlights.len() {
                break;
            }
        }
        keys[at].2 = deep;
    }
    let mut order: Vec<usize> = (0..highlights.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (keys[*a], keys[*b]);
        (a.0.cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
            .then(b.2.cmp(&a.2))
    });
    let mut numbers = vec![0; highlights.len()];
    for (number, at) in order.into_iter().enumerate() {
        numbers[at] = number as u32 + 1;
    }
    numbers
}

/// How much of something of this transparency shows.
fn shows(transparency: f32) -> f32 {
    if transparency.is_finite() {
        1.0 - transparency.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The box round a block in the world.
fn bounds(block: &Block) -> ([f32; 3], [f32; 3]) {
    let at = &block.transform;
    let half = [0, 1, 2].map(|row| {
        (0..3)
            .map(|axis| (at.rotation[row][axis] * block.size[axis]).abs() / 2.0)
            .sum::<f32>()
    });
    (
        [0, 1, 2].map(|i| at.position[i] - half[i]),
        [0, 1, 2].map(|i| at.position[i] + half[i]),
    )
}

/// The part of a picture of `size` pixels that a box in the world falls on, as left, top,
/// right and bottom, widened by `margin`. All of it where the box reaches behind the eye.
fn covered(
    (low, high): ([f32; 3], [f32; 3]),
    view: &Mat4,
    size: [u32; 2],
    margin: f32,
) -> Option<[u32; 4]> {
    let whole = [0, 0, size[0], size[1]];
    let (width, height) = (size[0] as f32, size[1] as f32);
    let mut part = [f32::INFINITY, f32::INFINITY, 0.0_f32, 0.0_f32];
    for corner in 0..8 {
        let at = [0, 1, 2].map(|i| {
            if corner >> i & 1 == 0 {
                low[i]
            } else {
                high[i]
            }
        });
        let [x, y, _, w] = math::transform_point(view, at);
        if !(w > math::NEAR && x.is_finite() && y.is_finite()) {
            return Some(whole);
        }
        let across = (x / w + 1.0) / 2.0 * width;
        let down = (1.0 - y / w) / 2.0 * height;
        part = [
            part[0].min(across),
            part[1].min(down),
            part[2].max(across),
            part[3].max(down),
        ];
    }
    let left = (part[0] - margin).floor().clamp(0.0, width) as u32;
    let top = (part[1] - margin).floor().clamp(0.0, height) as u32;
    let right = (part[2] + margin).ceil().clamp(0.0, width) as u32;
    let bottom = (part[3] + margin).ceil().clamp(0.0, height) as u32;
    (right > left && bottom > top).then_some([left, top, right, bottom])
}

/// The squares of a picture of `size` pixels that any of `areas` touches, as rectangles
/// that do not overlap: left, top, width and height.
fn squares(areas: impl Iterator<Item = [u32; 4]>, size: [u32; 2]) -> Vec<[u32; 4]> {
    let across = size[0].div_ceil(SQUARE) as usize;
    let down = size[1].div_ceil(SQUARE) as usize;
    let mut touched = vec![false; across * down];
    for [left, top, right, bottom] in areas {
        for row in top / SQUARE..bottom.div_ceil(SQUARE) {
            let start = row as usize * across;
            let columns = (left / SQUARE) as usize..right.div_ceil(SQUARE) as usize;
            touched[start..][columns].fill(true);
        }
    }
    // Each run along a row is one, and goes on down while the next row has the same.
    let mut parts: Vec<[u32; 4]> = Vec::new();
    for (row, line) in touched.chunks(across.max(1)).enumerate() {
        let top = row as u32 * SQUARE;
        let height = SQUARE.min(size[1] - top);
        let mut left = 0;
        for run in line.chunk_by(|a, b| a == b) {
            let right = (left + run.len() as u32 * SQUARE).min(size[0]);
            if run[0] {
                let above = parts
                    .iter_mut()
                    .rev()
                    .find(|p| p[0] == left && p[2] == right - left && p[1] + p[3] == top);
                match above {
                    Some(above) => above[3] += height,
                    None => parts.push([left, top, right - left, height]),
                }
            }
            left = right;
        }
    }
    parts
}

fn pipelines(
    device: &wgpu::Device,
    layouts: [wgpu::PipelineLayout; 3],
    depth: wgpu::TextureFormat,
    flat: wgpu::TextureFormat,
    faults: &Faults,
) -> Pipelines {
    let marking = shader(device, "highlight mark", &mark_source(), faults);
    let laying = shader(device, "highlight", SOURCE, faults);
    let [block_layout, model_layout, lay_layout] = &layouts;
    let mark = |layout, entry: &str, fragment: &str, buffers: &[_], both: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("highlight mark"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &marking,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: (!both).then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &marking,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets: &[Some(MARK_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let premultiplied = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
    let lay = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("highlight"),
        layout: Some(lay_layout),
        vertex: wgpu::VertexState {
            module: &laying,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: &laying,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: flat,
                blend: Some(premultiplied),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    let model_buffers = model_painter::mark_buffers();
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

fn texture_entry(sample_type: wgpu::TextureSampleType, binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: true,
        },
        count: None,
    }
}

impl HighlightPainter {
    pub fn new(device: &wgpu::Device, setup: Setup<'_>) -> HighlightPainter {
        let group = |label, entries: &[_]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let scene_layout = group(
            "highlight scene",
            &[texture_entry(wgpu::TextureSampleType::Depth, 0)],
        );
        let lay_layout = group(
            "highlights",
            &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(wgpu::TextureSampleType::Uint, 1),
            ],
        );
        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("highlight"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let layouts = [
            layout(&[Some(setup.globals), Some(setup.image), Some(&scene_layout)]),
            layout(&[Some(setup.globals), Some(setup.maps), Some(&scene_layout)]),
            layout(&[Some(&lay_layout)]),
        ];
        let pipelines = {
            let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
            let (depth, flat) = (setup.depth, setup.flat);
            Later::new(Box::new(move || {
                pipelines(&device, layouts, depth, flat, &faults)
            }))
        };
        HighlightPainter {
            flat: setup.flat,
            depth: setup.depth,
            scene_layout,
            lay_layout,
            pipelines,
            targets: None,
            looks: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("highlights"),
                size: LOOKS_FLOATS as u64 * 4,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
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

    /// Readies the pipelines if `frame` has a highlight: on the runner if there is one,
    /// else here if `more` says so. Says how many still wait.
    pub fn prepare(
        &mut self,
        frame: &Frame,
        runner: Option<&Runner>,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        if frame.highlights.is_empty() {
            return 0;
        }
        match runner {
            Some(runner) => self.pipelines.start(runner),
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
        let channel = |value: f32| match linear {
            true => srgb_to_linear(value.clamp(0.0, 1.0)),
            false => value.clamp(0.0, 1.0),
        };
        let color = |color: Color, transparency: f32| {
            let [r, g, b] = [color.r, color.g, color.b].map(channel);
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
        let bytes: Vec<u8> = looks.iter().flat_map(|n| n.to_le_bytes()).collect();
        queue.write_buffer(&self.looks, 0, &bytes);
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
        let bytes: Vec<u8> = plan
            .instances
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        queue.write_buffer(&self.instances, 0, &bytes);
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
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("highlight scene"),
            layout: &self.scene_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        });
        let lay = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("highlights"),
            layout: &self.lay_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.looks.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&marks),
                },
            ],
        });
        Targets {
            depth: target("highlight depth", self.depth, wgpu::TextureUsages::empty()),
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
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("highlights"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Finish, Material, Shape, Transform};

    fn block(z: f32) -> Block {
        Block {
            transform: Transform::at([0.0, 0.0, z]),
            size: [2.0; 3],
            shape: Shape::Block,
            bevel: 0.0,
            color: Color::WHITE,
            transparency: 0.0,
            cast_shadow: true,
            material: Material::Plastic,
            finish: [Finish::Smooth; 6],
            surfaces: Vec::new(),
            model: None,
        }
    }

    fn highlight(blocks: Vec<usize>, on_top: bool, inside: Option<usize>) -> Highlight {
        Highlight {
            fill: Color::WHITE,
            fill_transparency: 0.5,
            outline: Color::WHITE,
            outline_transparency: 0.0,
            on_top,
            inside,
            blocks,
        }
    }

    #[test]
    fn highlights_are_numbered_from_the_front() {
        let blocks = [block(-10.0), block(-30.0), block(-20.0), block(-40.0)];
        let of = |list: &[Highlight]| numbers(list, &blocks, [0.0; 3]);
        let list = [
            highlight(vec![0], false, None),
            highlight(vec![1], false, None),
            highlight(vec![2], false, None),
        ];
        assert_eq!(of(&list), [1, 3, 2]);
        // One that shows through everything is before the nearest that does not.
        let list = [
            highlight(vec![0], false, None),
            highlight(vec![3], true, None),
            highlight(vec![2], true, None),
        ];
        assert_eq!(of(&list), [3, 2, 1]);
        // One inside another is before it, though what it marks is farther off.
        let list = [
            highlight(vec![0, 1], false, None),
            highlight(vec![3], false, Some(0)),
            highlight(vec![2], false, None),
        ];
        assert_eq!(of(&list), [2, 1, 3]);
        assert_eq!(of(&[]), [0; 0]);
    }

    #[test]
    fn only_the_part_of_the_picture_they_reach_is_covered() {
        let camera = Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
        };
        let view = math::view_projection(&camera, 2.0);
        let size = [200, 100];
        // Two studs wide and its face nine away: from 45 to 55 of the 100 rows.
        let part = covered(bounds(&block(-10.0)), &view, size, 2.0).unwrap();
        assert_eq!(part, [92, 42, 108, 58]);
        // One that reaches behind the eye may cover anything.
        let part = covered(bounds(&block(0.0)), &view, size, 2.0);
        assert_eq!(part, Some([0, 0, 200, 100]));
        let mut beside = block(-10.0);
        beside.transform.position[0] = 90.0;
        assert_eq!(covered(bounds(&beside), &view, size, 2.0), None);
    }

    #[test]
    fn the_squares_they_touch_are_each_laid_once() {
        let of = |areas: &[[u32; 4]]| squares(areas.iter().copied(), [100, 90]);
        assert_eq!(of(&[]), [[0; 4]; 0]);
        assert_eq!(of(&[[0, 0, 100, 90]]), [[0, 0, 100, 90]]);
        assert_eq!(of(&[[33, 5, 40, 40]]), [[32, 0, 32, 64]]);
        // Two that overlap, and one in the last corner.
        let parts = of(&[[0, 0, 40, 10], [10, 0, 20, 60], [97, 88, 100, 90]]);
        assert_eq!(parts, [[0, 0, 64, 32], [0, 32, 32, 32], [96, 64, 4, 26]]);
    }
}
