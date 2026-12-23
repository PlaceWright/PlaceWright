//! The machine's graphics: the adapter chosen, its device, and the device readied to
//! draw to a window or off screen.

use crate::frame::frame_timer;
use crate::RenderError;

/// Which of a machine's graphics adapters draws the picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Gpu {
    /// The fastest the machine has: a discrete adapter before an integrated one.
    #[default]
    Best,
    /// The one that uses least power, an integrated adapter where there is one: how
    /// the game runs on a lesser machine, for checking that it runs well there.
    Low,
    /// The one that draws in software, with the processor alone (WARP on Windows,
    /// Mesa's lavapipe on Linux): how the game runs on a machine with no graphics card.
    Software,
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
    pub(super) device: wgpu::Device,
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
            bends: flags.contains(wgpu::DownlevelFlags::VERTEX_STORAGE),
        }
    }
}

/// A device readied to draw to a window or canvas, which
/// [`WgpuRenderer::attached`] draws with.
pub struct Attached {
    pub(super) surface: Option<wgpu::Surface<'static>>,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) config: wgpu::SurfaceConfiguration,
    pub(super) flat: wgpu::TextureFormat,
    pub(super) description: String,
    /// Whether its vertex shaders read storage, which bends meshes.
    pub(super) bends: bool,
}

impl Attached {
    /// The same with meshes bent on the processor, as they are for a device that cannot.
    pub fn bent_on_processor(self) -> Attached {
        Attached {
            bends: false,
            ..self
        }
    }

    pub(super) fn new(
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
            bends: flags.contains(wgpu::DownlevelFlags::VERTEX_STORAGE),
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
pub(super) async fn device_for(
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
                Gpu::Software => wgpu::PowerPreference::None,
            },
            force_fallback_adapter: gpu == Gpu::Software,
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
