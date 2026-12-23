//! [`Renderer`] on `wgpu`: Vulkan, Direct3D or Metal natively, WebGPU in a browser.

use std::collections::HashMap;
use std::rc::Rc;

use wgpu::util::DeviceExt;

use crate::device::later::{Later, Runner};
use crate::effects::{self, EffectPainter};
use crate::frame::frame_timer::{self, FrameTimer};
use crate::frame::plan::{self, Plan, INSTANCE_FLOATS, VERTEX_FLOATS};
use crate::frame::stamps::Stamps;
use crate::gui::overlay::OverlayPainter;
use crate::gui::{self, GuiPainter};
use crate::highlight::{self, HighlightPainter};
use crate::lighting::light::{self, Lit};
use crate::lighting::local_lights::{self, LocalLights};
use crate::lighting::shadow::{self, Drawn, Redraw, CASCADES};
use crate::math;
use crate::models::model_painter::{self, ModelPainter};
use crate::parts::mesh::meshes;
use crate::post::{self, PostPainter};
use crate::sky::{self, Small};
use crate::terrain::grass::Reach;
use crate::terrain::terrain_painter::{self, TerrainPainter};
use crate::{
    Detail, Frame, Image, MapKind, ModelMap, ModelMesh, Overlay, Pointer, Presented, RenderError,
    Renderer, Sky, Vignette,
};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// How many samples each pixel of the picture has, to smooth the edges of blocks.
pub(crate) const SAMPLES: u32 = 4;
/// How many studs wide a shadow's edge is at a `ShadowSoftness` of 1.
const SHADOW_EDGE_PER_SOFTNESS: f32 = 3.75;

/// How many studs towards the light a caster must stand before it shades a point
/// fully. Nearer casters shade less, which is why a small part resting on a face
/// hardly shades the face beside it. Fitted to Studio.
const SHADOW_GAP: f32 = 2.5;
/// The side of each of the sun's shadow maps, in texels.
const SHADOW_SIZE: u32 = 2048;
/// The sky images now bound: their names, the bind group and the sky's light.
type BoundSky = (Vec<Option<Rc<str>>>, wgpu::BindGroup, [[f32; 3]; 6]);

/// How many cells each sky image is cut into each way to place the stars.
const STAR_CELLS: f32 = 64.0;

/// An image on the device.
pub(crate) struct Held {
    /// Ready to bind for a block's surface.
    group: wgpu::BindGroup,
    pub(crate) view: wgpu::TextureView,
    /// The image a few pixels each way, for working out the sky's light.
    small: Small,
    /// The image and its smaller copies, which terrain copies into its own.
    pub(crate) texture: wgpu::Texture,
}

/// What a frame is drawn into before it is brought down to one sample a pixel.
struct Targets {
    color: wgpu::TextureView,
    /// The same, viewed as an interface over the picture is mixed: for the highlights.
    flat: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// What is solid, one sample a pixel, which the water mirrors and is seen through.
    solid: wgpu::TextureView,
    /// The share of the picture's width and height they are drawn at.
    resolution: f32,
    /// Where it is less than all, the picture as drawn, one sample a pixel, and that
    /// ready to bind to be stretched over what is shown.
    small: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

/// The two pipelines that draw blocks.
struct BlockPipelines {
    /// Draws what hides the things behind it.
    solid: wgpu::RenderPipeline,
    /// Draws over what is there and hides nothing.
    overlay: wgpu::RenderPipeline,
}

/// What the block pipelines are made from.
struct BlockMaker {
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    /// Whether the shader draws the materials' patterns.
    patterned: bool,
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
struct Blocks {
    made: Later<BlockPipelines>,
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
    fn new(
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
    fn may_make(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(warmed) = &self.warmed {
            return warmed.get();
        }
        true
    }

    fn made(&self) -> Option<&BlockPipelines> {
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

/// The `wgpu` renderer, drawing to one window or canvas.
pub struct WgpuRenderer {
    /// `None` where pictures are only taken, never shown.
    surface: Option<wgpu::Surface<'static>>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    description: String,
    targets: Targets,
    /// The pipelines that draw blocks of a material with no pattern, whose shader
    /// leaves the patterns out and so compiles fast.
    plain: Blocks,
    /// The pipelines that draw every material, patterns and all.
    patterned: Blocks,
    /// Whether the last frame drew every block with the pipelines it is meant to be
    /// drawn with.
    whole: bool,
    /// Draws the sky behind everything.
    sky: Later<wgpu::RenderPipeline>,
    /// Stretches a picture drawn smaller than it is shown.
    stretch: Later<wgpu::RenderPipeline>,
    /// Draws the depth of blocks into a shadow map, and clears a part of one.
    shadow: Later<(wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    /// Draws the mouse pointer over the picture, and where it tells the shader to.
    pointer: Later<wgpu::RenderPipeline>,
    /// Draws it over the finished picture instead, where an interface is over that.
    pointer_last: Later<wgpu::RenderPipeline>,
    pointer_place: wgpu::Buffer,
    pointer_group: wgpu::BindGroup,
    /// Draws the vignette over the picture, and the colour it tells the shader.
    vignette: Later<wgpu::RenderPipeline>,
    vignette_colour: wgpu::Buffer,
    vignette_group: wgpu::BindGroup,
    /// Draws the overlay over the finished picture.
    overlay: OverlayPainter,
    /// Draws the frame's interfaces.
    gui: GuiPainter,
    /// The format the finished picture is viewed as to draw an interface over it: one
    /// that takes sRGB numbers, where the device can view it so.
    flat: wgpu::TextureFormat,
    /// Draws voxel terrain.
    terrain: TerrainPainter,
    /// Draws custom meshes.
    models: ModelPainter,
    /// Draws highlights over what they mark.
    highlights: HighlightPainter,
    /// Draws particles, beams and trails.
    effects: EffectPainter,
    post: PostPainter,
    /// The lights in the world.
    local_lights: LocalLights,
    globals: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    /// One layer of the shadow maps, and what tells the shadow pass where it lies.
    shadow_maps: Vec<(wgpu::TextureView, wgpu::Buffer, wgpu::BindGroup)>,
    image_layout: wgpu::BindGroupLayout,
    sky_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sky_sampler: wgpu::Sampler,
    white: Held,
    images: HashMap<String, Held>,
    /// The sky's images ready to bind, the names they were bound from, and the light
    /// they give a face turned square to each of the six directions.
    sky_group: Option<BoundSky>,
    mesh: wgpu::Buffer,
    instances: wgpu::Buffer,
    /// How many instances the instance buffer has room for.
    instance_room: usize,
    /// Where the host runs what is slow to make, if it gave somewhere.
    runner: Option<Runner>,
    /// Whether the host readies what frames need, having called
    /// [`Renderer::prepare`].
    host_prepares: bool,
    /// The first error the device reported.
    faults: Faults,
    /// What each part of a frame costs the device, where it was asked to measure.
    stamps: Option<Stamps>,
    /// How long the device takes over a whole frame, once the host has asked.
    timer: Option<FrameTimer>,
    /// How much detail is drawn.
    detail: Detail,
    /// What each shadow map was last drawn from, if it holds a drawing.
    drawn_maps: [Option<Drawn>; CASCADES],
}

/// The first error a device reported, kept for the host to be told.
pub(crate) type Faults = std::sync::Arc<std::sync::Mutex<Option<String>>>;

/// A shader made from WGSL `source`. One that does not compile is told in `faults`
/// with the words of why, where the device gives them at once, as natively; the
/// device's own error says only that it did not.
pub(crate) fn shader(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    faults: &Faults,
) -> wgpu::ShaderModule {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let info = std::future::Future::poll(
        std::pin::pin!(module.get_compilation_info()),
        &mut std::task::Context::from_waker(std::task::Waker::noop()),
    );
    if let std::task::Poll::Ready(info) = info {
        let errors: Vec<String> = info
            .messages
            .iter()
            .filter(|said| said.message_type == wgpu::CompilationMessageType::Error)
            .map(|said| match said.location {
                Some(at) => format!(
                    "line {} column {}: {}",
                    at.line_number, at.line_position, said.message
                ),
                None => said.message.clone(),
            })
            .collect();
        if !errors.is_empty() {
            if let Ok(mut kept) = faults.lock() {
                *kept = Some(format!(
                    "the {label} shader does not compile: {}",
                    errors.join("; ")
                ));
            }
        }
    }
    module
}

/// The first error `faults` kept, else why the first of the `named` pipelines whose
/// work failed did.
fn fault_of(faults: &Faults, named: &[(&str, Option<&str>)]) -> Option<String> {
    if let Some(error) = faults.lock().ok().and_then(|kept| kept.clone()) {
        return Some(error);
    }
    named.iter().find_map(|(name, failed)| {
        failed.map(|why| format!("the {name} pipeline could not be made: {why}"))
    })
}

/// Has `device` keep its first error rather than panic on whichever thread caused it:
/// natively a pipeline's thread, which nothing would then hear from again.
fn catch_errors(device: &wgpu::Device) -> Faults {
    let faults = Faults::default();
    let kept = std::sync::Arc::clone(&faults);
    device.on_uncaptured_error(std::sync::Arc::new(move |error: wgpu::Error| {
        if let Ok(mut kept) = kept.lock() {
            kept.get_or_insert_with(|| error.to_string());
        }
    }));
    faults
}

/// Whether a shown picture waits for the display.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Present {
    /// Each picture is shown when the display next shows one, so none is torn and
    /// frames keep the display's pace.
    #[default]
    Synced,
    /// Each picture is shown as soon as it is drawn: for a window no one sees, whose
    /// frames would otherwise wait on a display, which on some machines takes far
    /// longer than a frame.
    Unsynced,
}

/// What the machine's graphics are reached through: the first thing made, from which
/// a window's [`WindowSurface`] and the [`Graphics`] device are made.
#[derive(Clone)]
pub struct Instance(wgpu::Instance);

impl Instance {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Instance {
        Instance(wgpu::Instance::default())
    }

    /// What draws to `target`, a window or canvas. Made where the window's handle is
    /// to be had: natively, the thread that runs the window's events.
    pub fn surface(
        &self,
        target: impl Into<wgpu::SurfaceTarget<'static>>,
    ) -> Result<WindowSurface, RenderError> {
        self.0
            .create_surface(target)
            .map(WindowSurface)
            .map_err(|error| RenderError::Surface(error.to_string()))
    }
}

/// What draws to a window or canvas, before a device is readied to draw to it.
pub struct WindowSurface(wgpu::Surface<'static>);

/// A machine's graphics device, made before there is a window to draw to: a host
/// can make it while its window opens. [`Graphics::attach`] then readies it to draw to
/// the window.
pub struct Graphics {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    gpu: Gpu,
    /// Whether the device was asked for what measuring a frame's parts needs.
    timed: bool,
}

impl Graphics {
    /// The device of the adapter `gpu` names.
    pub async fn request(instance: &Instance, gpu: Gpu) -> Result<Graphics, RenderError> {
        Self::requested(instance, gpu, false).await
    }

    /// [`Graphics::request`], with what measuring each part of a frame on the device
    /// needs, where the adapter offers it: for a host that measures, never in a normal
    /// run. See [`Renderer::pass_times`](crate::Renderer::pass_times).
    pub async fn request_timed(instance: &Instance, gpu: Gpu) -> Result<Graphics, RenderError> {
        Self::requested(instance, gpu, true).await
    }

    async fn requested(
        instance: &Instance,
        gpu: Gpu,
        timed: bool,
    ) -> Result<Graphics, RenderError> {
        let instance = instance.0.clone();
        let (adapter, device, queue) = device_for(&instance, gpu, None, timed).await?;
        Ok(Graphics {
            instance,
            adapter,
            device,
            queue,
            gpu,
            timed,
        })
    }

    /// Readies the device to draw to `surface`, made from the same [`Instance`], of
    /// the given size in pixels, presenting as `present` says. Where the adapter
    /// cannot draw to it, the one `gpu` names among those that can is asked for
    /// instead.
    pub async fn attach(
        self,
        surface: WindowSurface,
        width: u32,
        height: u32,
        present: Present,
    ) -> Result<Attached, RenderError> {
        let surface = surface.0;
        let (adapter, device, queue) = if self.adapter.is_surface_supported(&surface) {
            (self.adapter, self.device, self.queue)
        } else {
            device_for(&self.instance, self.gpu, Some(&surface), self.timed).await?
        };
        Attached::new(surface, &adapter, device, queue, [width, height], present)
    }

    /// Readies the device to take pictures of the given size in pixels with
    /// [`Renderer::capture`](crate::Renderer::capture), with no window: a frame
    /// rendered is drawn and never shown. `encodes` is whether what is drawn into encodes sRGB itself, as most
    /// windows do and a browser's canvas does not.
    pub fn off_screen(self, width: u32, height: u32, encodes: bool) -> Attached {
        let format = if encodes {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let info = self.adapter.get_info();
        let flags = self.adapter.get_downlevel_capabilities().flags;
        let flat = if flags.contains(wgpu::DownlevelFlags::VIEW_FORMATS) {
            format.remove_srgb_suffix()
        } else {
            format
        };
        Attached {
            surface: None,
            device: self.device,
            queue: self.queue,
            config: wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: width.max(1),
                height: height.max(1),
                present_mode: wgpu::PresentMode::AutoNoVsync,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: view_formats(format, flat),
                color_space: Default::default(),
            },
            flat,
            description: format!("{} ({:?}), off screen", info.name, info.backend),
        }
    }
}

/// A device readied to draw to a window or canvas, which
/// [`WgpuRenderer::attached`] draws with.
pub struct Attached {
    surface: Option<wgpu::Surface<'static>>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    flat: wgpu::TextureFormat,
    description: String,
}

impl Attached {
    fn new(
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        [width, height]: [u32; 2],
        present: Present,
    ) -> Result<Attached, RenderError> {
        let info = adapter.get_info();
        let description = format!("{} ({:?})", info.name, info.backend);
        let mut config = surface
            .get_default_config(adapter, width.max(1), height.max(1))
            .ok_or_else(|| RenderError::Surface("the adapter cannot draw to it".to_owned()))?;
        if present == Present::Unsynced {
            config.present_mode = wgpu::PresentMode::AutoNoVsync;
        }
        let flags = adapter.get_downlevel_capabilities().flags;
        let viewed =
            wgpu::DownlevelFlags::VIEW_FORMATS | wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS;
        let flat = if flags.contains(viewed) {
            config.format.remove_srgb_suffix()
        } else {
            config.format
        };
        config.view_formats = view_formats(config.format, flat);
        surface.configure(&device, &config);
        Ok(Attached {
            surface: Some(surface),
            device,
            queue,
            config,
            flat,
            description,
        })
    }
}

/// What a texture of `format` must be made to be viewed as too, to be viewed as `flat`.
fn view_formats(
    format: wgpu::TextureFormat,
    flat: wgpu::TextureFormat,
) -> Vec<wgpu::TextureFormat> {
    if flat == format {
        Vec::new()
    } else {
        vec![flat]
    }
}

/// The adapter `gpu` names, among those that can draw to `surface` if one is given,
/// and its device.
async fn device_for(
    instance: &wgpu::Instance,
    gpu: Gpu,
    surface: Option<&wgpu::Surface<'static>>,
    timed: bool,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), RenderError> {
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: surface,
            power_preference: match gpu {
                Gpu::Best => wgpu::PowerPreference::HighPerformance,
                Gpu::Low => wgpu::PowerPreference::LowPower,
            },
            ..Default::default()
        })
        .await
        .map_err(|error| RenderError::NoAdapter(error.to_string()))?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("placewright"),
            // Timing a whole frame costs nothing until a host asks for it.
            required_features: adapter.features()
                & if timed {
                    frame_timer::FEATURES | crate::frame::stamps::FEATURES
                } else {
                    frame_timer::FEATURES
                },
            ..Default::default()
        })
        .await
        .map_err(|error| RenderError::Device(error.to_string()))?;
    Ok((adapter, device, queue))
}

/// A pipeline that draws a strip of four corners over the picture, whatever its
/// depth: the pointer's or the vignette's. If `last`, over the finished picture, which
/// has no depth and one sample a pixel.
fn over_pipeline(
    device: &wgpu::Device,
    label: &'static str,
    source: &'static str,
    groups: &[wgpu::BindGroupLayout],
    format: wgpu::TextureFormat,
    last: bool,
    faults: &Faults,
) -> wgpu::RenderPipeline {
    let shader = shader(device, label, source, faults);
    let groups: Vec<_> = groups.iter().map(Some).collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &groups,
                immediate_size: 0,
            }),
        ),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        // Over everything, whatever its depth.
        depth_stencil: (!last).then_some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: if last { 1 } else { SAMPLES },
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The pipeline that stretches the picture, bound as `layout` has an image, over a
/// target of `format`.
fn stretch_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    faults: &Faults,
) -> wgpu::RenderPipeline {
    let shader = shader(device, "stretch", STRETCH_SOURCE, faults);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("stretch"),
        layout: Some(
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("stretch"),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            }),
        ),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The pipeline that draws the sky, with the block layout so the sky's images stay
