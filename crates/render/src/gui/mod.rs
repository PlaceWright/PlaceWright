//! The interface: rectangles, words and images in planes of their own, over the
//! finished picture or in the world. Whoever lays an interface out hands it over as
//! [`GuiQuad`]s; the renderer knows nothing of buttons, fonts or layouts.
//!
//! Every quad is one instance of one strip, and its shader works out the corners, the
//! outline, the clip and the fading edges, so quads that read the same image are one
//! draw. A layer whose shapes are the same `Rc` as the last frame's sends nothing but
//! where it is.

pub(crate) mod overlay;

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use crate::device::later::{Later, Runner, Work};
use crate::device::wgpu_renderer::is_srgb;
use crate::math::{self, Mat4};
use crate::Camera;

/// One interface, all of whose shapes lie in one plane, in pixels, y down.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiLayer {
    pub place: GuiPlace,
    /// The same `Rc` as the last frame's says nothing in it has changed.
    pub shapes: Rc<GuiShapes>,
}

/// Where a layer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GuiPlace {
    /// Over the finished picture, moved right and down by `offset` pixels.
    Screen { offset: [f32; 2] },
    /// In the world, seen from both sides: the pixel (x, y) is at
    /// `origin + x * right + y * down`.
    World {
        origin: [f32; 3],
        right: [f32; 3],
        down: [f32; 3],
        /// Whether it shows through what is in front of it.
        on_top: bool,
        /// Multiplies its colours, in linear light: 1 shows them as they are.
        light: [f32; 3],
    },
}

/// What a layer draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuiShapes {
    pub quads: Vec<GuiQuad>,
    /// The quads drawn, in order, each over the last; the rest belong to groups.
    pub main: Range<u32>,
    /// Inner groups before those that show them.
    pub groups: Vec<GuiGroup>,
    pub gradients: Vec<GuiGradient>,
}

/// Quads drawn into a texture of their own, which a quad with [`GuiPaint::Group`] then
/// shows as one picture.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiGroup {
    pub quads: Range<u32>,
    /// What of the layer it holds: left, top, right, bottom.
    pub bounds: [f32; 4],
}

/// One rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiQuad {
    pub centre: [f32; 2],
    /// Half its width and half its height.
    pub half: [f32; 2],
    /// Degrees clockwise about the centre.
    pub rotation: f32,
    /// Left, top, right, bottom: nothing shows outside. It is not turned.
    pub clip: [f32; 4],
    /// sRGB, straight alpha.
    pub colour: [f32; 4],
    pub paint: GuiPaint,
    /// Corner radii in pixels: top left, top right, bottom right, bottom left. Never
    /// drawn as more than half the shorter side.
    pub corners: [f32; 4],
    /// `None` fills the shape. Else only the band between these two distances outside
    /// its edge shows, less than 0 being inside: (0, 3) is an outline 3 pixels wide
    /// round it.
    pub band: Option<(f32, f32, GuiJoin)>,
    /// Which of the shapes' gradients multiplies its colour.
    pub gradient: Option<u32>,
}

impl GuiQuad {
    /// The place that hides nothing, for [`clip`](Self::clip).
    pub const UNCLIPPED: [f32; 4] = [-FARTHEST, -FARTHEST, FARTHEST, FARTHEST];

    /// A plain filled rectangle from its left, top, right and bottom edges.
    pub fn filled(edges: [f32; 4], colour: [f32; 4]) -> GuiQuad {
        let [left, top, right, bottom] = edges;
        GuiQuad {
            centre: [(left + right) / 2.0, (top + bottom) / 2.0],
            half: [(right - left) / 2.0, (bottom - top) / 2.0],
            rotation: 0.0,
            clip: GuiQuad::UNCLIPPED,
            colour,
            paint: GuiPaint::Solid,
            corners: [0.0; 4],
            band: None,
            gradient: None,
        }
    }
}

/// How an outline turns a square corner. A rounded corner's outline is round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuiJoin {
    #[default]
    Round,
    Bevel,
    Mitre,
}

/// What fills a rectangle.
#[derive(Clone, Debug, PartialEq)]
pub enum GuiPaint {
    Solid,
    /// How much of each pixel the glyph atlas covers.
    Glyph {
        /// Left, top, right, bottom in the atlas's texels.
        uv: [f32; 4],
    },
    Image {
        /// The name the image was given to the renderer under. One never given is not
        /// drawn.
        name: Rc<str>,
        /// Left, top, right, bottom of the part shown, each from 0 to 1.
        uv: [f32; 4],
        /// How many times that part repeats across and down.
        tile: [f32; 2],
        /// Whether its texels show as squares.
        pixelated: bool,
    },
    /// The whole of a group's `bounds`. In a group, only one that comes before it.
    Group(u32),
}

