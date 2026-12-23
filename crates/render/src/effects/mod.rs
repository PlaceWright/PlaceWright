//! Particles, beams, trails and the lights in the world: what a frame holds of them,
//! and what draws the first three.
//!
//! A particle is a flat square and a beam or trail a run of flat pieces, each one
//! instance. Their colours are blended as what covers and what adds at once, by the
//! share of each that adds, so one pipeline draws smoke and fire alike. They hide
//! nothing and are drawn among what can be seen through, the farthest first.

use std::ops::Range;
use std::rc::Rc;

use crate::device::later::{Later, Runner};
use crate::device::wgpu_renderer::{shader, Faults};
use crate::{Color, Transform};

/// One particle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sprite {
    pub position: [f32; 3],
    /// From its middle to its right edge, and to its top edge.
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// Red, green, blue and how much shows, each from 0 to 255.
    pub color: [u8; 4],
    pub brightness: f32,
    /// How much of it adds to what is behind it instead of covering it, from 0 to 1.
    pub emission: f32,
    /// How much its colour is changed by the light on it, from 0 to 1.
    pub influence: f32,
    /// How many studs nearer the eye it counts as for what hides what.
    pub nearer: f32,
    /// The left top corner of the frame of its image it shows, and of the next, then
    /// a frame's width and height, as shares of the image.
    pub frame: [f32; 2],
    pub next_frame: [f32; 2],
    pub frame_size: [f32; 2],
    /// How far the next frame has come through, from 0 to 1.
    pub mix: f32,
    /// How much of the image's faint parts is worn away, from 0 to 1.
    pub erosion: f32,
}

/// One end of a [`Ribbon`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RibbonEnd {
    pub position: [f32; 3],
    /// From its middle to its top edge.
    pub edge: [f32; 3],
    /// How far along the image it is: 1 at the image's right edge, and round again.
    pub along: f32,
    pub color: [u8; 4],
}

/// One flat piece of a beam or a trail.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ribbon {
    pub from: RibbonEnd,
    pub to: RibbonEnd,
    pub brightness: f32,
    pub emission: f32,
    pub influence: f32,
    pub nearer: f32,
}

/// Which of the two lists a batch is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Sprites,
    Ribbons,
}

/// What is drawn together, in its order: all that one emitter, beam or trail shows.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectBatch {
    pub kind: EffectKind,
    pub range: Range<u32>,
    /// The image it shows, or `None` for plain white. One not yet given to the
    /// renderer is not drawn.
    pub image: Option<Rc<str>>,
    /// Where it is, for its turn among what can be seen through, and how much nearer
    /// the eye it counts as.
    pub middle: [f32; 3],
    pub nearer: f32,
}

/// What a light in the world shines from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightShape {
    /// Every way from a point.
    Point,
    /// A cone along the transform's -Z, this many degrees from side to side.
    Spot { angle: f32 },
    /// A face square to the transform's -Z, `size` studs along its X and Y, spreading
    /// this many degrees from side to side.
    Surface { angle: f32, size: [f32; 2] },
}

/// A light in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalLight {
    pub transform: Transform,
    pub shape: LightShape,
    pub color: Color,
    pub brightness: f32,
    /// How far it reaches, in studs.
    pub range: f32,
    pub shadows: bool,
}

/// All the effects of a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    pub sprites: Vec<Sprite>,
    pub ribbons: Vec<Ribbon>,
    pub batches: Vec<EffectBatch>,
    /// The nearest first: the renderer draws as many as the detail allows.
    pub lights: Vec<LocalLight>,
}

/// Bytes of one particle and of one piece of a ribbon on the device.
const SPRITE_BYTES: usize = 72;
const RIBBON_BYTES: usize = 88;

fn floats(out: &mut Vec<u8>, floats: &[f32]) {
    for float in floats {
        out.extend_from_slice(&float.to_le_bytes());
    }
}