/// bound.
fn sky_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    faults: &Faults,
) -> wgpu::RenderPipeline {
    let shader = shader(device, "sky", &sky_source(), faults);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sky"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        // Drawn after what is solid and behind everything: at the far plane, depth 0,
        // only where the depth is still that, and it writes none.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Equal),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The pipelines that draw the depth of blocks into a shadow map, and that clear the
/// part of one a pass is held to.
fn shadow_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    faults: &Faults,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let shader = shader(device, "shadow", SHADOW_SOURCE, faults);
    let buffers = block_buffers();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("shadow"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let pipeline = |entry: &str, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], clears: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if clears { "shadow clear" } else { "shadow" }),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState {
                // Only the faces turned to the sun are drawn, so a shadow starts at
                // the face that casts it. A lit face does not shade itself because
                // shade fades in over `SHADOW_GAP` studs.
                cull_mode: (!clears).then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(if clears {
                    wgpu::CompareFunction::Always
                } else {
                    wgpu::CompareFunction::LessEqual
                }),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        })
    };
    (
        pipeline("vertex", &buffers, false),
        pipeline("clear", &[], true),
    )
}

/// Which of a machine's graphics adapters draws the picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Gpu {
    /// The fastest the machine has: a discrete adapter before an integrated one.
    #[default]
    Best,
    /// The one that uses least power, an integrated adapter where there is one: how
    /// the game runs on a lesser machine, for checking that it runs well there.
    Low,
}

impl WgpuRenderer {
    /// Sets up drawing to `target`, a window or canvas of the given size in pixels,
    /// with the machine's best adapter.
    ///
    /// Asynchronous because a browser cannot block while the device is made. A native
    /// host blocks on it.
    pub async fn new(
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        Self::on(Gpu::Best, target, width, height).await
    }

    /// [`WgpuRenderer::new`], drawing with the adapter `gpu` names.
    pub async fn on(
        gpu: Gpu,
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(target)
            .map_err(|error| RenderError::Surface(error.to_string()))?;
        let (adapter, device, queue) = device_for(&instance, gpu, Some(&surface), false).await?;
        let attached = Attached::new(
            surface,
            &adapter,
            device,
            queue,
            [width, height],
            Present::Synced,
        )?;
        Ok(Self::attached(attached))
    }