/// Colour and alpha that change along a line, linear between stops.
///
/// At a point of the layer's plane, t is `along.x * x + along.y * y + start`.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiGradient {
    /// t and an sRGB colour, t never falling. None is white.
    pub stops_colour: Vec<(f32, [f32; 3])>,
    /// t and an alpha, t never falling. None is 1.
    pub stops_alpha: Vec<(f32, f32)>,
    pub along: [f32; 2],
    pub start: f32,
    pub tile: GuiGradientTile,
}

/// What a gradient shows where t is less than 0 or more than 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuiGradientTile {
    /// The colour of the nearer end.
    #[default]
    Clamp,
    Repeat,
    /// Repeated, every other time backwards.
    Mirror,
}

pub(crate) const SOURCE: &str = include_str!("gui.wgsl");

/// Farther than any pixel of a layer, and still exact to a part of a pixel.
const FARTHEST: f32 = 100_000.0;
/// The bytes of one quad on the device.
const QUAD_BYTES: usize = 128;
/// The floats a view's shader is told, and the bytes from one to the next, which the
/// device asks to be a multiple of 256.
const VIEW_FLOATS: usize = 24;
const VIEW_STRIDE: usize = 256;
/// Marks a quad with no gradient.
const NO_GRADIENT: u32 = u32::MAX;
/// What a group is drawn into: sRGB numbers, alpha premultiplied.
const GROUP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The sides of a group's texture are multiples of this, so one that grows a little
/// each frame seldom needs another.
const GROUP_STEP: u32 = 64;

/// What the interface is drawn into.
#[derive(Clone, Copy)]
pub(crate) struct Setup {
    /// The format the finished picture is viewed as when screen layers are drawn: one
    /// that takes sRGB numbers, where the device can view it so.
    pub screen: wgpu::TextureFormat,
    /// The format of the picture the world is drawn into.
    pub world: wgpu::TextureFormat,
    pub depth: wgpu::TextureFormat,
    pub samples: u32,
}

struct Pipelines {
    screen: wgpu::RenderPipeline,
    group: wgpu::RenderPipeline,
    world: wgpu::RenderPipeline,
    on_top: wgpu::RenderPipeline,
}

/// The texture a run of quads reads beside the glyphs.
#[derive(Clone, Debug, PartialEq)]
enum Texture {
    /// None of them reads one.
    Any,
    Image(Rc<str>),
    Group(usize),
}

/// Quads one draw covers.
#[derive(Clone, Debug, PartialEq)]
struct Batch {
    texture: Texture,
    quads: Range<u32>,
}

/// A texture a group is drawn into, and it bound beside the glyphs.
struct Canvas {
    size: [u32; 2],
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

/// A group on the device.
struct HeldGroup {
    canvas: Canvas,
    lies: Lies,
    batches: Vec<Batch>,
    /// The painter's state its texture was drawn in, if it has been.
    drawn: Option<u64>,
}

/// Where a group's texture lies in its layer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lies {
    /// The layer's pixel at the texture's top left.
    origin: [f32; 2],
    /// Texels to a pixel: 1 unless the group is larger than a texture can be.
    scale: f32,
    /// The texels it covers.
    size: [u32; 2],
}

/// A layer on the device.
struct HeldLayer {
    shapes: Rc<GuiShapes>,
    quads: wgpu::Buffer,
    /// The gradients and the group that binds them, if it has any.
    gradients: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    batches: Vec<Batch>,
    groups: Vec<HeldGroup>,
    /// The painter's state its batches were made in.
    made: u64,
}

/// Draws the frame's interfaces.
pub(crate) struct GuiPainter {
    pipelines: Later<Pipelines>,
    setup: Setup,
    view_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    gradient_layout: wgpu::BindGroupLayout,
    smooth: wgpu::Sampler,
    nearest: wgpu::Sampler,
    /// Bound where a layer has no gradients.
    no_gradients: wgpu::BindGroup,
    /// Where every view of the frame is told, and what was last written there.
    views: wgpu::Buffer,
    views_group: wgpu::BindGroup,
    written: Vec<u8>,
    glyphs: Option<wgpu::Texture>,
    glyphs_view: wgpu::TextureView,
    /// Bound where no quad reads an image.
    blank: wgpu::TextureView,
    blank_group: wgpu::BindGroup,
    /// The images drawn so far, each bound beside the glyphs.
    images: HashMap<Rc<str>, wgpu::BindGroup>,
    layers: Vec<HeldLayer>,
    /// Groups' textures none shows now, kept for the frame.
    spare: Vec<Canvas>,
    /// Counts changes to the images and the glyphs.
    state: u64,
}

