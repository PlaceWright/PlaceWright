//! [`Renderer`] on `wgpu`: Vulkan, Direct3D or Metal natively, WebGPU in a browser.
//!
//! The files beside this one hold the rest of it: `graphics` the device and what it
//! draws to, `setup` what is made at the start, `ready` what frames need before they are
//! drawn, `draw` a frame, with `shadow_pass`, `world_pass` and `over` for its parts, and
//! `capture` a picture taken.

use std::collections::HashMap;

use crate::adorn::AdornPainter;
use crate::device::draw::Planned;
use crate::device::faults::{fault_of, Faults, Lost};
use crate::device::graphics::{device_for, Attached, Gpu, Present, ASTC, BC};
use crate::device::images::{
    fits_live, hold, hold_blocks, hold_live, write_patches, BoundSky, Held,
};
use crate::device::later::{Away, Later};
use crate::device::setup::GlobalsParts;
use crate::device::targets::Targets;
use crate::device::viewports::Viewports;
use crate::device::window::Around;
use crate::effects::EffectPainter;
use crate::frame::done_watch::{Clock, DoneWatch};
use crate::frame::frame_timer::FrameTimer;
use crate::frame::stamps::Stamps;
use crate::gui::gui_painter::GuiPainter;
use crate::gui::overlay::OverlayPainter;
use crate::highlight::HighlightPainter;
use crate::lighting::local_lights::LocalLights;
use crate::lighting::near_lights::NearLights;
use crate::lighting::shadow::{Cascade, Drawn, Restless, CASCADES, MAPS};
use crate::lighting::shadow_maps::{ShadowMap, ShadowPipelines, Still};
use crate::models::model_painter::ModelPainter;
use crate::parts::block_pipelines::Blocks;
use crate::post::PostPainter;
use crate::terrain::terrain_painter::TerrainPainter;
use crate::{
    BlockTexture, Detail, Families, Frame, Image, Left, LiveImage, MapKind, ModelMap, ModelMesh,
    Overlay, PassTimes, Patch, Presented, RenderError, Renderer,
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
    pub(super) shadow: Later<ShadowPipelines>,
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
    /// What of the adapter a renderer [beside](Self::beside) this one goes by, as
    /// [`Attached`] has it.
    pub(super) bends: bool,
    pub(super) llvmpipe: bool,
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
    /// What the group is made of beside the shadow maps, which may come in another size.
    pub(super) globals_parts: GlobalsParts,
    /// The sun's shadow maps.
    pub(super) shadow_maps: Vec<ShadowMap>,
    /// How many texels wide and high each is.
    pub(super) shadow_maps_size: u32,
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
    /// Why the device was lost, if it was.
    pub(super) lost: Lost,
    /// What each part of a frame costs the device, where it was asked to measure.
    pub(super) stamps: Option<Stamps>,
    /// How long the device takes over a whole frame, once the host has asked.
    pub(super) timer: Option<FrameTimer>,
    /// When the device is done with each frame, where the host asked to watch it.
    pub(super) watch: Option<DoneWatch>,
    /// How much detail is drawn.
    pub(super) detail: Detail,
    /// What of the light near a point the picture being drawn has.
    pub(super) lights: NearLights,
    /// What each shadow map was last drawn from, if it holds a drawing.
    pub(super) drawn_maps: [Option<Drawn>; MAPS],
    /// Whether custom meshes can be drawn into them yet: what draws them there is made beside
    /// the frames.
    pub(super) models_cast: bool,
    /// What stands still of each, once it has been drawn again in part for so many frames.
    pub(super) stills: [Option<Still>; MAPS],
    pub(super) steady: [u32; MAPS],
    /// For how many frames each has waited to be drawn again.
    pub(super) waited: [u32; MAPS],
    /// Whether blocks move, so that what stands still is without them.
    pub(super) blocks_move: Restless,
    /// The sun's maps the last frame looked in, which the next may look in again.
    pub(super) kept_maps: [Option<Cascade>; CASCADES],
    /// And the roofs' map.
    pub(super) kept_roofs: Option<Cascade>,
    pub(super) planned: Planned,
    /// The window around the picture, where the picture is only a part of it.
    pub(super) around: Option<Around>,
    /// The window's picture the next frame is drawn to, if it has been waited for.
    pub(super) acquired: Option<wgpu::SurfaceTexture>,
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
        // What goes wrong on a lost device goes wrong for that.
        let lost = self.stopped();
        lost.or_else(|| fault_of(&self.faults, &named))
    }

    /// Whether the last frame drew everything as it looks. Until the plain block
    /// pipelines are ready only the sky is drawn; until those with the materials'
    /// patterns are, a material with a pattern is drawn plain. A host that readies frames
    /// itself (see [`Renderer::prepare`]) is drawn only what is ready. Otherwise
    /// every frame is whole.
    pub fn whole(&self) -> bool {
        self.whole
    }

    /// From now on watches when the device is done with each frame, by the host's `clock`, to
    /// tell [`Renderer::done_within`] and [`Renderer::not_done`]. For a host whose device may
    /// not tell how long it took.
    pub fn watch(&mut self, clock: Clock) {
        self.watch = Some(DoneWatch::new(clock));
    }

    /// Waits for the window's next picture, if there is one.
    pub(super) fn next_picture(&self) -> Option<wgpu::SurfaceTexture> {
        match self.surface.as_ref()?.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(picture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(picture) => Some(picture),
            _ => None,
        }
    }

    /// Gives the renderer somewhere to make what is slow to make, natively a thread
    /// of the host's: each pipeline is started on it at once. In a browser the browser
    /// itself does that, from the renderer's start.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_runner(&mut self, runner: crate::Runner) {
        self.away = Some(runner);
        self.start_pipelines(true);
    }

    fn hold_image(&mut self, name: &str, held: Held) {
        self.images.insert(name.to_owned(), held);
        self.gui.image_changed(name);
        // The sky may have been bound without it.
        self.sky_changed();
        // Terrain may hold an older image of this name.
        self.terrain.offer(name);
    }
}