    /// Sets up drawing to a window or canvas the device has been attached to. Makes
    /// only what the first frame needs, the overlay among it; what draws the world
    /// is made later, on the host's runner if it gives one (see
    /// [`set_runner`](Self::set_runner)), else where it is first needed.
    pub fn attached(attached: Attached) -> Self {
        let Attached {
            surface,
            device,
            queue,
            config,
            flat,
            description,
        } = attached;
        // From here an error of the device is kept to be told, not a panic of
        // whichever thread made it.
        let faults = catch_errors(&device);
        let targets = targets(&device, &config, flat, 1.0);

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: GLOBALS_FLOATS as u64 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let mut globals_entries = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: uniform,
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                // Grass is lit, and shaded, at its corners.
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
        ];
        globals_entries.extend(local_lights::entries());
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &globals_entries,
        });

        // The shadow maps: one texture, a layer for each.
        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow maps"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: CASCADES as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow map"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: uniform,
                count: None,
            }],
        });
        let shadow_maps = (0..CASCADES as u32)
            .map(|layer| {
                let view = shadow_texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("shadow map"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("shadow map"),
                    size: 64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("shadow map"),
                    layout: &shadow_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    }],
                });
                (view, buffer, group)
            })
            .collect();
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow maps"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            // Lit where the point is no deeper than what the sun saw there.
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let local_lights = LocalLights::new(&device, &shadow_layout, DEPTH_FORMAT);
        let [light_numbers, light_maps] = local_lights.bound();
        let globals_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_texture.create_view(
                        &wgpu::TextureViewDescriptor {
                            label: Some("shadow maps"),
                            dimension: Some(wgpu::TextureViewDimension::D2Array),
                            ..Default::default()
                        },
                    )),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                light_numbers,
                light_maps,
            ],
        });

        let image_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let image_entries = [image_entry(0), sampler_entry(1)];
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image"),
            entries: &image_entries,
        });
        // The six sky images, the sun and the moon, then their sampler.
        let mut sky_entries: Vec<_> = (0..SKY_IMAGES as u32).map(image_entry).collect();
        sky_entries.push(sampler_entry(SKY_IMAGES as u32));
        let sky_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky"),
            entries: &sky_entries,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("image"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // The ground is seen at a shallow angle, where plain filtering blurs.
            anisotropy_clamp: 16,
            ..Default::default()
        });
        // A sky image stops at its edge, where the next one carries on.
        let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let white = hold(
            &device,
            &queue,
            &image_layout,
            &sampler,
            &Image::from_fn(1, 1, |_, _| [255; 4]),
        );

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("block"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&image_layout),
                Some(&sky_layout),
            ],
            immediate_size: 0,
        });
        // The plain shader first: in a browser it is compiled first, and most places
        // need little else.
        let blocks = |patterned: bool| {
            let code = block_source(patterned);
            let maker = BlockMaker {
                layout: layout.clone(),
                shader: shader(
                    &device,
                    if patterned { "block" } else { "plain block" },
                    &code,
                    &faults,
                ),
                format: config.format,
                patterned,
            };
            // The block layout's bind groups, written out for the browser.
            let groups: [&[wgpu::BindGroupLayoutEntry]; 3] =
                [&globals_entries, &image_entries, &sky_entries];
            Blocks::new(&device, maker, &code, &groups)
        };
        let plain = blocks(false);
        let patterned = blocks(true);

        let pointer_place = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pointer"),
            size: POINTER_FLOATS as u64 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pointer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pointer"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: uniform,
                count: None,
            }],
        });
        let pointer_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pointer"),
            layout: &pointer_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: pointer_place.as_entire_binding(),
            }],
        });
        // The vignette is told four floats, in a group laid out as the pointer's is.
        let vignette_colour = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vignette"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vignette_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vignette"),
            layout: &pointer_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: vignette_colour.as_entire_binding(),
            }],
        });

        let format = config.format;
        let pointer = |last: bool| {
            let faults = std::sync::Arc::clone(&faults);
            let (device, groups) = (
                device.clone(),
                [pointer_layout.clone(), image_layout.clone()],
            );
            Later::new(Box::new(move || {
                over_pipeline(
                    &device,
                    "pointer",
                    POINTER_SOURCE,
                    &groups,
                    format,
                    last,
                    &faults,
                )
            }))
        };
        let (pointer, pointer_last) = (pointer(false), pointer(true));
        let vignette = {
            let faults = std::sync::Arc::clone(&faults);
            let (device, groups) = (device.clone(), [pointer_layout.clone()]);
            Later::new(Box::new(move || {
                over_pipeline(
                    &device,
                    "vignette",
                    VIGNETTE_SOURCE,
                    &groups,
                    format,
                    false,
                    &faults,
                )
            }))
        };
        let sky = {
            let faults = std::sync::Arc::clone(&faults);
            let (device, layout) = (device.clone(), layout.clone());
            Later::new(Box::new(move || {
                sky_pipeline(&device, &layout, format, &faults)
            }))
        };
        let stretch = {
            let faults = std::sync::Arc::clone(&faults);
            let (device, layout) = (device.clone(), image_layout.clone());
            Later::new(Box::new(move || {
                stretch_pipeline(&device, &layout, format, &faults)
            }))
        };
        let shadow = {
            let faults = std::sync::Arc::clone(&faults);
            let (device, layout) = (device.clone(), shadow_layout.clone());
            Later::new(Box::new(move || shadow_pipeline(&device, &layout, &faults)))
        };

        let mesh = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("block mesh"),
            contents: &bytes(&meshes().vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let instance_room = 256;
        let instances = instance_buffer(&device, instance_room);

        let overlay = OverlayPainter::new(&device, config.format, &faults);
        let gui = GuiPainter::new(
            &device,
            gui::Setup {
                screen: flat,
                world: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
            },
            &faults,
        );
        let terrain = TerrainPainter::new(
            &device,
            terrain_painter::Setup {
                format: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
                globals: &globals_layout,
                shadow: &shadow_layout,
                sky: &sky_layout,
                depth_view: &targets.depth,
                solid_view: &targets.solid,
                sampler: &sampler,
                source: terrain_source(),
                shadow_source: TERRAIN_SHADOW_SOURCE,
                faults: &faults,
            },
        );

        let models = ModelPainter::new(
            &device,
            &queue,
            model_painter::Setup {
                format: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
                globals: (&globals_layout, &globals_entries),
                sky: (&sky_layout, &sky_entries),
                shadow: &shadow_layout,
                sampler: &sampler,
                sources: [false, true].map(model_source),
                shadow_source: MODEL_SHADOW_SOURCE,
                faults: &faults,
            },
        );

        let highlights = HighlightPainter::new(
            &device,
            highlight::Setup {
                flat,
                depth: DEPTH_FORMAT,
                globals: &globals_layout,
                image: &image_layout,
                maps: models.map_layout(),
                faults: &faults,
            },
        );

        let effects = EffectPainter::new(
            &device,
            effects::Setup {
                format: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
                globals: &globals_layout,
                image: &image_layout,
                source: effect_source(),
                faults: &faults,
            },
        );

        let post = PostPainter::new(
            &device,
            post::Setup {
                format: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
                globals: &globals_layout,
                source: post_source(),
                clouds: clouds_source(),
                faults: &faults,
            },
        );

        let stamps = Stamps::new(&device, &queue);
        Self {
            surface,
            device,
            queue,
            config,
            description,
            targets,
            plain,
            patterned,
            whole: false,
            sky,
            stretch,
            pointer,
            pointer_last,
            pointer_place,
            pointer_group,
            vignette,
            vignette_colour,
            vignette_group,
            overlay,
            gui,
            flat,
            terrain,
            models,
            highlights,
            effects,
            post,
            local_lights,
            shadow,
            globals,
            globals_group,
            shadow_maps,
            image_layout,
            sky_layout,
            sampler,
            sky_sampler,
            white,
            images: HashMap::new(),
            sky_group: None,
            mesh,
            instances,
            instance_room,
            runner: None,
            host_prepares: false,
            faults,
            stamps,
            timer: None,
            detail: Detail::FULL,
            drawn_maps: Default::default(),
        }
    }

    /// Why the picture cannot be drawn as it should, if it cannot: the first error
    /// the device reported, such as a shader that does not compile, or the reason a
    /// pipeline's work stopped.
    fn fault(&self) -> Option<String> {
        let named = [
            ("sky", self.sky.failed()),
            ("stretch", self.stretch.failed()),
            ("vignette", self.vignette.failed()),
            ("pointer", self.pointer.failed()),
            ("pointer", self.pointer_last.failed()),
            ("interface", self.gui.failed()),
            ("shadow", self.shadow.failed()),
            ("plain block", self.plain.made.failed()),
            ("block", self.patterned.made.failed()),
            ("terrain", self.terrain.failed()),
            ("model", self.models.failed()),
            ("highlight", self.highlights.failed()),
            ("effects", self.effects.failed()),
            ("post", self.post.failed()),
        ];
        fault_of(&self.faults, &named)
    }

    /// Whether the last frame drew every block as it looks. In a browser the block
    /// shaders are first compiled away from the page, the plain one in a fraction of
    /// a second and the one with the materials' patterns in a few seconds on some
    /// machines. Until the plain one is ready only the sky is drawn; until the other
    /// is, a material with a pattern is drawn plain. A host that readies frames
    /// itself (see [`Renderer::prepare`]) is drawn only what is ready. Otherwise
    /// every frame is whole.
    pub fn whole(&self) -> bool {
        self.whole
    }

    /// Gives the renderer somewhere to make what is slow to make, natively a thread
    /// of the host's: each pipeline is started on it at once.
    pub fn set_runner(&mut self, runner: Runner) {
        self.runner = Some(runner);
        self.start_pipelines();
    }

    /// Starts each pipeline not yet started on the runner, if there is one: the
    /// block pipelines once their shader is ready.
    fn start_pipelines(&mut self) {
        let Some(run) = &self.runner else {
            return;
        };
        for later in [
            &mut self.sky,
            &mut self.vignette,
            &mut self.pointer,
            &mut self.pointer_last,
            &mut self.stretch,
        ] {
            later.start(run);
        }
        self.shadow.start(run);
        self.gui.start(run);
        self.effects.start(run);
        self.post.start(run);
        for blocks in [&mut self.plain, &mut self.patterned] {
            if blocks.may_make() {
                blocks.made.start(run);
            }
        }
        self.terrain.start(run);
    }

    /// The pipelines, the terrain's among them if `terrain`, that are not yet ready,
    /// after taking in those the runner has finished.
    fn pipelines_waiting(&mut self, terrain: bool) -> usize {
        let mut waiting = 0;
        for later in [
            &mut self.sky,
            &mut self.vignette,
            &mut self.pointer,
            &mut self.pointer_last,
            &mut self.stretch,
        ] {
            waiting += usize::from(!later.poll());
        }
        waiting += usize::from(!self.shadow.poll());
        waiting += usize::from(!self.gui.poll());
        waiting += usize::from(!self.effects.poll());
        waiting += usize::from(!self.post.poll());
        for blocks in [&mut self.plain, &mut self.patterned] {
            waiting += usize::from(!blocks.made.poll());
        }
        if terrain {
            waiting += usize::from(!self.terrain.poll());
        }
        waiting
    }

    /// Makes here the pipelines not yet ready while `more` says so, one at a time in
    /// the order the picture needs them, the terrain's if `terrain`: the block
    /// pipelines only once their shader is, and any the runner has been given by
    /// waiting for it.
    fn make_pipelines(&mut self, terrain: bool, more: &mut dyn FnMut() -> bool) {
        let may = |blocks: &Blocks| blocks.made.waits() && blocks.may_make();
        if self.sky.waits() && more() {
            self.sky.now();
        }
        if may(&self.plain) && more() {
            self.plain.made.now();
        }
        if terrain && self.terrain.waits() && more() {
            self.terrain.now();
        }
        if self.shadow.waits() && more() {
            self.shadow.now();
        }
        if self.gui.waits() && more() {
            self.gui.now();
        }
        if self.effects.waits() && more() {
            self.effects.now();
        }
        while self.post.waits() && more() {
            self.post.now();
        }
        for later in [
            &mut self.vignette,
            &mut self.pointer,
            &mut self.pointer_last,
            &mut self.stretch,
        ] {
            if later.waits() && more() {
                later.now();
            }
        }
        if may(&self.patterned) && more() {
            self.patterned.made.now();
        }
    }

    /// Readies all `frame` needs, as a frame of a host that does not ready frames
    /// itself does before it is drawn: the grass near the camera a few chunks a
    /// frame, and all else at once.
    fn ready_all(&mut self, frame: &Frame) {
        let terrain = frame.terrain.as_ref();
        self.effects.want(frame.effects.as_ref());
        self.post.want(&frame.post, &self.detail);
        self.make_pipelines(terrain.is_some(), &mut || true);
        self.models.prepare_all(&self.device, &frame.blocks);
        self.highlights.prepare_all(frame);
        self.terrain
            .upload(&self.device, &self.queue, terrain, &mut || true);
        let (eye, reach) = (frame.camera.transform.position, self.grass_reach());
        self.terrain
            .follow_grass(&self.device, terrain, eye, reach, None);
    }

    /// How far grass is drawn.
    fn grass_reach(&self) -> Reach {
        Reach {
            full: self.detail.grass_full,
            most: self.detail.grass_reach,
        }
    }

    /// Makes what a frame is drawn into anew, at the size the picture is drawn at.
    fn remake_targets(&mut self, resolution: f32) {
        self.targets = targets(&self.device, &self.config, self.flat, resolution);
        self.highlights.forget_targets();
        if resolution < 1.0 {
            let view = target(
                &self.device,
                &self.config,
                resolution,
                ("small", self.config.format, 1),
                wgpu::TextureUsages::TEXTURE_BINDING,
            );
            // Read as the sky's images are, so an edge does not take in the far one.
            let group = bind_image(&self.device, &self.image_layout, &view, &self.sky_sampler);
            self.targets.small = Some((view, group));
        }
        self.terrain
            .set_depth(&self.targets.depth, &self.targets.solid);
        self.post.forget();
    }

    /// A texture of the picture's size and format, to draw a frame into and read back.
    fn picture_texture(&self) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("capture"),
            size: wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &self.config.view_formats,
            texture_binding_view_dimension: None,
        })
    }

    /// The sky's images ready to bind: the six round the eye, the sun and the moon. An
    /// image the sky does not name, or one never given, is bound as plain white and
    /// the shader is told to leave it out.
    fn bind_sky(&mut self, names: &[Option<Rc<str>>]) {
        if matches!(&self.sky_group, Some((bound, ..)) if bound == names) {
            return;
        }
        let mut entries: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(binding, name)| {
                let held = name.as_ref().and_then(|name| self.images.get(&**name));
                wgpu::BindGroupEntry {
                    binding: binding as u32,
                    resource: wgpu::BindingResource::TextureView(&held.unwrap_or(&self.white).view),
                }
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: SKY_IMAGES as u32,
            resource: wgpu::BindingResource::Sampler(&self.sky_sampler),
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky"),
            layout: &self.sky_layout,
            entries: &entries,
        });
        let small = |face: usize| {
            let name = names[face].as_ref()?;
            Some(&self.images.get(&**name)?.small)
        };
        // Lit as if every image showed by day; the time of day dims it later.
        let light = sky::sky_light(&[0, 1, 2, 3, 4, 5].map(small), [0.0; 3]);
        self.sky_group = Some((names.to_vec(), group, light));
    }

    /// A pass that draws into the picture: cleared if `first`, and resolved into
    /// `resolve` if there is one. What it drew is kept unless it is the `last`.
    fn main_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        resolve: Option<&wgpu::TextureView>,
        first: bool,
        last: bool,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> wgpu::RenderPass<'e> {
        let store = if last {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        };
        let store_depth = if self.post.reads_depth() {
            wgpu::StoreOp::Store
        } else {
            store
        };
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.color,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    // The sky covers every pixel.
                    load: if first {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: if first {
                        wgpu::LoadOp::Clear(0.0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: store_depth,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            ..Default::default()
        })
    }

    /// Draws blocks, and says whether each was drawn by the pipeline it wanted. A draw
    /// with a pattern in it needs the patterned pipelines; one without is drawn the
    /// same by either. Until neither is made, none is drawn.
    fn draw_blocks(&self, pass: &mut wgpu::RenderPass<'_>, draws: Vec<plan::Draw>) -> bool {
        let (plain, patterned) = (self.plain.made(), self.patterned.made());
        let mut whole = true;
        let mut ours = false;
        for draw in draws {
            if let Some(block) = draw.model {
                whole &= self.models.draw_clear(pass, block);
                ours = false;
                continue;
            }
            if !std::mem::replace(&mut ours, true) {
                pass.set_vertex_buffer(0, self.mesh.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(..));
            }
            let (wanted, other) = if draw.patterned {
                (patterned, plain)
            } else {
                (plain, patterned)
            };
            whole &= wanted.is_some();
            let Some(blocks) = wanted.or(other) else {
                continue;
            };
            pass.set_pipeline(if draw.writes_depth {
                &blocks.solid
            } else {
                &blocks.overlay
            });
            let image = match &draw.image {
                Some(name) => self.images.get(&**name).unwrap_or(&self.white),
                None => &self.white,
            };
            pass.set_bind_group(1, &image.group, &[]);
            pass.draw(draw.vertices, draw.instances);
        }
        whole
    }

    /// Draws what can be seen through, blocks and effects together, the farthest first,
    /// and says whether each block was drawn by the pipeline it wanted. `draws` are the
    /// blocks', in that order, of the frame's `instances`.
    fn draw_clear(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        mut draws: Vec<plan::Draw>,
        frame: &Frame,
        instances: &[f32],
    ) -> bool {
        let Some(effects) = &frame.effects else {
            return self.draw_blocks(pass, draws);
        };
        let eye = frame.camera.transform.position;
        let away = |draw: &plan::Draw| {
            let middle = match draw.model {
                Some(block) => frame.blocks.get(block)?.transform.position,
                None => {
                    let from = draw.instances.start as usize * INSTANCE_FLOATS + 12;
                    let at = instances.get(from..from + 3)?;
                    [at[0], at[1], at[2]]
                }
            };
            Some(effects::away(middle, eye))
        };
        let image = |name: Option<&str>| match name {
            Some(name) => self.images.get(name).map(|held| &held.group),
            None => Some(&self.white.group),
        };
        let mut whole = true;
        let mut turn = 0;
        let batches: Vec<f32> = self.effects.distances().collect();
        while turn < batches.len() {
            // The blocks behind the next batch, then the batches behind the block after.
            let behind = draws
                .iter()
                .position(|draw| away(draw).is_some_and(|away| away < batches[turn]))
                .unwrap_or(draws.len());
            let nearer = draws.split_off(behind);
            whole &= self.draw_blocks(pass, std::mem::replace(&mut draws, nearer));
            let next = draws.first().and_then(away);
            let last = batches[turn..]
                .iter()
                .position(|batch| next.is_some_and(|next| *batch <= next))
                .map_or(batches.len(), |count| turn + count.max(1));
            self.effects.draw(pass, effects, turn..last, &image);
            turn = last;
        }
        whole & self.draw_blocks(pass, draws)
    }

    /// Draws the vignette over the picture, and the pointer if `pointer`, and says
    /// whether each was drawn that was wanted.
    fn draw_over(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &Frame,
        encodes: bool,
        pointer: bool,
    ) -> bool {
        let mut whole = true;
        if let Some(vignette) = frame.vignette.filter(|vignette| vignette.strength > 0.0) {
            whole &= self.vignette.get().is_some();
            if let Some(pipeline) = self.vignette.get() {
                let colour = vignette_colour(&vignette, encodes);
                self.queue
                    .write_buffer(&self.vignette_colour, 0, &bytes(&colour));
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.vignette_group, &[]);
                pass.draw(0..4, 0..1);
            }
        }
        if pointer {
            whole &= self.draw_pointer(pass, &self.pointer, frame, encodes);
        }
        whole
    }

    /// Draws the pointer with `made`, and says whether it was drawn if it was wanted.
    fn draw_pointer(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        made: &Later<wgpu::RenderPipeline>,
        frame: &Frame,
        encodes: bool,
    ) -> bool {
        let mut whole = true;
        let pointer = frame
            .pointer
            .as_ref()
            .and_then(|pointer| Some((pointer, self.images.get(&*pointer.image)?)));
        let pointer = pointer.and_then(|(pointer, image)| {
            whole &= made.get().is_some();
            Some((pointer, image, made.get()?))
        });
        if let Some((pointer, image, pipeline)) = pointer {
            let place = pointer_place(
                pointer,
                [self.config.width as f32, self.config.height as f32],
                encodes,
            );
            self.queue
                .write_buffer(&self.pointer_place, 0, &bytes(&place));
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.pointer_group, &[]);
            pass.set_bind_group(1, &image.group, &[]);
            pass.draw(0..4, 0..1);
        }
        whole
    }

    /// Draws a frame to a texture of the picture's size and format.
    fn draw(&mut self, frame: &Frame, picture: &wgpu::Texture) {
        let shown = &picture.create_view(&Default::default());
        // Drawn smaller only once there is what stretches it.
        let resolution = match self.stretch.get() {
            Some(_) => self.detail.resolution,
            None => 1.0,
        };
        if self.targets.resolution != resolution {
            self.remake_targets(resolution);
        }
        let small = self.targets.small.clone();
        let target = small.as_ref().map_or(shown, |(view, _)| view);
        // The frame's first pass and its last note the time, if the host asks for it.
        let mut timer = self.timer.take();
        let timing = timer.as_ref().filter(|timer| timer.free());
        let mut first_pass = true;
        let mut timed = |last: bool| {
            let first = std::mem::take(&mut first_pass);
            timing.and_then(|timer| timer.writes(first, last))
        };
        let aspect = self.config.width as f32 / self.config.height as f32;
        let view_projection = math::view_projection(&frame.camera, aspect);
        let drawn = [self.config.width, self.config.height]
            .map(|side| drawn_side(side, self.targets.resolution));
        let marks = self.highlights.number(&self.queue, frame, drawn);
        self.models
            .plan(&self.device, &self.queue, &frame.blocks, marks);
        // Whether a highlight is in view, which takes passes of its own.
        let highlit = self.highlights.plan(
            &self.device,
            &self.queue,
            frame,
            &self.models,
            &view_projection,
            drawn,
        );
        let planned = plan::plan(frame, &|name| self.images.contains_key(name), &|block| {
            self.models.stand(block)
        });
        let shadow_draws: Vec<_> = planned.shadow_draws().collect();
        let Plan {
            instances,
            draws,
            casters,
            clear_from,
        } = planned;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        // Stamps of what each part costs the device, where it was asked to measure.
        let mut stamps = self.stamps.take();
        if let Some(stamps) = &mut stamps {
            stamps.begin();
        }
        let mut mark = |pass: &mut wgpu::RenderPass<'_>, label: &'static str| {
            if let Some(stamps) = &mut stamps {
                stamps.mark(pass, label);
            }
        };
        self.terrain.prepare(
            &self.device,
            &self.queue,
            &mut encoder,
            frame.terrain.as_ref(),
            &self.images,
            frame.time,
        );
        // Whether all the frame wants is drawn as it is meant to be.
        let mut whole = frame.terrain.is_none() || !self.terrain.waits();
        whole &= !highlit || self.highlights.ready();
        let highlit = highlit && self.highlights.ready();

        let lit = Lit::new(&frame.lighting);
        let names = sky_names(frame.lighting.sky.as_ref());
        self.bind_sky(&names);
        let has: Vec<bool> = names
            .iter()
            .map(|name| matches!(name, Some(name) if self.images.contains_key(&**name)))
            .collect();
        let sky_light = self.sky_group.as_ref().map_or([[0.0; 3]; 6], |sky| sky.2);

        let maps = shadow::cascades(
            &frame.camera,
            aspect,
            lit.towards_light,
            SHADOW_SIZE,
            self.detail.shadow_reach,
        );
        let shadows = lit.shadow > 0.0
            && (!casters.is_empty() || self.models.casts_any() || self.terrain.has_ground())
            && lit.light.iter().any(|c| *c > 0.0);
        whole &= !shadows || self.shadow.get().is_some();
        let shadow_pipeline = self.shadow.get().filter(|_| shadows);
        let shadows = shadow_pipeline.is_some();
        let encodes = is_srgb(self.config.format);
        let globals = globals(
            frame,
            &self.detail,
            &lit,
            &maps,
            &has,
            &sky_light,
            aspect,
            shadows,
            encodes,
        );
        debug_assert_eq!(globals.len(), GLOBALS_FLOATS);
        self.queue.write_buffer(&self.globals, 0, &bytes(&globals));

        let effects = frame.effects.as_ref();
        let eye = frame.camera.transform.position;
        whole &= self
            .effects
            .prepare(&self.device, &self.queue, effects, eye);
        let light_maps = self.local_lights.send(
            &self.queue,
            effects,
            &frame.camera,
            aspect,
            [self.config.width, self.config.height]
                .map(|side| drawn_side(side, self.targets.resolution) as f32),
            &self.detail,
            self.shadow.get().is_some(),
        );

        // The interfaces are sent, and their groups drawn, before the picture.
        let rows = drawn_side(self.config.height, self.targets.resolution);
        let images = &self.images;
        whole &= self.gui.prepare(
            gui::Job {
                device: &self.device,
                queue: &self.queue,
                encoder: &mut encoder,
                image: &|name| images.get(name).map(|held| held.view.clone()),
                timed: &mut timed,
                mark: &mut mark,
            },
            &frame.gui,
            &frame.camera,
            [self.config.width, self.config.height],
            rows,
        );
        // Whether an interface is drawn over the finished picture, and the pointer
        // over that.
        let over = self.gui.has_screen(&frame.gui);
        let sky = frame.lighting.sky.as_ref();
        let sun = sky.is_none_or(|sky| sky.celestial_bodies_shown);
        whole &= self.post.prepare(
            &self.device,
            &self.queue,
            &frame.post,
            &self.detail,
            &frame.camera,
            sun.then_some(frame.lighting.sun_direction),
            [self.config.width, self.config.height].map(|side| drawn_side(side, resolution)),
            &self.targets.depth,
        );
        // Where the world is drawn: the picture, or what it is made from.
        let finish = self.post.input().cloned();
        let (finished, target) = (target, finish.as_ref().unwrap_or(target));
        // The pointer is no part of what is changed.
        let pointer_last = (over || finish.is_some()) && frame.pointer.is_some();

        let count = instances.len() / INSTANCE_FLOATS;
        if count > self.instance_room {
            self.instance_room = count.next_power_of_two();
            self.instances = instance_buffer(&self.device, self.instance_room);
        }
        self.queue
            .write_buffer(&self.instances, 0, &bytes(&instances));

        if let Some((shadow_pipeline, clear_pipeline)) = shadow_pipeline {
            let mut casts = shadow::casts(
                &instances,
                INSTANCE_FLOATS,
                &shadow_draws,
                &maps,
                SHADOW_SIZE,
            );
            self.models.casts(&maps, SHADOW_SIZE, &mut casts);
            let ground = self.terrain.ground_key();
            for (((map, (view, buffer, group)), casts), drawn) in maps
                .iter()
                .zip(&self.shadow_maps)
                .zip(casts)
                .zip(&mut self.drawn_maps)
            {
                // A map is drawn again only where what it would show has changed.
                let now = Drawn::new(map, ground, casts);
                let part = match shadow::redraw(drawn.as_ref(), &now, SHADOW_SIZE) {
                    Redraw::Nothing => continue,
                    Redraw::All => None,
                    Redraw::Part {
                        x,
                        y,
                        width,
                        height,
                    } => Some([x, y, width, height]),
                };
                *drawn = Some(now);
                let matrix: Vec<f32> = map.matrix.iter().flatten().copied().collect();
                self.queue.write_buffer(buffer, 0, &bytes(&matrix));
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("shadow map"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: if part.is_some() {
                                wgpu::LoadOp::Load
                            } else {
                                wgpu::LoadOp::Clear(1.0)
                            },
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: timed(false),
                    ..Default::default()
                });
                mark(&mut pass, "between passes");
                pass.set_bind_group(0, group, &[]);
                // Only the part is cleared and drawn, and only what can reach it.
                let reach = match part {
                    Some([x, y, width, height]) => {
                        pass.set_scissor_rect(x, y, width, height);
                        pass.set_pipeline(clear_pipeline);
                        pass.draw(0..3, 0..1);
                        shadow::part_matrix(&map.matrix, SHADOW_SIZE, [x, y, width, height])
                    }
                    None => map.matrix,
                };
                pass.set_pipeline(shadow_pipeline);
                pass.set_vertex_buffer(0, self.mesh.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(..));
                for (vertices, instances) in &shadow_draws {
                    pass.draw(vertices.clone(), instances.clone());
                }
                mark(&mut pass, "shadow: blocks");
                self.models.cast(&mut pass, &reach);
                mark(&mut pass, "shadow: models");
                self.terrain.cast(&mut pass, &reach);
                mark(&mut pass, "shadow: terrain");
            }
        }
        if let Some((shadow_pipeline, _)) = self.shadow.get() {
            for map in &light_maps {
                let (blocks, blocks_key) =
                    local_lights::casters(&instances, INSTANCE_FLOATS, &shadow_draws, map);
                let models = self.models.cast_key(map.middle, map.range);
                let key = local_lights::key([blocks_key, models, self.terrain.ground_key()]);
                if !self.local_lights.changed(map.layer, key) {
                    continue;
                }
                let (view, buffer, group) = &self.local_lights.layers[map.layer];
                let matrix: Vec<f32> = map.matrix.iter().flatten().copied().collect();
                self.queue.write_buffer(buffer, 0, &bytes(&matrix));
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("light shadow map"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: timed(false),
                    ..Default::default()
                });
                mark(&mut pass, "between passes");
                pass.set_bind_group(0, group, &[]);
                pass.set_pipeline(shadow_pipeline);
                pass.set_vertex_buffer(0, self.mesh.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(..));
                for (vertices, instances) in blocks {
                    pass.draw(vertices, instances);
                }
                self.models.cast(&mut pass, &map.matrix);
                self.terrain.cast(&mut pass, &map.matrix);
                mark(&mut pass, "light shadows");
            }
        }
        // With water in view, the picture is drawn in three passes: what is solid, then
        // the water, which reads the depth and the picture the first left, then what can
        // be seen through. Without, in one, which keeps nothing and copies nothing.
        // Highlights go over all of that, in passes of their own, and what is over them
        // then in one more.
        let water = self.terrain.sees_water(&view_projection);
        let mut draws = draws;
        let mut clear = draws.split_off(clear_from.min(draws.len()));
        {
            let mut pass = self.main_pass(
                &mut encoder,
                match (water, highlit) {
                    (true, _) => Some(&self.targets.solid),
                    (false, true) => None,
                    (false, false) => Some(target),
                },
                true,
                !water && !highlit,
                timed(
                    !water
                        && !highlit
                        && small.is_none()
                        && !over
                        && !pointer_last
                        && finish.is_none(),
                ),
            );
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_bind_group(1, &self.white.group, &[]);
            if let Some((_, sky, _)) = &self.sky_group {
                pass.set_bind_group(2, sky, &[]);
            }
            self.terrain.draw_land(&mut pass, &view_projection);
            mark(&mut pass, "terrain ground");
            self.terrain.draw_grass(
                &mut pass,
                &view_projection,
                frame.camera.transform.position,
                self.grass_reach(),
            );
            mark(&mut pass, "grass");
            whole &= self.draw_blocks(&mut pass, draws);
            mark(&mut pass, "blocks");
            whole &= self.models.draw_solid(&mut pass, &view_projection);
            mark(&mut pass, "models");
            // The sky last of what is solid, where nothing is in front of it: only where
            // the depth is still as cleared, at the far plane, so a pixel that something
            // solid covers costs nothing.
            pass.set_bind_group(1, &self.white.group, &[]);
            whole &= self.sky.get().is_some();
            if let Some(sky) = self.sky.get() {
                pass.set_pipeline(sky);
                pass.draw(0..3, 0..1);
            }
            self.post.draw_clouds(&mut pass);
            mark(&mut pass, "sky");
            if !water {
                let clear = std::mem::take(&mut clear);
                whole &= self.draw_clear(&mut pass, clear, frame, &instances);
                mark(&mut pass, "see-through blocks and effects");
                if !highlit {
                    self.gui.draw_world(&mut pass, &frame.gui);
                    mark(&mut pass, "gui");
                    whole &= self.draw_over(&mut pass, frame, encodes, !pointer_last);
                    mark(&mut pass, "vignette and pointer");
                }
            }
        }
        if water {
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("water"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    // Read only, so the shader can read it too.
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.targets.depth,
                        depth_ops: None,
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                mark(&mut pass, "solid: store and resolve");
                pass.set_bind_group(0, &self.globals_group, &[]);
                if let Some((_, sky, _)) = &self.sky_group {
                    pass.set_bind_group(2, sky, &[]);
                }
                self.terrain.draw_water(&mut pass, &view_projection);
                mark(&mut pass, "water");
            }
            let mut pass = self.main_pass(
                &mut encoder,
                (!highlit).then_some(target),
                false,
                !highlit,
                timed(!highlit && small.is_none() && !over && !pointer_last && finish.is_none()),
            );
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_bind_group(1, &self.white.group, &[]);
            if let Some((_, sky, _)) = &self.sky_group {
                pass.set_bind_group(2, sky, &[]);
            }
            whole &= self.draw_clear(&mut pass, clear, frame, &instances);
            mark(&mut pass, "see-through blocks and effects");
            if !highlit {
                self.gui.draw_world(&mut pass, &frame.gui);
                mark(&mut pass, "gui");
                whole &= self.draw_over(&mut pass, frame, encodes, !pointer_last);
                mark(&mut pass, "vignette and pointer");
            }
        }
        if highlit {
            self.highlights.draw(
                &self.device,
                &mut encoder,
                [&self.globals_group, &self.white.group],
                &self.mesh,
                &self.models,
                &view_projection,
                &self.targets.flat,
                &self.targets.depth,
                &mut mark,
            );
            let last = timed(small.is_none() && !over && !pointer_last && finish.is_none());
            let mut pass = self.main_pass(&mut encoder, Some(target), false, true, last);
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &self.globals_group, &[]);
            self.gui.draw_world(&mut pass, &frame.gui);
            mark(&mut pass, "gui");
            whole &= self.draw_over(&mut pass, frame, encodes, !pointer_last);
            mark(&mut pass, "vignette and pointer");
        }
        if finish.is_some() {
            let last = small.is_none() && !over && !pointer_last;
            self.post.run(&mut encoder, finished, timed(last));
        }
        if let (Some((_, group)), Some(stretch)) = (&small, self.stretch.get()) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stretch"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: shown,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timed(!over && !pointer_last),
                ..Default::default()
            });
            pass.set_pipeline(stretch);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        if over {
            // Drawn as sRGB numbers, as an interface's colours are mixed, where the
            // device can view the picture so.
            let flat = picture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("gui"),
                format: Some(self.flat),
                ..Default::default()
            });
            let mut pass = over_pass(&mut encoder, "gui", &flat, timed(!pointer_last));
            mark(&mut pass, "between passes");
            self.gui.draw_screen(&mut pass, &frame.gui);
            mark(&mut pass, "gui");
        }
        if pointer_last {
            let mut pass = over_pass(&mut encoder, "pointer", shown, timed(true));
            whole &= self.draw_pointer(&mut pass, &self.pointer_last, frame, encodes);
        }
        self.whole = whole;
        self.overlay.draw(
            &self.device,
            &self.queue,
            &mut encoder,
            shown,
            [self.config.width, self.config.height],
            encodes,
        );
        if let Some(stamps) = &mut stamps {
            // A pass that draws nothing, to stamp the end of the last pass's resolve
            // and of the overlay.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stamp"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: shown,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            stamps.mark(&mut pass, "resolve and overlay");
            drop(pass);
            stamps.end(&mut encoder);
        }
        self.stamps = stamps;
        let timed = timing.is_some();
        if let Some(timer) = timing {
            timer.end(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        if let (true, Some(timer)) = (timed, &mut timer) {
            timer.sent();
        }
        self.timer = timer;
    }
}