impl GuiPainter {
    pub(crate) fn new(
        device: &wgpu::Device,
        setup: Setup,
        faults: &crate::device::wgpu_renderer::Faults,
    ) -> GuiPainter {
        let buffer = |visibility, ty, has_dynamic_offset| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let view_layout = layout(
            "gui view",
            &[buffer(
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                wgpu::BufferBindingType::Uniform,
                true,
            )],
        );
        let gradient_layout = layout(
            "gui gradients",
            &[buffer(
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BufferBindingType::Storage { read_only: true },
                false,
            )],
        );
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let texture_layout = layout(
            "gui textures",
            &[texture(0), texture(1), sampler(2), sampler(3)],
        );
        let smooth = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gui"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // An interface in the world is seen at a slant.
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gui pixelated"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        // The device clears a new buffer and a new texture.
        let no_gradients = bind_buffer(
            device,
            &gradient_layout,
            &device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("no gui gradients"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            None,
        );
        let (views, views_group) = view_buffer(device, &view_layout, 8);
        let blank = texture_of(
            device,
            "gui blank",
            [1, 1],
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let blank_group = bind_textures(
            device,
            &texture_layout,
            [&blank, &blank],
            [&smooth, &nearest],
        );

        let work: Work<Pipelines> = {
            let device = device.clone();
            let faults = std::sync::Arc::clone(faults);
            let layouts = [
                view_layout.clone(),
                texture_layout.clone(),
                gradient_layout.clone(),
            ];
            Box::new(move || pipelines(&device, &layouts, setup, &faults))
        };
        GuiPainter {
            pipelines: Later::new(work),
            setup,
            view_layout,
            texture_layout,
            gradient_layout,
            smooth,
            nearest,
            no_gradients,
            views,
            views_group,
            written: Vec::new(),
            glyphs: None,
            glyphs_view: blank.clone(),
            blank,
            blank_group,
            images: HashMap::new(),
            layers: Vec::new(),
            spare: Vec::new(),
            state: 0,
        }
    }

    /// Starts making the pipelines on the runner.
    pub(crate) fn start(&mut self, run: &Runner) {
        self.pipelines.start(run);
    }

    /// Takes in the pipelines, if the runner has made them, and says whether they are
    /// ready.
    pub(crate) fn poll(&mut self) -> bool {
        self.pipelines.poll()
    }

    pub(crate) fn waits(&self) -> bool {
        self.pipelines.waits()
    }

    /// Makes the pipelines here, or waits for the runner to.
    pub(crate) fn now(&mut self) {
        self.pipelines.now();
    }

    pub(crate) fn failed(&self) -> Option<&str> {
        self.pipelines.failed()
    }

    /// The renderer now holds another image under this name.
    pub(crate) fn image_changed(&mut self, name: &str) {
        self.images.remove(name);
        self.state += 1;
    }

    /// Takes in a patch of the glyph atlas; see
    /// [`set_gui_glyphs`](crate::Renderer::set_gui_glyphs).
    pub(crate) fn set_glyphs(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        at: [u32; 2],
        [width, height]: [u32; 2],
        coverage: &[u8],
    ) {
        let most = device.limits().max_texture_dimension_2d;
        if size.iter().any(|side| *side == 0 || *side > most) {
            return;
        }
        let held = self.glyphs.as_ref().map(|glyphs| glyphs.size());
        if held.map(|held| [held.width, held.height]) != Some(size) {
            let glyphs = texture_of(
                device,
                "glyphs",
                size,
                wgpu::TextureFormat::R8Unorm,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            );
            self.glyphs_view = glyphs.create_view(&Default::default());
            self.glyphs = Some(glyphs);
            // Everything bound beside the old atlas is bound anew.
            self.images.clear();
            self.blank_group = self.bind(device, &self.blank);
            for layer in &mut self.layers {
                for group in &mut layer.groups {
                    group.canvas.group = bind_textures(
                        device,
                        &self.texture_layout,
                        [&self.glyphs_view, &group.canvas.view],
                        [&self.smooth, &self.nearest],
                    );
                }
            }
        }
        self.state += 1;
        let fits = |at: u32, side: u32, size: u32| at.checked_add(side).is_some_and(|e| e <= size);
        let (Some(glyphs), true) = (
            &self.glyphs,
            fits(at[0], width, size[0])
                && fits(at[1], height, size[1])
                && width > 0
                && height > 0
                && coverage.len() == width as usize * height as usize,
        ) else {
            return;
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: glyphs,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: at[0],
                    y: at[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            coverage,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// A texture bound beside the glyphs.
    fn bind(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        bind_textures(
            device,
            &self.texture_layout,
            [&self.glyphs_view, view],
            [&self.smooth, &self.nearest],
        )
    }

    /// Readies the frame's layers: sends what has changed, and draws the groups whose
    /// textures it changed. `picture` is the size in pixels of what screen layers are
    /// drawn over, `drawn` how many of its rows the world is drawn at. Returns whether
    /// all of it can be drawn.
    pub(crate) fn prepare<'t>(
        &mut self,
        job: Job<'_, 't>,
        layers: &[GuiLayer],
        camera: &Camera,
        picture: [u32; 2],
        rows: u32,
    ) -> bool {
        if layers.is_empty() {
            self.layers.clear();
            self.spare.clear();
            return true;
        }
        let Job {
            device,
            queue,
            encoder,
            image,
            timed,
            mark,
        } = job;
        self.sync(device, queue, layers, image);

        let aspect = picture[0] as f32 / picture[1].max(1) as f32;
        let world = math::view_projection(camera, aspect);
        // The world's units a pixel of the picture covers, one unit ahead of the eye.
        let pixel = 2.0 * math::half_height(camera.field_of_view) / rows.max(1) as f32;
        let mut views = Vec::with_capacity(layers.len() * VIEW_STRIDE);
        for layer in layers {
            let view = match layer.place {
                GuiPlace::Screen { offset } => screen_view(offset, picture, self.setup.screen),
                GuiPlace::World {
                    origin,
                    right,
                    down,
                    light,
                    ..
                } => world_view(
                    &world,
                    pixel,
                    [origin, right, down],
                    light,
                    self.setup.world,
                ),
            };
            push_view(&mut views, &view);
        }
        // Then each group whose texture is to be drawn.
        let mut redraw = Vec::new();
        for (index, layer) in self.layers.iter().enumerate() {
            for (inner, group) in layer.groups.iter().enumerate() {
                if group.drawn != Some(self.state) {
                    redraw.push((index, inner, (views.len()) as u32));
                    push_view(&mut views, &group_view(&group.lies, group.canvas.size));
                }
            }
        }
        if views.len() as u64 > self.views.size() {
            (self.views, self.views_group) = view_buffer(
                device,
                &self.view_layout,
                (views.len() / VIEW_STRIDE).next_power_of_two(),
            );
            self.written.clear();
        }
        if views != self.written {
            queue.write_buffer(&self.views, 0, &views);
            self.written = views;
        }

        let Some(pipelines) = self.pipelines.get() else {
            return false;
        };
        for (index, inner, view) in redraw {
            let layer = &self.layers[index];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gui group"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &layer.groups[inner].canvas.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timed(false),
                ..Default::default()
            });
            mark(&mut pass, "between passes");
            pass.set_pipeline(&pipelines.group);
            self.draw(&mut pass, layer, &layer.groups[inner].batches, view);
            mark(&mut pass, "gui");
            drop(pass);
            self.layers[index].groups[inner].drawn = Some(self.state);
        }
        true
    }

    /// Makes the held layers those of the frame.
    fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layers: &[GuiLayer],
        image: &dyn Fn(&str) -> Option<wgpu::TextureView>,
    ) {
        let as_held = self.layers.len() == layers.len()
            && self
                .layers
                .iter()
                .zip(layers)
                .all(|(held, layer)| Rc::ptr_eq(&held.shapes, &layer.shapes));
        if !as_held {
            // A held layer that is still wanted stays with its shapes; the buffers of
            // the others serve what is new.
            let mut held: HashMap<*const GuiShapes, Vec<HeldLayer>> = HashMap::new();
            for layer in self.layers.drain(..) {
                held.entry(Rc::as_ptr(&layer.shapes))
                    .or_default()
                    .push(layer);
            }
            let kept: Vec<Option<HeldLayer>> = layers
                .iter()
                .map(|layer| held.get_mut(&Rc::as_ptr(&layer.shapes))?.pop())
                .collect();
            let mut old: Vec<wgpu::Buffer> = Vec::new();
            for layer in held.into_values().flatten() {
                old.push(layer.quads);
                self.spare
                    .extend(layer.groups.into_iter().map(|group| group.canvas));
            }
            for (layer, kept) in layers.iter().zip(kept) {
                let layer =
                    kept.unwrap_or_else(|| self.upload(device, queue, &layer.shapes, &mut old));
                self.layers.push(layer);
            }
            // What a layer remade this frame did not take again is let go.
            self.spare.clear();
        }
        let state = self.state;
        for layer in &mut self.layers {
            if layer.made == state {
                continue;
            }
            layer.made = state;
            // Which images have come decides what is drawn.
            let shapes = &layer.shapes;
            let groups = shapes.groups.len();
            layer.batches = batches(shapes, shapes.main.clone(), groups, &|n| image(n).is_some());
            for (index, group) in layer.groups.iter_mut().enumerate() {
                let quads = shapes.groups[index].quads.clone();
                group.batches = batches(shapes, quads, index, &|name| image(name).is_some());
            }
        }
        for layer in &self.layers {
            let runs = layer.groups.iter().map(|group| &group.batches);
            for batch in runs.chain([&layer.batches]).flatten() {
                let Texture::Image(name) = &batch.texture else {
                    continue;
                };
                if !self.images.contains_key(name) {
                    if let Some(view) = image(name) {
                        let group = bind_textures(
                            device,
                            &self.texture_layout,
                            [&self.glyphs_view, &view],
                            [&self.smooth, &self.nearest],
                        );
                        self.images.insert(Rc::clone(name), group);
                    }
                }
            }
        }
    }

    /// Puts a layer's shapes on the device, in one of the `old` buffers if one is large
    /// enough.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shapes: &Rc<GuiShapes>,
        old: &mut Vec<wgpu::Buffer>,
    ) -> HeldLayer {
        let most = device.limits().max_texture_dimension_2d;
        let groups: Vec<HeldGroup> = shapes
            .groups
            .iter()
            .map(|group| {
                let lies = lies(group.bounds, most);
                HeldGroup {
                    canvas: self.canvas(device, lies.size, most),
                    lies,
                    batches: Vec::new(),
                    drawn: None,
                }
            })
            .collect();
        let lie: Vec<([f32; 4], Lies)> = shapes
            .groups
            .iter()
            .zip(&groups)
            .map(|(group, held)| (group.bounds, held.lies))
            .collect();

        let mut bytes = Vec::with_capacity(shapes.quads.len() * QUAD_BYTES);
        for quad in &shapes.quads {
            bytes.extend_from_slice(&encoded(quad, &lie, shapes.gradients.len()));
        }
        let fits = old
            .iter()
            .position(|buffer| buffer.size() >= bytes.len() as u64);
        let quads = match fits {
            Some(index) => old.swap_remove(index),
            None => device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("gui quads"),
                size: bytes.len().max(QUAD_BYTES).next_power_of_two() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        };
        if !bytes.is_empty() {
            queue.write_buffer(&quads, 0, &bytes);
        }

        let gradients = (!shapes.gradients.is_empty()).then(|| {
            let bytes: Vec<u8> = packed(&shapes.gradients)
                .iter()
                .flatten()
                .flat_map(|value| value.to_le_bytes())
                .collect();
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("gui gradients"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, &bytes);
            let group = bind_buffer(device, &self.gradient_layout, &buffer, None);
            (buffer, group)
        });
        HeldLayer {
            shapes: Rc::clone(shapes),
            quads,
            gradients,
            batches: Vec::new(),
            groups,
            // Its batches are made next.
            made: u64::MAX,
        }
    }

