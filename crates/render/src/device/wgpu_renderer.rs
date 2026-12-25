//! [`Renderer`] on `wgpu`: Vulkan, Direct3D or Metal natively, WebGPU in a browser.
//!
//! The files beside this one hold the rest of it: `graphics` the device and what it
//! draws to, `setup` what is made at the start, `ready` what frames need before they are
//! drawn, `draw` a frame, with `shadow_pass`, `world_pass` and `over` for its parts, and
//! `capture` a picture taken.

use std::collections::HashMap;

use crate::adorn::AdornPainter;
use crate::device::faults::{fault_of, Faults};
use crate::device::graphics::{device_for, Attached, Gpu, Present};
use crate::device::images::{fits_live, hold, hold_live, write_patches, BoundSky, Held};
use crate::device::later::{Away, Later};
use crate::device::targets::Targets;
use crate::device::viewports::Viewports;
use crate::effects::EffectPainter;
use crate::frame::frame_timer::FrameTimer;
use crate::frame::plan;
use crate::frame::stamps::Stamps;
use crate::gui::gui_painter::GuiPainter;
use crate::gui::overlay::OverlayPainter;
use crate::highlight::HighlightPainter;
use crate::lighting::local_lights::LocalLights;
use crate::lighting::shadow::{Drawn, MAPS};
use crate::lighting::shadow_maps::ShadowMap;
use crate::models::model_painter::ModelPainter;
use crate::parts::block_pipelines::Blocks;
use crate::post::PostPainter;
use crate::terrain::terrain_painter::TerrainPainter;
use crate::{
    Detail, Frame, Image, LiveImage, MapKind, ModelMap, ModelMesh, Overlay, Patch, Presented,
    RenderError, Renderer,
};

/// The `wgpu` renderer, drawing to one window or canvas.
pub struct WgpuRenderer {
    /// `None` where pictures are only taken, never shown.
    pub(super) surface: Option<wgpu::Surface<'static>>,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) config: wgpu::SurfaceConfiguration,
    pub(super) description: String,
    pub(super) targets: Targets,
    /// The pipelines that draw blocks of a material with no pattern, whose shader
    /// leaves the patterns out and so compiles fast.
    pub(super) plain: Blocks,
    /// The pipelines that draw every material, patterns and all.
    pub(super) patterned: Blocks,
    /// Whether the last frame drew every block with the pipelines it is meant to be
    /// drawn with.
    pub(super) whole: bool,
    /// Draws the sky behind everything.
    pub(super) sky: Later<wgpu::RenderPipeline>,
    /// Stretches a picture drawn smaller than it is shown.
    pub(super) stretch: Later<wgpu::RenderPipeline>,
    /// Draws the depth of blocks into a shadow map, and clears a part of one.
    pub(super) shadow: Later<(wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    /// Draws the mouse pointer over the picture, and where it tells the shader to.
    pub(super) pointer: Later<wgpu::RenderPipeline>,
    /// Draws it over the finished picture instead, where an interface is over that.
    pub(super) pointer_last: Later<wgpu::RenderPipeline>,
    pub(super) pointer_place: wgpu::Buffer,
    pub(super) pointer_group: wgpu::BindGroup,
    /// Draws the vignette over the picture, and the colour it tells the shader.
    pub(super) vignette: Later<wgpu::RenderPipeline>,
    pub(super) vignette_colour: wgpu::Buffer,
    pub(super) vignette_group: wgpu::BindGroup,
    /// Draws the overlay over the finished picture.
    pub(super) overlay: OverlayPainter,
    /// Draws the frame's interfaces.
    pub(super) gui: GuiPainter,
    /// The format the finished picture is viewed as to draw an interface over it: one
    /// that takes sRGB numbers, where the device can view it so.
    pub(super) flat: wgpu::TextureFormat,
    /// Draws voxel terrain.
    pub(super) terrain: TerrainPainter,
    /// Draws custom meshes.
    pub(super) models: ModelPainter,
    /// Draws highlights over what they mark.
    pub(super) highlights: HighlightPainter,
    /// Draws particles, beams and trails.
    pub(super) effects: EffectPainter,
    pub(super) adorns: AdornPainter,
    pub(super) post: PostPainter,
    /// The lights in the world.
    pub(super) local_lights: LocalLights,
    pub(super) globals: wgpu::Buffer,
    pub(super) globals_group: wgpu::BindGroup,
    /// The sun's shadow maps.
    pub(super) shadow_maps: Vec<ShadowMap>,
    pub(super) image_layout: wgpu::BindGroupLayout,
    pub(super) sky_layout: wgpu::BindGroupLayout,
    pub(super) sampler: wgpu::Sampler,
    pub(super) sky_sampler: wgpu::Sampler,
    pub(super) white: Held,
    pub(super) images: HashMap<String, Held>,
    /// The sky's images ready to bind, the names they were bound from, and the light
    /// they give a face turned square to each of the six directions.
    pub(super) sky_group: Option<BoundSky>,
    pub(super) mesh: wgpu::Buffer,
    pub(super) instances: wgpu::Buffer,
    /// How many instances the instance buffer has room for.
    pub(super) instance_room: usize,
    /// The pictures within the interfaces.
    pub(super) viewports: Viewports,
    /// Counts what the renderer has been given.
    pub(super) given: u64,
    /// Where what is slow to make is made, if there is somewhere: the runner the host
    /// gave, or the browser.
    pub(super) away: Option<Away>,
    /// Whether the host readies what frames need, having called
    /// [`Renderer::prepare`].
    pub(super) host_prepares: bool,
    /// The first error the device reported.
    pub(super) faults: Faults,
    /// What each part of a frame costs the device, where it was asked to measure.
    pub(super) stamps: Option<Stamps>,
    /// How long the device takes over a whole frame, once the host has asked.
    pub(super) timer: Option<FrameTimer>,
    /// How much detail is drawn.
    pub(super) detail: Detail,
    /// What each shadow map was last drawn from, if it holds a drawing.
    pub(super) drawn_maps: [Option<Drawn>; MAPS],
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

    /// Why the picture cannot be drawn as it should, if it cannot: the first error
    /// the device reported, such as a shader that does not compile, or the reason a
    /// pipeline's work stopped.
    pub(super) fn fault(&self) -> Option<String> {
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
            ("adornments", self.adorns.failed()),
            ("post", self.post.failed()),
            ("overlay", self.overlay.failed()),
        ];
        fault_of(&self.faults, &named)
    }