/// A pass that draws over the finished picture.
fn over_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        timestamp_writes,
        ..Default::default()
    })
}

/// Put first in a shader that takes derivatives where WGSL's uniformity analysis
/// cannot prove every pixel of a quad takes the same branch. Naga does not run that
/// analysis and a browser's WebGPU does, so without it the shader compiles natively
/// and is refused in the browser. The derivatives are taken where the quad's pixels
/// do agree, as they always have been natively.
const UNIFORMITY_OFF: &str = "diagnostic(off, derivative_uniformity);";

/// What the shaders that draw to the picture share: the globals and the sky's images.
const SHARED_SOURCE: [&str; 2] = [
    include_str!("../frame/globals.wgsl"),
    include_str!("../sky/sky_images.wgsl"),
];

/// The shader that draws blocks, with what it shares put first; with the materials'
/// patterns or without them.
fn block_source(patterned: bool) -> String {
    shaded_source(patterned) + include_str!("../parts/block.wgsl")
}

/// What the shaders of blocks and of custom meshes share.
fn shaded_source(patterned: bool) -> String {
    // How far towards the light a shadow map sees beyond the view, which the shader
    // needs to turn studs into a map's depths.
    let behind = format!(
        "const SHADOW_BEHIND: f32 = {:?};\nconst SHADOW_GAP: f32 = {:?};\nconst PATTERNED: bool = {patterned};",
        shadow::BEHIND,
        SHADOW_GAP
    );
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &behind,
        &crate::parts::material::shader_constants(),
        include_str!("../parts/material.wgsl"),
        include_str!("../lighting/lit.wgsl"),
        &local_lights::source(),
        include_str!("../lighting/shade.wgsl"),
        "",
    ]
    .join("\n")
}