    /// A texture for a group of `size` texels: a spare one if one is that large and no
    /// larger than it would be made.
    fn canvas(&mut self, device: &wgpu::Device, size: [u32; 2], most: u32) -> Canvas {
        let size = size.map(|side| side.next_multiple_of(GROUP_STEP).min(most));
        if let Some(index) = self.spare.iter().position(|canvas| canvas.size == size) {
            return self.spare.swap_remove(index);
        }
        let view = texture_of(
            device,
            "gui group",
            size,
            GROUP_FORMAT,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let group = self.bind(device, &view);
        Canvas { size, view, group }
    }

    /// Draws a layer's batches with the pipeline that is set, seen as the view at
    /// `view` in the views' buffer says.
    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        layer: &HeldLayer,
        batches: &[Batch],
        view: u32,
    ) {
        if batches.is_empty() {
            return;
        }
        let gradients = layer.gradients.as_ref();
        pass.set_bind_group(0, &self.views_group, &[view]);
        pass.set_bind_group(2, gradients.map_or(&self.no_gradients, |g| &g.1), &[]);
        pass.set_vertex_buffer(0, layer.quads.slice(..));
        for batch in batches {
            let textures = match &batch.texture {
                Texture::Any => Some(&self.blank_group),
                Texture::Image(name) => self.images.get(name),
                Texture::Group(index) => layer.groups.get(*index).map(|g| &g.canvas.group),
            };
            if let Some(textures) = textures {
                pass.set_bind_group(1, textures, &[]);
                pass.draw(0..4, batch.quads.clone());
            }
        }
    }