/// Shares of an image as whole numbers up to 65535.
fn shares(out: &mut Vec<u8>, shares: [f32; 4]) {
    for share in shares {
        let whole = (share.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
        out.extend_from_slice(&whole.to_le_bytes());
    }
}

impl Sprite {
    fn write(&self, out: &mut Vec<u8>) {
        let (p, r, u) = (self.position, self.right, self.up);
        floats(
            out,
            &[
                p[0],
                p[1],
                p[2],
                self.nearer,
                r[0],
                r[1],
                r[2],
                self.influence,
                u[0],
                u[1],
                u[2],
                self.emission,
            ],
        );
        out.extend_from_slice(&self.color);
        floats(out, &[self.brightness]);
        let (a, b, size) = (self.frame, self.next_frame, self.frame_size);
        shares(out, [a[0], a[1], b[0], b[1]]);
        shares(out, [size[0], size[1], self.mix, self.erosion]);
    }
}

impl Ribbon {
    fn write(&self, out: &mut Vec<u8>) {
        for end in [&self.from, &self.to] {
            let (p, e) = (end.position, end.edge);
            floats(out, &[p[0], p[1], p[2], end.along, e[0], e[1], e[2], 0.0]);
        }
        out.extend_from_slice(&self.from.color);
        out.extend_from_slice(&self.to.color);
        floats(
            out,
            &[self.emission, self.brightness, self.influence, self.nearer],
        );
    }
}

/// What the painter is made from.
pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
    pub depth: wgpu::TextureFormat,
    pub samples: u32,
    pub globals: &'a wgpu::BindGroupLayout,
    pub image: &'a wgpu::BindGroupLayout,
    pub source: String,
    pub faults: &'a Faults,
}

/// The instances of one kind on the device.
struct Held {
    buffer: Option<wgpu::Buffer>,
    room: usize,
}