/// The shader that draws custom meshes, with what it shares put first; with the
/// materials' patterns or without them.
fn model_source(patterned: bool) -> String {
    let mut source = shaded_source(patterned);
    source.push_str(&model_painter::shader_constants());
    source.push_str(include_str!("../models/model.wgsl"));
    source
}

/// The shader that draws terrain's ground and water, with what it shares put first.
fn terrain_source() -> String {
    // The water turns the picture's depth back into distance with the nearest and
    // farthest distances drawn.
    let behind = format!(
        "const SHADOW_BEHIND: f32 = {:?};\nconst SHADOW_GAP: f32 = {:?};\nconst NEAR: f32 = {:?};\nconst FAR: f32 = {:?};\nconst GRASS_THINS: f32 = {:?};\nconst BLADE_STUDS: f32 = {:?};",
        shadow::BEHIND,
        SHADOW_GAP,
        math::NEAR,
        math::FAR,
        crate::terrain::grass::GRASS_THINS,
        crate::terrain::grass::BLADE_STUDS
    );
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        SHARED_SOURCE[1],
        &behind,
        include_str!("../lighting/lit.wgsl"),
        &local_lights::source(),
        include_str!("../terrain/terrain.wgsl"),
        include_str!("../terrain/grass.wgsl"),
    ]
    .join("\n")
}