    /// Draws the layers in the world: those the world can hide, then those shown over
    /// it, each in the order given.
    pub(crate) fn draw_world(&self, pass: &mut wgpu::RenderPass<'_>, layers: &[GuiLayer]) {
        let Some(pipelines) = self.pipelines.get() else {
            return;
        };
        for over in [false, true] {
            let mut set = false;
            for (index, (layer, held)) in layers.iter().zip(&self.layers).enumerate() {
                if !matches!(layer.place, GuiPlace::World { on_top, .. } if on_top == over) {
                    continue;
                }
                if !set {
                    pass.set_pipeline(if over {
                        &pipelines.on_top
                    } else {
                        &pipelines.world
                    });
                    set = true;
                }
                self.draw(pass, held, &held.batches, (index * VIEW_STRIDE) as u32);
            }
        }
    }

    /// Whether any of the layers is over the picture and can be drawn.
    pub(crate) fn has_screen(&self, layers: &[GuiLayer]) -> bool {
        self.pipelines.get().is_some()
            && layers
                .iter()
                .any(|layer| matches!(layer.place, GuiPlace::Screen { .. }))
    }

    /// Draws the layers over the picture, in the order given.
    pub(crate) fn draw_screen(&self, pass: &mut wgpu::RenderPass<'_>, layers: &[GuiLayer]) {
        let Some(pipelines) = self.pipelines.get() else {
            return;
        };
        pass.set_pipeline(&pipelines.screen);
        for (index, (layer, held)) in layers.iter().zip(&self.layers).enumerate() {
            if matches!(layer.place, GuiPlace::Screen { .. }) {
                self.draw(pass, held, &held.batches, (index * VIEW_STRIDE) as u32);
            }
        }
    }
}

