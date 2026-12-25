//! Drawing an image at the size of a layer of terrain's images. It is done on the device,
//! from the image as it is held there, so it matters not whether the image or the ground
//! that shows it came first.

use crate::device::faults::{shader, Faults};
use crate::device::make::{bind, group_layout, image_entry, layers_of, pipeline_layout};
use crate::device::pipeline::full_screen;

/// What an image is drawn at another size with.
pub(super) struct Fitter {
    layout: wgpu::BindGroupLayout,
    /// Into a target in sRGB, and into one of numbers.
    colour: wgpu::RenderPipeline,
    numbers: wgpu::RenderPipeline,
}

impl Fitter {
    pub(super) fn new(device: &wgpu::Device, faults: &Faults) -> Fitter {
        let layout = group_layout(device, "terrain image", &[image_entry(0)]);
        let module = shader(
            device,
            "terrain image",
            crate::device::shaders::FITTED_SOURCE,
            faults,
        );
        let groups = pipeline_layout(device, "terrain image", &[&layout]);
        let pipeline = |entry: &str, format| {
            let entry = (&module, entry);
            full_screen(device, "terrain image", &groups, entry, format, None, false)
        };
        Fitter {
            colour: pipeline("colour", wgpu::TextureFormat::Rgba8UnormSrgb),
            numbers: pipeline("numbers", wgpu::TextureFormat::Rgba8Unorm),
            layout,
        }
    }

    /// The image, which is held in sRGB, drawn `side` pixels each way in `format` with
    /// `levels` copies ever smaller, to be copied from.
    pub(super) fn draw(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        image: &wgpu::Texture,
        (side, levels): (u32, u32),
        format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let made = layers_of(
            device,
            "terrain image",
            [side, side, 1],
            levels,
            format,
            usage,
        );
        for level in 0..levels {
            let one = |texture: &wgpu::Texture, level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            };
            let source = one(image, source_level(image, side >> level));
            let target = one(&made, level);
            let resources = [wgpu::BindingResource::TextureView(&source)];
            let group = bind(device, "terrain image", &self.layout, resources);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terrain image"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(if format == format.add_srgb_suffix() {
                &self.colour
            } else {
                &self.numbers
            });
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        made
    }
}

/// The smallest copy of an image that is no smaller than `side` either way, so every
/// pixel of it counts; the image itself where it is smaller.
fn source_level(image: &wgpu::Texture, side: u32) -> u32 {
    let least = image.width().min(image.height());
    (0..image.mip_level_count())
        .rev()
        .find(|level| least >> level >= side.max(1))
        .unwrap_or(0)
}