/// The shader that draws particles, beams and trails, with what it shares put first.
fn effect_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &shadow_constants(),
        include_str!("../lighting/lit.wgsl"),
        &local_lights::source(),
        include_str!("../effects/effects.wgsl"),
    ]
    .join("\n")
}

/// The shader that changes the finished picture, whole.
fn post_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &shadow_constants(),
        include_str!("../lighting/lit.wgsl"),
        include_str!("../post/post.wgsl"),
    ]
    .join("\n")
}

/// The shader that draws the clouds, whole.
fn clouds_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &shadow_constants(),
        include_str!("../lighting/lit.wgsl"),
        include_str!("../sky/clouds.wgsl"),
    ]
    .join("\n")
}

/// How far towards the light a shadow map sees beyond the view, which `lit.wgsl` needs
/// to turn studs into a map's depths.
fn shadow_constants() -> String {
    format!(
        "const SHADOW_BEHIND: f32 = {:?};\nconst SHADOW_GAP: f32 = {:?};",
        shadow::BEHIND,
        SHADOW_GAP
    )
}

/// The shader that draws the sky, with what it shares put first.
fn sky_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        SHARED_SOURCE[1],
        include_str!("../sky/sky.wgsl"),
    ]
    .join("\n")
}

/// The shader that draws a shadow map.
const SHADOW_SOURCE: &str = include_str!("../lighting/shadow.wgsl");
/// The shader that draws the terrain's ground into a shadow map.
const TERRAIN_SHADOW_SOURCE: &str = include_str!("../terrain/terrain_shadow.wgsl");
/// The shader that draws custom meshes into a shadow map.
const MODEL_SHADOW_SOURCE: &str = include_str!("../models/model_shadow.wgsl");
const POINTER_SOURCE: &str = include_str!("../gui/pointer.wgsl");

