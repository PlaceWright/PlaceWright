//! Draws a frame's interfaces.

use std::collections::HashMap;
use std::rc::Rc;

use crate::device::faults::Faults;
use crate::device::later::{Away, Later, Work};
use crate::device::make::{
    buffer_of, group_layout, image_entry, picture_pass, sampler_entry, texture_of, uniform_entry,
    write_patch,
};
use crate::device::targets::is_srgb;
use crate::gui::gui_pipelines::{pipelines, Pipelines};
use crate::gui::held::{bind_buffer, bind_textures, view_buffer, Canvas, HeldLayer};
use crate::gui::quads::{Batch, Texture};
use crate::gui::view::{group_view, push_view, screen_view, world_view, VIEW_STRIDE};
use crate::gui::{GuiLayer, GuiPlace};
use crate::math;
use crate::Camera;

/// What the interface is drawn into.
#[derive(Clone, Copy)]
pub(crate) struct Setup {
    /// The format the finished picture is viewed as when screen layers are drawn: one
    /// that takes sRGB numbers, where the device can view it so.
    pub screen: wgpu::TextureFormat,
    /// The format of the picture the world is drawn into.
    pub world: wgpu::TextureFormat,
}

/// Draws the frame's interfaces.
pub(crate) struct GuiPainter {
    pipelines: Later<Pipelines>,
    setup: Setup,
    view_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    pub(super) gradient_layout: wgpu::BindGroupLayout,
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
    pub(super) images: HashMap<Rc<str>, wgpu::BindGroup>,
    pub(super) layers: Vec<HeldLayer>,
    /// Groups' textures none shows now, kept for the frame.
    pub(super) spare: Vec<Canvas>,
    /// Counts changes to the images and the glyphs, and to the pixels of images that
    /// stay.
    pub(super) state: u64,
    pixels: u64,
}

impl GuiPainter {
    pub(crate) fn new(device: &wgpu::Device, setup: Setup, faults: &Faults) -> GuiPainter {
        let buffer = |visibility, ty, has_dynamic_offset| wgpu::BindGroupLayoutEntry {
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset,
                min_binding_size: None,
            },
            ..uniform_entry(0, visibility)
        };
        let view_entry = buffer(
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            wgpu::BufferBindingType::Uniform,
            true,
        );
        let view_layout = group_layout(device, "gui view", &[view_entry]);
        let gradient_entry = buffer(
            wgpu::ShaderStages::FRAGMENT,
            wgpu::BufferBindingType::Storage { read_only: true },
            false,
        );
        let gradient_layout = group_layout(device, "gui gradients", &[gradient_entry]);
        let texture_entries = [
            image_entry(0),
            image_entry(1),
            sampler_entry(2),
            sampler_entry(3),
        ];
        let texture_layout = group_layout(device, "gui textures", &texture_entries);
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
            &buffer_of(device, "no gui gradients", 16, wgpu::BufferUsages::STORAGE),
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
            pixels: 0,
        }
    }

    /// Starts making the pipelines on the runner.
    pub(crate) fn start(&mut self, away: &Away) {
        self.pipelines.start(away);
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

    /// Whether a viewport's picture is read as linear light: it is drawn in the world's
    /// format.
    pub(super) fn linear_views(&self) -> bool {
        is_srgb(self.setup.world)
    }

    /// The renderer now holds another image under this name.
    pub(crate) fn image_changed(&mut self, name: &str) {
        self.images.remove(name);
        self.state += 1;
    }

    /// Some pixels of the image of this name are others: the groups that may show it are
    /// drawn anew.
    pub(crate) fn pixels_changed(&mut self, name: &str) {
        if self.images.contains_key(name) {
            self.pixels += 1;
        }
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
        write_patch(
            queue,
            glyphs,
            0,
            [at[0], at[1], 0],
            [width, height],
            coverage,
        );
    }

    /// A texture bound beside the glyphs.
    pub(super) fn bind(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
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
        let pixel = 2.0 * camera.half_size(aspect)[1] / rows.max(1) as f32;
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
                if group.drawn != Some((self.state, self.pixels)) {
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
            let mut pass = picture_pass(
                encoder,
                "gui group",
                &layer.groups[inner].canvas.view,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                timed(false),
            );
            mark(&mut pass, "between passes");
            pass.set_pipeline(&pipelines.group);
            self.draw(&mut pass, layer, &layer.groups[inner].batches, view);
            mark(&mut pass, "gui");
            drop(pass);
            self.layers[index].groups[inner].drawn = Some((self.state, self.pixels));
        }
        true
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