/// What [`GuiPainter::prepare`] works with.
pub(crate) struct Job<'a, 't> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// The image held under a name.
    pub image: &'a dyn Fn(&str) -> Option<wgpu::TextureView>,
    /// What a pass writes for the frame's timer, given whether it is the last.
    pub timed: &'a mut dyn FnMut(bool) -> Option<wgpu::RenderPassTimestampWrites<'t>>,
    /// Stamps what the time up to now was spent on.
    pub mark: &'a mut dyn FnMut(&mut wgpu::RenderPass<'_>, &'static str),
}

/// A view as the shader is told it.
struct View {
    matrix: Mat4,
    light: [f32; 3],
    /// What the target takes: 0 sRGB numbers, 1 linear light, 2 sRGB numbers of what
    /// the light leaves.
    takes: f32,
    /// How many pixels wider a quad is drawn for each unit of clip w.
    margin: f32,
}

fn push_view(out: &mut Vec<u8>, view: &View) {
    let start = out.len();
    let [r, g, b] = view.light;
    let rest = [r, g, b, 0.0, view.takes, view.margin, 0.0, 0.0];
    let floats = view.matrix.iter().flatten().chain(&rest);
    out.extend(floats.flat_map(|value| value.to_le_bytes()));
    debug_assert_eq!(out.len() - start, VIEW_FLOATS * 4);
    out.resize(start + VIEW_STRIDE, 0);
}