    /// Whether the last frame drew everything as it looks. Until the plain block
    /// pipelines are ready only the sky is drawn; until those with the materials'
    /// patterns are, a material with a pattern is drawn plain. A host that readies frames
    /// itself (see [`Renderer::prepare`]) is drawn only what is ready. Otherwise
    /// every frame is whole.
    pub fn whole(&self) -> bool {
        self.whole
    }

    /// Gives the renderer somewhere to make what is slow to make, natively a thread
    /// of the host's: each pipeline is started on it at once. In a browser the browser
    /// itself does that, from the renderer's start.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_runner(&mut self, runner: crate::Runner) {
        self.away = Some(runner);
        self.start_pipelines(true);
    }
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
        self.given += 1;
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
        self.sky_changed();
        // Terrain may hold an older image of this name.
        self.terrain.offer(name);
    }

    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        self.given += 1;
        self.models.set_mesh(&self.device, name, mesh);
    }

    fn set_map(&mut self, name: &str, kind: MapKind, map: Option<ModelMap>) {
        self.given += 1;
        self.models
            .set_map(&self.device, &self.queue, name, kind, map);
    }

    fn patch_image(&mut self, name: &str, live: &LiveImage, patches: &[Patch]) {
        self.given += 1;
        if live.kind().is_some() {
            let (device, queue) = (&self.device, &self.queue);
            return self.models.patch_map(device, queue, name, live, patches);
        }
        let held = self.images.get(name);
        if !held.is_some_and(|held| fits_live(&held.texture, live)) {
            let held = hold_live(&self.device, &self.image_layout, &self.sampler, live);
            self.images.insert(name.to_owned(), held);
            self.gui.image_changed(name);
            self.sky_changed();
        }
        if let Some(held) = self.images.get(name) {
            write_patches(&self.queue, &held.texture, patches);
        }
        self.gui.pixels_changed(name);
    }

    fn forget(&mut self, name: &str) {
        self.given += 1;
        if self.images.remove(name).is_some() {
            self.gui.image_changed(name);
            self.sky_changed();
        }
        self.models.forget(name);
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
        let mut drawn = std::iter::once(frame).chain(frame.viewports.iter().map(|v| &*v.frame));
        self.patterned.wanted |=
            drawn.any(|frame| plan::has_patterned(frame, &|block| self.models.stand(block)));
        self.post.want(&frame.post, &self.detail);
        let terrain = frame.terrain.as_ref();
        self.start_pipelines(terrain.is_some());
        if self.away.is_none() {
            self.make_pipelines(terrain.is_some(), more);
        }
        let mut models = self
            .models
            .prepare(&self.device, &frame.blocks, self.away.as_ref(), more);
        for view in &frame.viewports {
            let blocks = &view.frame.blocks;
            models += self
                .models
                .prepare(&self.device, blocks, self.away.as_ref(), more);
        }
        let highlights = self.highlights.prepare(frame, self.away.as_ref(), more);
        let adorns = self.adorns.ready(&frame.adorns, self.away.as_ref(), more);
        let pipelines = self.pipelines_waiting(terrain.is_some()) + models + highlights + adorns;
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
        self.take_picture(frame)
    }

    fn description(&self) -> String {
        self.description.clone()
    }
}