impl Renderer for WgpuRenderer {
    fn stopped(&self) -> Option<String> {
        self.lost.lock().ok().and_then(|lost| lost.clone())
    }

    fn lose(&mut self, panics: bool) {
        assert!(!panics, "the graphics device was lost on purpose");
        self.device.destroy();
        // Natively it is told as the device is next asked after, once it has drawn what it was
        // given, which a slow one is at for seconds.
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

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
        // The window around a part is as it was, and so is its picture that was waited for: one
        // let go of unshown is never given back, and the next wait for one takes a second.
        let part = self.around.is_some();
        if part && [self.config.width, self.config.height] == [width, height] {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        if !part {
            // One of the old size is let go of before the surface is set up again.
            self.acquired = None;
            self.configure_surface();
        }
        self.remake_targets(self.targets.resolution);
    }

    fn set_detail(&mut self, detail: Detail) {
        self.detail = detail;
        if self.shadow_maps_size != detail.shadow_size {
            self.size_shadow_maps(detail.shadow_size);
        }
    }

    fn done_within(&mut self) -> Option<f64> {
        self.watch.as_ref()?.told().0
    }

    fn not_done(&mut self) -> usize {
        let takes = self.device_time();
        let Some(watch) = &self.watch else {
            return 0;
        };
        takes.map_or_else(|| watch.told().1, |takes| watch.still_at(takes))
    }

    fn device_time(&mut self) -> Option<f64> {
        if self.timer.is_none() {
            self.timer = FrameTimer::new(&self.device, &self.queue);
        }
        self.timer.as_mut()?.last(&self.device)
    }

    fn passes_took(&mut self) -> Vec<(&'static str, f64)> {
        self.device_time();
        self.timer.as_mut().map_or(Vec::new(), FrameTimer::parts)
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
        self.hold_image(name, held);
    }

    fn takes_blocks(&self) -> Families {
        let features = self.device.features();
        Families {
            bc: features.contains(BC),
            astc: features.contains(ASTC),
        }
    }

    fn set_block_image(&mut self, name: &str, image: BlockTexture) {
        self.given += 1;
        let (layout, sampler) = (&self.image_layout, &self.sampler);
        let held = hold_blocks(&self.device, &self.queue, layout, sampler, &image);
        self.hold_image(name, held);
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

    /// Where there is no picture, most often as the window has another size, the surface is
    /// left for `render` to set up again: that takes a while, and the new size may be told of
    /// before then.
    fn acquire(&mut self) -> bool {
        if self.surface.is_some() && self.acquired.is_none() {
            self.acquired = self.next_picture();
            return self.acquired.is_some();
        }
        true
    }

    fn render(&mut self, frame: &Frame) -> Presented {
        if self.surface.is_none() {
            // Drawn all the same, so a host can measure what frames cost.
            if !self.host_prepares {
                self.ready_all(frame);
            }
            self.draw(frame, &self.picture_texture());
            return Presented::Skipped;
        }
        let Some(target) = self.acquired.take().or_else(|| self.next_picture()) else {
            self.configure_surface();
            return Presented::Skipped;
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
    ) -> Result<Left, RenderError> {
        self.host_prepares = true;
        if self.stopped().is_some() {
            return Ok(Left::UNKNOWN);
        }
        self.effects.want(frame.effects.as_ref());
        let lights = self.want_lights(frame);
        self.models.turn_to(None);
        self.post.want(&frame.post, &self.detail);
        let terrain = frame.terrain.as_ref();
        self.start_pipelines(terrain.is_some());
        if self.away.is_none() {
            self.make_pipelines(terrain.is_some(), more);
        }
        let mut models = self.models.prepare(
            &self.device,
            &frame.blocks,
            lights,
            self.away.as_ref(),
            more,
        );
        for view in &frame.viewports {
            self.models.turn_to(Some(&view.name));
            let blocks = &view.frame.blocks;
            let away = self.away.as_ref();
            models += self
                .models
                .prepare(&self.device, blocks, NearLights::NONE, away, more);
        }
        self.models.turn_to(None);
        let highlights = self.highlights.prepare(frame, self.away.as_ref(), more);
        let adorns = self.adorns.ready(&frame.adorns, self.away.as_ref(), more);
        let pipelines = self.pipelines_waiting(terrain.is_some()) + models + highlights + adorns;
        if let Some(fault) = self.fault() {
            // What goes wrong on a device that was lost meanwhile goes wrong for that.
            return match self.stopped() {
                Some(_) => Ok(Left::UNKNOWN),
                None => Err(RenderError::Graphics(fault)),
            };
        }
        let chunks = self
            .terrain
            .upload(&self.device, &self.queue, terrain, more);
        let (eye, reach) = (frame.camera.transform.position, self.grass_reach());
        let grass = self
            .terrain
            .follow_grass(&self.device, terrain, eye, reach, Some(more));
        Ok(Left {
            pipelines,
            ground: chunks + grass,
        })
    }

    fn finish(&mut self) {
        // A browser cannot wait; there this returns at once.
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    fn pass_times(&mut self) -> Vec<PassTimes> {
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