/// The matrix that maps a rectangle of a layer, from `origin` for `size` pixels, over
/// a whole target.
fn flat(origin: [f32; 2], size: [f32; 2]) -> Mat4 {
    let [x, y] = [2.0 / size[0], -2.0 / size[1]];
    [
        [x, 0.0, 0.0, 0.0],
        [0.0, y, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [-origin[0] * x - 1.0, -origin[1] * y + 1.0, 0.0, 1.0],
    ]
}

fn screen_view(offset: [f32; 2], picture: [u32; 2], format: wgpu::TextureFormat) -> View {
    View {
        matrix: flat(offset.map(|by| -by), picture.map(|side| side as f32)),
        light: [1.0; 3],
        takes: if is_srgb(format) { 1.0 } else { 0.0 },
        margin: 1.0,
    }
}

fn group_view(lies: &Lies, canvas: [u32; 2]) -> View {
    View {
        matrix: flat(lies.origin, canvas.map(|side| side as f32 / lies.scale)),
        light: [1.0; 3],
        takes: 0.0,
        margin: 1.0 / lies.scale,
    }
}

/// `pixel` is how many studs a pixel of the picture covers one stud from the eye.
fn world_view(
    world: &Mat4,
    pixel: f32,
    [origin, right, down]: [[f32; 3]; 3],
    light: [f32; 3],
    format: wgpu::TextureFormat,
) -> View {
    let four = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let plane = [
        four(right, 0.0),
        four(down, 0.0),
        [0.0; 4],
        four(origin, 1.0),
    ];
    let long = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let studs = long(right).min(long(down));
    View {
        matrix: math::multiply(world, &plane),
        light,
        takes: if is_srgb(format) { 1.0 } else { 2.0 },
        // A little more than a pixel, for a layer seen at a slant.
        margin: if studs > 0.0 {
            1.5 * pixel / studs
        } else {
            0.0
        },
    }
}

/// Where the texture of a group with these bounds lies: on the layer's whole pixels, at
/// its own scale unless it is larger than `most`.
fn lies(bounds: [f32; 4], most: u32) -> Lies {
    let edge = |value: f32| {
        if value.is_finite() {
            value.clamp(-FARTHEST, FARTHEST)
        } else {
            0.0
        }
    };
    let [left, top] = [edge(bounds[0]).floor(), edge(bounds[1]).floor()];
    let wide = (edge(bounds[2]).ceil() - left).max(1.0);
    let tall = (edge(bounds[3]).ceil() - top).max(1.0);
    let scale = (most as f32 / wide.max(tall)).min(1.0);
    let side = |pixels: f32| ((pixels * scale).ceil() as u32).clamp(1, most);
    Lies {
        origin: [left, top],
        scale,
        size: [side(wide), side(tall)],
    }
}

/// The draws that cover `range` of the shapes' quads in order: as few as the images they
/// read allow. A quad is left out whose image `has` not come, or which shows a group
/// that is not before `groups`.
fn batches(
    shapes: &GuiShapes,
    range: Range<u32>,
    groups: usize,
    has: &dyn Fn(&str) -> bool,
) -> Vec<Batch> {
    let end = range.end.min(shapes.quads.len() as u32);
    let mut out: Vec<Batch> = Vec::new();
    // The last name asked about: quads that read one image mostly come together.
    let mut asked: Option<(&Rc<str>, bool)> = None;
    for index in range.start.min(end)..end {
        let texture = match &shapes.quads[index as usize].paint {
            GuiPaint::Solid | GuiPaint::Glyph { .. } => Texture::Any,
            GuiPaint::Image { name, .. } => {
                let known = asked.filter(|(last, _)| *last == name).map(|(_, has)| has);
                let come = known.unwrap_or_else(|| has(name));
                asked = Some((name, come));
                if !come {
                    continue;
                }
                Texture::Image(Rc::clone(name))
            }
            GuiPaint::Group(group) => {
                if *group as usize >= groups {
                    continue;
                }
                Texture::Group(*group as usize)
            }
        };
        if let Some(last) = out.last_mut().filter(|last| last.quads.end == index) {
            if texture == Texture::Any || last.texture == texture {
                last.quads.end += 1;
                continue;
            }
            if last.texture == Texture::Any {
                last.texture = texture;
                last.quads.end += 1;
                continue;
            }
        }
        out.push(Batch {
            texture,
            quads: index..index + 1,
        });
    }
    out
}

/// A quad as the device takes it, in the order `gui.wgsl` declares it. `groups` says
/// what each group covers and where its texture lies.
fn encoded(quad: &GuiQuad, groups: &[([f32; 4], Lies)], gradients: usize) -> [u8; QUAD_BYTES] {
    let (paint, uv, tile) = match &quad.paint {
        GuiPaint::Solid => (0, [0.0; 4], [1.0; 2]),
        GuiPaint::Glyph { uv } => (1, *uv, [1.0; 2]),
        GuiPaint::Image {
            uv,
            tile,
            pixelated,
            ..
        } => (if *pixelated { 3 } else { 2 }, *uv, *tile),
        GuiPaint::Group(index) => {
            let uv = groups.get(*index as usize).map_or([0.0; 4], |(b, lies)| {
                let texel = |value: f32, axis: usize| (value - lies.origin[axis]) * lies.scale;
                [
                    texel(b[0], 0),
                    texel(b[1], 1),
                    texel(b[2], 0),
                    texel(b[3], 1),
                ]
            });
            (4, uv, [1.0; 2])
        }
    };
    let (sin, cos) = quad.rotation.to_radians().sin_cos();
    let clip = quad.clip.map(|edge| edge.clamp(-FARTHEST, FARTHEST));
    let (low, high, join, banded) = match quad.band {
        None => (0.0, 0.0, 0, 0),
        Some((low, high, join)) => (low, high, join as u32, 1),
    };
    let gradient = quad
        .gradient
        .filter(|index| (*index as usize) < gradients)
        .unwrap_or(NO_GRADIENT);
    let floats = [
        [quad.centre[0], quad.centre[1], quad.half[0], quad.half[1]],
        clip,
        quad.corners,
        quad.colour,
        uv,
        [tile[0], tile[1], cos, sin],
        [low, high, 0.0, 0.0],
    ];
    let mut out = [0; QUAD_BYTES];
    let words = floats
        .iter()
        .flatten()
        .map(|value| value.to_le_bytes())
        .chain([paint, join, banded, gradient].map(u32::to_le_bytes));
    for (to, from) in out.chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&from);
    }
    out
}

