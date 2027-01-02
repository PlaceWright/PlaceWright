//! The picture as a part of a window, among an editor's panels: a frame is drawn to a
//! texture of the picture's own size, which the overlay then shows where it names it. The
//! frame is drawn as it is for a whole window.

use std::sync::Arc;

use crate::device::graphics::Attached;
use crate::device::make::picture_pass;
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::gui::overlay::Ground;
use crate::{Frame, Image, Presented, RenderError};

/// The window around the picture.
pub(super) struct Around {
    /// The window's width and height in pixels.
    size: [u32; 2],
    /// The picture as last drawn, which the overlay holds too.
    picture: Option<wgpu::Texture>,
}

impl WgpuRenderer {
    /// From now on the picture is a part of a window of this many pixels, which
    /// [`show_window`](Self::show_window) draws: [`resize`](crate::Renderer::resize) says how large
    /// the part is, and the overlay is over the whole window and says where the part goes,
    /// with a mesh that names [`Overlay::PICTURE`](crate::Overlay::PICTURE). A zero size is
    /// ignored.
    pub fn set_window(&mut self, width: u32, height: u32) {
        let size = [width, height];
        if width == 0 || height == 0 || self.window_size() == Some(size) {
            return;
        }
        let picture = self.around.take().and_then(|around| around.picture);
        self.around = Some(Around { size, picture });
        self.acquired = None;
        self.configure_surface();
    }

    fn window_size(&self) -> Option<[u32; 2]> {
        self.around.as_ref().map(|around| around.size)
    }

    /// Sets the surface up at the size of the window it is of, if there is one.
    pub(super) fn configure_surface(&self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let mut config = self.config.clone();
        if let Some([width, height]) = self.window_size() {
            (config.width, config.height) = (width, height);
        }
        surface.configure(&self.device, &config);
    }

    /// Draws the window and shows it: `frame` in the picture's place, or with `None` the
    /// picture as it was last drawn.
    pub fn show_window(&mut self, frame: Option<&Frame>) -> Presented {
        if self.surface.is_some() {
            let Some(target) = self.acquired.take().or_else(|| self.next_picture()) else {
                self.configure_surface();
                return Presented::Skipped;
            };
            if !self.host_prepares {
                frame.into_iter().for_each(|frame| self.ready_all(frame));
            }
            self.draw_window(frame, &target.texture);
            self.queue.present(target);
            return Presented::Yes;
        }
        Presented::Skipped
    }

    /// Draws the window off screen, with everything `frame` wants waited for, and returns its
    /// pixels.
    pub fn capture_window(&mut self, frame: &Frame) -> Result<Image, RenderError> {
        self.ready_all(frame);
        if let Some(fault) = self.fault() {
            return Err(RenderError::Graphics(fault));
        }
        self.kept_maps = Default::default();
        self.kept_roofs = None;
        let size = self.window_size();
        let size = size.unwrap_or([self.config.width, self.config.height]);
        let window = self.shown_texture(size);
        self.draw_window(Some(frame), &window);
        self.read_back(&window)
    }

    /// Another renderer on the same device, for a picture of this many pixels that this one
    /// [shows](Self::show_beside) in its window beside its own. It holds nothing of what this
    /// one was given.
    pub fn beside(&self, width: u32, height: u32) -> WgpuRenderer {
        let size = [width.max(1), height.max(1)];
        let attached = Attached {
            surface: None,
            device: self.device.clone(),
            queue: self.queue.clone(),
            config: wgpu::SurfaceConfiguration {
                width: size[0],
                height: size[1],
                ..self.config.clone()
            },
            flat: self.flat,
            description: self.description.clone(),
            bends: self.bends,
            llvmpipe: self.llvmpipe,
        };
        let told = (Arc::clone(&self.faults), Arc::clone(&self.lost));
        let mut beside = WgpuRenderer::told(attached, told.0, told.1);
        let picture = None;
        beside.around = Some(Around { size, picture });
        beside
    }

    /// Draws a frame to the picture that the renderer this one is [beside](Self::beside)
    /// shows.
    pub fn draw_beside(&mut self, frame: &Frame) {
        if !self.host_prepares {
            self.ready_all(frame);
        }
        let picture = self.part();
        self.draw(frame, &picture);
    }

    /// From now on the overlay image `id` is the picture `other` last
    /// [drew](Self::draw_beside), with nothing under it seen through. To be called again once
    /// that has another size; what is drawn to it anew shows by itself.
    pub fn show_beside(&mut self, id: u64, other: &WgpuRenderer) {
        let picture = other.around.as_ref().and_then(|a| a.picture.as_ref());
        if let Some(picture) = picture {
            let (device, flat) = (&self.device, Some(self.flat));
            self.overlay.hold(device, id, picture.clone(), flat, true);
        }
    }

    /// Lets go of an overlay image.
    pub fn forget_overlay_image(&mut self, id: u64) {
        self.overlay.forget(id);
    }

    fn draw_window(&mut self, frame: Option<&Frame>, window: &wgpu::Texture) {
        if let Some(frame) = frame {
            let picture = self.part();
            self.draw(frame, &picture);
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let view = window.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.flat),
            ..Default::default()
        });
        drop(picture_pass(
            &mut encoder,
            "window",
            &view,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            None,
        ));
        let size = [window.width(), window.height()];
        self.overlay.draw(
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            size,
            Ground::Window,
        );
        self.queue.submit([encoder.finish()]);
    }

    /// The texture the picture is drawn to, made anew when the picture has another size.
    fn part(&mut self) -> wgpu::Texture {
        let size = [self.config.width, self.config.height];
        let held = self.around.as_ref().and_then(|a| a.picture.as_ref());
        if let Some(picture) = held.filter(|p| [p.width(), p.height()] == size) {
            return picture.clone();
        }
        let picture = self.picture_texture();
        if let Some(around) = &mut self.around {
            around.picture = Some(picture.clone());
        }
        self.overlay
            .show_picture(&self.device, picture.clone(), self.flat);
        picture
    }
}
