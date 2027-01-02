//! A picture taken: a frame drawn off screen and its pixels read back.

use crate::device::make::buffer_of;
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::{Frame, Image, RenderError};

impl WgpuRenderer {
    /// Draws a frame off screen and reads its pixels back; see
    /// [`Renderer::capture`](crate::Renderer::capture).
    pub(super) fn take_picture(&mut self, frame: &Frame) -> Result<Image, RenderError> {
        let texture = self.picture_texture();
        // A picture taken is of everything the frame wants, waited for if need be.
        self.ready_all(frame);
        if let Some(fault) = self.fault() {
            return Err(RenderError::Graphics(fault));
        }
        // It is the same whatever was drawn before it.
        self.kept_maps = Default::default();
        self.kept_roofs = None;
        self.draw(frame, &texture);
        self.read_back(&texture)
    }

    /// The pixels of a texture of the picture's format, once all that was drawn to it is.
    pub(super) fn read_back(&self, texture: &wgpu::Texture) -> Result<Image, RenderError> {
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
        let (width, height) = (texture.width(), texture.height());
        // Rows in the buffer are padded to the alignment a copy needs.
        let row = width * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let size = u64::from(padded) * u64::from(height);
        let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
        let buffer = buffer_of(&self.device, "capture", size, usage);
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
}