/// Gradients as the shader reads them: two entries for each, then all their stops.
fn packed(gradients: &[GuiGradient]) -> Vec<[f32; 4]> {
    let mut heads = Vec::with_capacity(gradients.len() * 2);
    let mut stops: Vec<[f32; 4]> = Vec::new();
    let first = gradients.len() * 2;
    for gradient in gradients {
        let tile = match gradient.tile {
            GuiGradientTile::Clamp => 0.0,
            GuiGradientTile::Repeat => 1.0,
            GuiGradientTile::Mirror => 2.0,
        };
        let colour = first + stops.len();
        stops.extend(
            gradient
                .stops_colour
                .iter()
                .map(|(t, c)| [*t, c[0], c[1], c[2]]),
        );
        if gradient.stops_colour.is_empty() {
            stops.push([0.0, 1.0, 1.0, 1.0]);
        }
        let alpha = first + stops.len();
        stops.extend(gradient.stops_alpha.iter().map(|(t, a)| [*t, *a, 0.0, 0.0]));
        if gradient.stops_alpha.is_empty() {
            stops.push([0.0, 1.0, 0.0, 0.0]);
        }
        let end = first + stops.len();
        heads.push([gradient.along[0], gradient.along[1], gradient.start, tile]);
        heads.push([colour, alpha - colour, alpha, end - alpha].map(|n| n as f32));
    }
    heads.extend(stops);
    heads
}

fn texture_of(
    device: &wgpu::Device,
    label: &str,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// A buffer bound at 0: `size` bytes of it at a time, or the whole.
fn bind_buffer(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    size: Option<u64>,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("gui"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: size.and_then(std::num::NonZeroU64::new),
            }),
        }],
    })
}

/// A buffer with room for `count` views, and it bound.
fn view_buffer(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    count: usize,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gui views"),
        size: (count * VIEW_STRIDE) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = bind_buffer(device, layout, &buffer, Some(VIEW_FLOATS as u64 * 4));
    (buffer, group)
}

/// The glyphs and one other texture, ready to bind.
fn bind_textures(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    [glyphs, image]: [&wgpu::TextureView; 2],
    [smooth, nearest]: [&wgpu::Sampler; 2],
) -> wgpu::BindGroup {
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("gui textures"),
        layout,
        entries: &[
            entry(0, wgpu::BindingResource::TextureView(glyphs)),
            entry(1, wgpu::BindingResource::TextureView(image)),
            entry(2, wgpu::BindingResource::Sampler(smooth)),
            entry(3, wgpu::BindingResource::Sampler(nearest)),
        ],
    })
}

/// The pipelines that draw quads into each kind of target.
fn pipelines(
    device: &wgpu::Device,
    layouts: &[wgpu::BindGroupLayout; 3],
    setup: Setup,
    faults: &crate::device::wgpu_renderer::Faults,
) -> Pipelines {
    let shader = crate::device::wgpu_renderer::shader(device, "gui", SOURCE, faults);
    let groups = layouts.each_ref().map(Some);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("gui"),
        bind_group_layouts: &groups,
        immediate_size: 0,
    });
    const QUAD: [wgpu::VertexAttribute; 8] = [
        attribute(0, wgpu::VertexFormat::Float32x4),
        attribute(1, wgpu::VertexFormat::Float32x4),
        attribute(2, wgpu::VertexFormat::Float32x4),
        attribute(3, wgpu::VertexFormat::Float32x4),
        attribute(4, wgpu::VertexFormat::Float32x4),
        attribute(5, wgpu::VertexFormat::Float32x4),
        attribute(6, wgpu::VertexFormat::Float32x2),
        attribute(7, wgpu::VertexFormat::Uint32x4),
    ];
    // `depth` is what a target with depth compares, and which way it leans.
    let make = |label, format, depth: Option<(wgpu::CompareFunction, wgpu::DepthBiasState)>| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: QUAD_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &QUAD,
                })],
            },
            // Seen from both sides.
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: depth.map(|(compare, bias)| wgpu::DepthStencilState {
                format: setup.depth,
                depth_write_enabled: Some(false),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias,
            }),
            multisample: wgpu::MultisampleState {
                count: if depth.is_some() { setup.samples } else { 1 },
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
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