const STRETCH_SOURCE: &str = include_str!("../post/stretch.wgsl");
const VIGNETTE_SOURCE: &str = include_str!("../post/vignette.wgsl");

/// What the vignette's shader is told: its colour as the target takes it, which is
/// linear light where the target encodes sRGB itself and sRGB where it does not, and its strength.
fn vignette_colour(vignette: &Vignette, encodes: bool) -> [f32; 4] {
    let linear = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        if !encodes {
            c
        } else if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let color = vignette.color;
    [
        linear(color.r),
        linear(color.g),
        linear(color.b),
        vignette.strength.clamp(0.0, 1.0),
    ]
}

/// How many floats the pointer's shader is told.
const POINTER_FLOATS: usize = 8;

/// What the pointer's shader is told: the pointer's left, top, right and bottom edges
/// in clip space, on whole pixels of a picture of `size`, then whether the shader must
/// encode sRGB.
fn pointer_place(pointer: &Pointer, size: [f32; 2], encodes: bool) -> [f32; POINTER_FLOATS] {
    let left = pointer.position[0].round();
    let top = pointer.position[1].round();
    let across = |x: f32| x / size[0] * 2.0 - 1.0;
    let down = |y: f32| 1.0 - y / size[1] * 2.0;
    [
        across(left),
        down(top),
        across(left + pointer.size[0]),
        down(top + pointer.size[1]),
        if encodes { 1.0 } else { 0.0 },
        0.0,
        0.0,
        0.0,
    ]
}

/// How many images the sky shader reads: six round the eye, the sun and the moon.
const SKY_IMAGES: usize = 8;

/// The names of the sky's images in the order the shader binds them: +X, +Y, +Z, -X,
/// -Y, -Z, the sun, the moon.
fn sky_names(sky: Option<&Sky>) -> Vec<Option<Rc<str>>> {
    match sky {
        Some(sky) => vec![
            sky.right.clone(),
            sky.up.clone(),
            sky.back.clone(),
            sky.left.clone(),
            sky.down.clone(),
            sky.front.clone(),
            sky.sun.clone(),
            sky.moon.clone(),
        ],
        None => vec![None; SKY_IMAGES],
    }
}

/// The shaders' globals for a frame, in the order `globals.wgsl` declares them.
/// `has` says which of the sky's images the renderer holds, in the order of
/// [`sky_names`]; `sky_light` is the light those images give by day.
#[allow(clippy::too_many_arguments)]
fn globals(
    frame: &Frame,
    detail: &Detail,
    lit: &Lit,
    maps: &[shadow::Cascade; CASCADES],
    has: &[bool],
    sky_light: &[[f32; 3]; 6],
    aspect: f32,
    shadows: bool,
    encodes: bool,
) -> Vec<f32> {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let mut out = Vec::with_capacity(GLOBALS_FLOATS);
    out.extend(
        math::view_projection(&frame.camera, aspect)
            .iter()
            .flatten(),
    );
    let mut four = |xyz: [f32; 3], w: f32| out.extend([xyz[0], xyz[1], xyz[2], w]);

    let eye = &frame.camera.transform;
    let half = math::half_height(frame.camera.field_of_view);
    let clear = [frame.clear.r, frame.clear.g, frame.clear.b].map(plan::srgb_to_linear);
    let sky = frame.lighting.sky.as_ref();
    // How many image widths one unit off the middle of the sun or moon is, if the
    // image is there to draw.
    let body = |size: f32, image: usize| {
        let shown = sky.is_some_and(|sky| sky.celestial_bodies_shown);
        let half_width = (size.clamp(0.0, 170.0).to_radians() / 2.0).tan();
        if shown && has[image] && half_width > 0.0 {
            0.5 / half_width
        } else {
            0.0
        }
    };

    four(eye.position, lit.exposure);
    four(eye.axis(0).map(|c| c * half * aspect), 0.0);
    four(eye.axis(1).map(|c| c * half), 0.0);
    four(eye.look(), 0.0);
    four(lit.towards_light, if shadows { lit.shadow } else { 0.0 });
    four(lit.light, 0.0);
    four(lit.ambient, flag(!encodes));
    for (face, by_day) in sky_light.iter().enumerate() {
        // A side with no image is lit by what shows there; one with an image by the
        // image by day and the night sky by night.
        let color = if has[face] {
            [0, 1, 2].map(|c| by_day[c] * lit.day + lit.night_sky[c] * (1.0 - lit.day))
        } else {
            clear
        };
        four(color, 0.0);
    }
    four(
        [lit.sky_light, lit.mirror, lit.mirror_at_a_glance],
        lit.roughness,
    );
    four(lit.haze, lit.haze_per_stud);
    four(clear, lit.day);
    four(lit.night_sky, 0.0);
    four(
        light::unit(frame.lighting.sun_direction),
        body(sky.map_or(0.0, |sky| sky.sun_angular_size), 6),
    );
    four(
        light::unit(frame.lighting.moon_direction),
        body(sky.map_or(0.0, |sky| sky.moon_angular_size), 7),
    );
    let stars = sky
        .filter(|sky| sky.celestial_bodies_shown)
        .map_or(0.0, |sky| sky.star_count as f32);
    four(
        [
            1.0,
            lit.moon,
            (stars / (6.0 * STAR_CELLS * STAR_CELLS)).min(1.0),
        ],
        lit.stars,
    );
    four([0, 1, 2].map(|face| flag(has[face])), 0.0);
    four([3, 4, 5].map(|face| flag(has[face])), 0.0);
    for map in maps {
        out.extend(map.matrix.iter().flatten());
    }
    let softness = frame.lighting.shadow_softness.clamp(0.0, 1.0);
    out.extend(maps.map(|map| map.far));
    // How many studs wide a shadow's edge is.
    out.push(SHADOW_EDGE_PER_SOFTNESS * softness);
    out.extend(maps.map(|map| map.texel));
    out.push(SHADOW_SIZE as f32);
    out.extend([
        flag(detail.shadow_edges),
        detail.relief[0],
        detail.relief[1],
        detail.mirror_steps as f32,
        detail.grass_full,
        detail.grass_reach,
        flag(detail.waves),
        frame.lighting.environment_specular_scale.clamp(0.0, 1.0),
    ]);
    out
}

impl Renderer for WgpuRenderer {
    fn set_overlay_image(&mut self, id: u64, at: Option<[u32; 2]>, image: &Image) {
        self.overlay
            .set_image(&self.device, &self.queue, id, at, image);
    }

    fn set_overlay(&mut self, overlay: Overlay) {
        self.overlay.set(overlay);
    }

    fn set_gui_glyphs(
        &mut self,
        size: [u32; 2],
        at: [u32; 2],
        width: u32,
        height: u32,
        coverage: &[u8],
    ) {
        let patch = [width, height];
        self.gui
            .set_glyphs(&self.device, &self.queue, size, at, patch, coverage);
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.config);
        }
        self.remake_targets(self.targets.resolution);
    }

    fn set_detail(&mut self, detail: Detail) {
        self.detail = detail;
    }

    fn device_time(&mut self) -> Option<f64> {
        if self.timer.is_none() {
            self.timer = FrameTimer::new(&self.device, &self.queue);
        }
        self.timer.as_mut()?.last(&self.device)
    }

    fn set_image(&mut self, name: &str, image: &Image) {
        let held = hold(
            &self.device,
            &self.queue,
            &self.image_layout,
            &self.sampler,
            image,
        );
        self.images.insert(name.to_owned(), held);
        self.gui.image_changed(name);
        // The sky may have been bound without it.
        self.sky_group = None;
        // Terrain may hold an older image of this name, or want it at another size.
        self.terrain.offer(&self.device, &self.queue, name, image);
    }

    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        self.models.set_mesh(&self.device, name, mesh);
    }

    fn set_map(&mut self, name: &str, kind: MapKind, map: Option<ModelMap>) {
        self.models
            .set_map(&self.device, &self.queue, name, kind, map);
    }

    fn render(&mut self, frame: &Frame) -> Presented {
        let Some(surface) = &self.surface else {
            // Drawn all the same, so a host can measure what frames cost.
            if !self.host_prepares {
                self.ready_all(frame);
            }
            self.draw(frame, &self.picture_texture());
            return Presented::Skipped;
        };
        let target = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(target)
            | wgpu::CurrentSurfaceTexture::Suboptimal(target) => target,
            _ => {
                surface.configure(&self.device, &self.config);
                return Presented::Skipped;
            }
        };
        if !self.host_prepares {
            self.ready_all(frame);
        }
        self.draw(frame, &target.texture);
        self.queue.present(target);
        Presented::Yes
    }

    fn prepare(
        &mut self,
        frame: &Frame,
        more: &mut dyn FnMut() -> bool,
    ) -> Result<usize, RenderError> {
        self.host_prepares = true;
        self.effects.want(frame.effects.as_ref());
        self.start_pipelines();
        let terrain = frame.terrain.as_ref();
        if self.runner.is_none() {
            self.make_pipelines(terrain.is_some(), more);
        }
        let models = self
            .models
            .prepare(&self.device, &frame.blocks, self.runner.as_ref(), more);
        let highlights = self.highlights.prepare(frame, self.runner.as_ref(), more);
        let pipelines = self.pipelines_waiting(terrain.is_some()) + models + highlights;
        if let Some(fault) = self.fault() {
            return Err(RenderError::Graphics(fault));
        }
        let chunks = self
            .terrain
            .upload(&self.device, &self.queue, terrain, more);
        let (eye, reach) = (frame.camera.transform.position, self.grass_reach());
        let grass = self
            .terrain
            .follow_grass(&self.device, terrain, eye, reach, Some(more));
        Ok(pipelines + chunks + grass)
    }

    fn finish(&mut self) {
        // A browser cannot wait; there this returns at once.
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    fn pass_times(&mut self) -> Vec<(&'static str, f64)> {
        match &mut self.stamps {
            Some(stamps) => stamps.read(&self.device),
            None => Vec::new(),
        }
    }

    fn capture(&mut self, frame: &Frame) -> Result<Image, RenderError> {
        let format = self.config.format;
        let blue_first = match format.remove_srgb_suffix() {
            wgpu::TextureFormat::Rgba8Unorm => false,
            wgpu::TextureFormat::Bgra8Unorm => true,
            other => {
                return Err(RenderError::Capture(format!(
                    "the picture's format, {other:?}, is not one that can be read"
                )))
            }
        };
        let (width, height) = (self.config.width, self.config.height);
        let texture = self.picture_texture();
        // A picture taken is of everything the frame wants, waited for if need be.
        self.ready_all(frame);
        if let Some(fault) = self.fault() {
            return Err(RenderError::Graphics(fault));
        }
        self.draw(frame, &texture);

        // Rows in the buffer are padded to the alignment a copy needs.
        let row = width * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);

        let (report, mapped) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            // The receiver outlives this unless the capture has already failed.
            let _ = report.send(result);
        });
        // Natively this waits for the pixels. A browser cannot wait, and the check
        // below then reports that they did not come.
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| RenderError::Capture(error.to_string()))?;
        match mapped.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(RenderError::Capture(error.to_string())),
            Err(_) => {
                return Err(RenderError::Capture(
                    "the pixels were not ready, and this device cannot be waited on".to_owned(),
                ))
            }
        }
        let data = buffer
            .get_mapped_range(..)
            .map_err(|error| RenderError::Capture(error.to_string()))?;
        let mut rgba = Vec::with_capacity(row as usize * height as usize);
        for line in data.chunks(padded as usize) {
            for pixel in line[..row as usize].chunks(4) {
                let (first, third) = if blue_first {
                    (pixel[2], pixel[0])
                } else {
                    (pixel[0], pixel[2])
                };
                // The picture is what a window would show, which has no alpha.
                rgba.extend_from_slice(&[first, pixel[1], third, 255]);
            }
        }
        Image::new(width, height, rgba)
            .ok_or_else(|| RenderError::Capture("the pixels came back the wrong size".to_owned()))
    }

    fn description(&self) -> String {
        self.description.clone()
    }
}

