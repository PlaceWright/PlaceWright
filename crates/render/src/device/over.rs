//! What is drawn over the picture whatever its depth: the vignette and the mouse
//! pointer.

use crate::device::faults::{shader, Faults};
use crate::device::later::Later;
use crate::device::make::{bytes, pipeline_layout};
use crate::device::pipeline::{depth, picture_samples, strip, target, Recipe};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::{Frame, Pointer, Vignette};

/// A pipeline that draws a strip of four corners over the picture, whatever its
/// depth: the pointer's or the vignette's. If `last`, over the finished picture, which
/// has no depth and one sample a pixel.
pub(super) fn over_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    groups: &[&wgpu::BindGroupLayout],
    format: wgpu::TextureFormat,
    last: bool,
    faults: &Faults,
) -> wgpu::RenderPipeline {
    let shader = shader(device, label, source, faults);
    let layout = pipeline_layout(device, label, groups);
    let mut recipe = Recipe {
        fragment: Some("fragment"),
        primitive: strip(),
        target: target(format, Some(wgpu::BlendState::ALPHA_BLENDING)),
        ..Recipe::new(label, &layout, &shader)
    };
    if !last {
        // Over everything, whatever its depth.
        recipe.depth = Some(depth(false, wgpu::CompareFunction::Always));
        recipe.multisample = picture_samples();
    }
    recipe.make(device)
}

impl WgpuRenderer {
    /// Draws the vignette over the picture, and the pointer if `pointer`, and says
    /// whether each was drawn that was wanted.
    pub(super) fn draw_over(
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
    pub(super) fn draw_pointer(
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
}

/// What the vignette's shader is told: its colour as the target takes it, which is
/// linear light where the target encodes sRGB itself and sRGB where it does not, and its strength.
fn vignette_colour(vignette: &Vignette, encodes: bool) -> [f32; 4] {
    let [r, g, b] = vignette.color.channels(encodes);
    [r, g, b, vignette.strength.clamp(0.0, 1.0)]
}

/// How many floats the pointer's shader is told.
pub(super) const POINTER_FLOATS: usize = 8;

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
        if encodes { 0.0 } else { 1.0 },
        0.0,
        0.0,
        0.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_covers_its_own_pixels() {
        let pointer = Pointer {
            image: "pointer".into(),
            position: [47.6, 10.2],
            size: [32.0, 20.0],
        };
        let place = pointer_place(&pointer, [200.0, 100.0], false);
        // Left 48, top 10, right 80, bottom 30, with up positive.
        for (got, wanted) in place.iter().zip([-0.52, 0.8, -0.2, 0.4, 1.0]) {
            assert!((got - wanted).abs() < 1e-6, "{place:?}");
        }
    }
}