impl Held {
    fn send(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if self.buffer.is_none() || self.room < bytes.len() {
            self.room = bytes.len().next_power_of_two().max(4096);
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("effects"),
                size: self.room as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.buffer {
            queue.write_buffer(buffer, 0, bytes);
        }
    }
}

/// The pipelines for particles and for ribbons.
type Pipelines = [wgpu::RenderPipeline; 2];

/// Draws particles, beams and trails.
pub(crate) struct EffectPainter {
    pipelines: Later<Pipelines>,
    /// Whether any frame has held an effect to draw: until one has, no pipeline is
    /// waited for.
    wanted: bool,
    sprites: Held,
    ribbons: Held,
    bytes: Vec<u8>,
    /// The frame's batches, the farthest first, each with how far it is.
    order: Vec<(f32, usize)>,
}

impl EffectPainter {
    pub fn new(device: &wgpu::Device, setup: Setup<'_>) -> EffectPainter {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("effects"),
            bind_group_layouts: &[Some(setup.globals), Some(setup.image)],
            immediate_size: 0,
        });
        let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
        let (format, depth, samples, source) =
            (setup.format, setup.depth, setup.samples, setup.source);
        let held = || Held {
            buffer: None,
            room: 0,
        };
        EffectPainter {
            pipelines: Later::new(Box::new(move || {
                let shader = shader(&device, "effects", &source, &faults);
                [EffectKind::Sprites, EffectKind::Ribbons]
                    .map(|kind| pipeline(&device, &layout, &shader, kind, format, depth, samples))
            })),
            wanted: false,
            sprites: held(),
            ribbons: held(),
            bytes: Vec::new(),
            order: Vec::new(),
        }
    }

    pub fn failed(&self) -> Option<&str> {
        self.pipelines.failed()
    }

    pub fn start(&mut self, run: &Runner) {
        self.pipelines.start(run);
    }

    /// Whether what frames need has been made, taking in what the runner has finished.
    pub fn poll(&mut self) -> bool {
        self.pipelines.poll() || !self.wanted
    }

    /// Whether there is something to make for frames there have been.
    pub fn waits(&self) -> bool {
        self.wanted && self.pipelines.waits()
    }

    pub fn now(&mut self) {
        self.pipelines.now();
    }

    /// Says that a frame has these effects, so its pipelines are wanted.
    pub fn want(&mut self, effects: Option<&Rc<Effects>>) {
        self.wanted |= effects.is_some_and(|effects| !effects.batches.is_empty());
    }

    /// Sends a frame's effects and puts its batches in order. Says whether all are
    /// ready to be drawn.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        effects: Option<&Rc<Effects>>,
        eye: [f32; 3],
    ) -> bool {
        self.order.clear();
        self.want(effects);
        let Some(effects) = effects.filter(|effects| !effects.batches.is_empty()) else {
            return true;
        };
        if self.pipelines.get().is_none() {
            return false;
        }
        self.bytes.clear();
        self.bytes.reserve(effects.sprites.len() * SPRITE_BYTES);
        for sprite in &effects.sprites {
            sprite.write(&mut self.bytes);
        }
        self.sprites.send(device, queue, &self.bytes);
        self.bytes.clear();
        for ribbon in &effects.ribbons {
            ribbon.write(&mut self.bytes);
        }
        self.ribbons.send(device, queue, &self.bytes);
        for (index, batch) in effects.batches.iter().enumerate() {
            self.order
                .push((away(batch.middle, eye) - batch.nearer, index));
        }
        self.order.sort_by(|a, b| b.0.total_cmp(&a.0));
        true
    }

    /// How far each batch is, the farthest first.
    pub fn distances(&self) -> impl Iterator<Item = f32> + '_ {
        self.order.iter().map(|(distance, _)| *distance)
    }

    /// Draws those batches of the order that `turns` names. The pass has the globals
    /// bound at 0; this binds images at 1 and its own buffer at 0.
    pub fn draw<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        effects: &Effects,
        turns: Range<usize>,
        image: &dyn Fn(Option<&str>) -> Option<&'a wgpu::BindGroup>,
    ) {
        let Some(pipelines) = self.pipelines.get() else {
            return;
        };
        let mut set = None;
        for (_, index) in self.order.get(turns).unwrap_or_default() {
            let Some(batch) = effects.batches.get(*index) else {
                continue;
            };
            let (which, held) = match batch.kind {
                EffectKind::Sprites => (0, &self.sprites),
                EffectKind::Ribbons => (1, &self.ribbons),
            };
            let (Some(group), Some(buffer)) = (image(batch.image.as_deref()), &held.buffer) else {
                continue;
            };
            if set != Some(which) {
                pass.set_pipeline(&pipelines[which]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                set = Some(which);
            }
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..4, batch.range.clone());
        }
    }
}

/// How far apart two points are.
pub(crate) fn away(a: [f32; 3], b: [f32; 3]) -> f32 {
    [0, 1, 2]
        .map(|i| (a[i] - b[i]) * (a[i] - b[i]))
        .iter()
        .sum::<f32>()
        .sqrt()
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    kind: EffectKind,
    format: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    samples: u32,
) -> wgpu::RenderPipeline {
    const SPRITE: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Unorm8x4, 4 => Float32,
        5 => Unorm16x4, 6 => Unorm16x4
    ];
    const RIBBON: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
        4 => Unorm8x4, 5 => Unorm8x4, 6 => Float32x4
    ];
    let (label, vertex, fragment, stride, attributes) = match kind {
        EffectKind::Sprites => ("particles", "sprite", "sprite_shown", SPRITE_BYTES, &SPRITE),
        EffectKind::Ribbons => ("ribbons", "ribbon", "ribbon_shown", RIBBON_BYTES, &RIBBON),
    };
    // The shader gives a colour already multiplied by how much of it shows, and how
    // much of what is there it hides.
    let blend = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: stride as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            // Seen from both sides.
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: blend,
                    alpha: blend,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_instance_is_as_long_as_the_device_is_told() {
        let mut bytes = Vec::new();
        Sprite::default().write(&mut bytes);
        assert_eq!(bytes.len(), SPRITE_BYTES);
        bytes.clear();
        Ribbon::default().write(&mut bytes);
        assert_eq!(bytes.len(), RIBBON_BYTES);
    }
}