/// Floats in the shaders' globals: four matrices and twenty-six groups of four.
const GLOBALS_FLOATS: usize = 4 * 16 + 26 * 4;

/// Floats as the bytes the device takes.
fn bytes(floats: &[f32]) -> Vec<u8> {
    floats
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// Whether the surface encodes what is written to it as sRGB.
pub(crate) fn is_srgb(format: wgpu::TextureFormat) -> bool {
    format.remove_srgb_suffix() != format
}

/// How many pixels are drawn along a side of the picture this long, at this
/// resolution.
fn drawn_side(shown: u32, resolution: f32) -> u32 {
    ((shown as f32 * resolution).round() as u32).max(1)
}

/// One image a frame is drawn into: its label, format and samples a pixel, at the
/// picture's size times `resolution`, to be used as `usage` says too.
fn target(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    resolution: f32,
    (label, format, sample_count): (&str, wgpu::TextureFormat, u32),
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    let drawn = |shown: u32| drawn_side(shown, resolution);
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: drawn(config.width),
                height: drawn(config.height),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
            // The picture is drawn into as plain numbers too.
            view_formats: match format == config.format && sample_count > 1 {
                true => &config.view_formats,
                false => &[],
            },
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

fn targets(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    flat: wgpu::TextureFormat,
    resolution: f32,
) -> Targets {
    let read = wgpu::TextureUsages::TEXTURE_BINDING;
    let make = |what, usage| target(device, config, resolution, what, usage);
    let color = make(
        ("picture", config.format, SAMPLES),
        wgpu::TextureUsages::empty(),
    );
    Targets {
        flat: color.texture().create_view(&wgpu::TextureViewDescriptor {
            label: Some("flat picture"),
            format: Some(flat),
            ..Default::default()
        }),
        color,
        // The water reads it.
        depth: make(("depth", DEPTH_FORMAT, SAMPLES), read),
        solid: make(("solid", config.format, 1), read),
        resolution,
        small: None,
    }
}

pub(crate) fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: (room * INSTANCE_FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Puts an image on the device, with each smaller copy of itself, ready to bind.
fn hold(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    image: &Image,
) -> Held {
    let mut levels = vec![image.clone()];
    while let Some(next) = levels.last().and_then(Image::halved) {
        levels.push(next);
    }
    for level in &mut levels {
        if let Some(bled) = level.bled() {
            *level = bled;
        }
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("image"),
        size: wgpu::Extent3d {
            width: image.width(),
            height: image.height(),
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (level, pixels) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels.rgba(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pixels.width() * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: pixels.width(),
                height: pixels.height(),
                depth_or_array_layers: 1,
            },
        );
    }
    // The largest copy that is no more than eight pixels each way.
    let small = levels
        .iter()
        .find(|level| level.width() <= 8 && level.height() <= 8)
        .unwrap_or(image);
    let small = Small {
        width: small.width(),
        height: small.height(),
        pixels: small
            .rgba()
            .chunks(4)
            .map(|pixel| [0, 1, 2].map(|c| plan::srgb_to_linear(f32::from(pixel[c]) / 255.0)))
            .collect(),
    };
    let view = texture.create_view(&Default::default());
    Held {
        group: bind_image(device, layout, &view, sampler),
        view,
        small,
        texture,
    }
}

/// An image and what reads it, ready to bind.
fn bind_image(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("image"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::naga;

    /// A pipeline whose shader does not compile, made on a thread as the player makes
    /// them, is told as a fault naming it, and nothing waits on it for ever.
    #[test]
    #[allow(clippy::disallowed_methods, clippy::disallowed_types)]
    fn a_pipeline_that_cannot_be_made_is_a_fault_not_a_wait() {
        let Ok(graphics) = pollster::block_on(Graphics::request(&Instance::new(), Gpu::Low)) else {
            println!("SKIPPED: no graphics adapter");
            return;
        };
        let device = graphics.device.clone();
        let faults = catch_errors(&device);
        let told = std::sync::Arc::clone(&faults);
        let mut later: Later<wgpu::RenderPipeline> = Later::new(Box::new(move || {
            over_pipeline(
                &device,
                "broken",
                "@vertex fn vertex() -> this is not a shader",
                &[],
                wgpu::TextureFormat::Rgba8Unorm,
                false,
                &told,
            )
        }));
        let runner: Runner = Box::new(|job| {
            std::thread::spawn(job);
        });
        later.start(&runner);
        let started = std::time::Instant::now();
        let fault = loop {
            later.poll();
            if let Some(fault) = fault_of(&faults, &[("broken", later.failed())]) {
                break fault;
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(20),
                "the pipeline's thread was waited on for ever"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(
            fault.contains("the broken shader does not compile: line 1"),
            "{fault}"
        );
    }

    /// Reads a shader and checks it as the device would, without a device.
    fn check(name: &str, source: &str) -> naga::Module {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            // The marks of highlights are written sample by sample.
            naga::valid::Capabilities::MULTISAMPLED_SHADING,
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(source)));
        module
    }

    #[test]
    fn every_shader_is_valid() {
        check("block", &block_source(true));
        check("plain block", &block_source(false));
        check("model", &model_source(true));
        check("plain model", &model_source(false));
        check("model shadow", MODEL_SHADOW_SOURCE);
        check("sky", &sky_source());
        check("shadow", SHADOW_SOURCE);
        check("terrain", &terrain_source());
        check("terrain shadow", TERRAIN_SHADOW_SOURCE);
        check("pointer", POINTER_SOURCE);
        check("stretch", STRETCH_SOURCE);
        check("vignette", VIGNETTE_SOURCE);
        check("effects", &effect_source());
        check("post", &post_source());
        check("clouds", &clouds_source());
        check("overlay", crate::gui::overlay::SOURCE);
        check("gui", gui::SOURCE);
        check("highlight", highlight::SOURCE);
        check("highlight mark", &highlight::mark_source());
    }

    #[test]
    fn the_pointer_covers_its_own_pixels() {
        let pointer = Pointer {
            image: "pointer".into(),
            position: [47.6, 10.2],
            size: [32.0, 20.0],
        };
        let place = pointer_place(&pointer, [200.0, 100.0], true);
        // Left 48, top 10, right 80, bottom 30, with up positive.
        for (got, wanted) in place.iter().zip([-0.52, 0.8, -0.2, 0.4, 1.0]) {
            assert!((got - wanted).abs() < 1e-6, "{place:?}");
        }
    }

    #[test]
    fn the_globals_are_as_long_as_the_shaders_expect() {
        let module = check("block", &block_source(true));
        check("plain block", &block_source(false));
        let (_, globals) = module
            .global_variables
            .iter()
            .find(|(_, variable)| variable.name.as_deref() == Some("globals"))
            .unwrap();
        let size = module.types[globals.ty].inner.size(module.to_ctx());
        assert_eq!(size as usize, GLOBALS_FLOATS * 4);
    }

    #[test]
    fn the_terrain_shader_is_told_as_much_as_it_expects() {
        let module = check("terrain", &terrain_source());
        let size = |name: &str| {
            let (_, variable) = module
                .global_variables
                .iter()
                .find(|(_, variable)| variable.name.as_deref() == Some(name))
                .unwrap();
            module.types[variable.ty].inner.size(module.to_ctx()) as usize
        };
        assert_eq!(size("globals"), GLOBALS_FLOATS * 4);
        assert_eq!(size("terrain"), terrain_painter::TERRAIN_FLOATS * 4);
    }
}
