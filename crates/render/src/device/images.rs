//! The images on the device by name, and the sky's bound together.

use std::rc::Rc;

use crate::device::make::{bind, bind_image, texture_of_levels};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::frame::plan;
use crate::sky::{self, Small};
use crate::{Image, Sky};

/// The sky images now bound: their names, the bind group, the sky's light and the turn
/// it was worked out for.
pub(super) type BoundSky = (
    Vec<Option<Rc<str>>>,
    wgpu::BindGroup,
    [[f32; 3]; 6],
    [[f32; 3]; 3],
);

/// An image on the device.
pub(crate) struct Held {
    /// Ready to bind for a block's surface.
    pub(super) group: wgpu::BindGroup,
    pub(crate) view: wgpu::TextureView,
    /// The image a few pixels each way, for working out the sky's light.
    pub(super) small: Small,
    /// The image and its smaller copies, which terrain copies into its own.
    pub(crate) texture: wgpu::Texture,
}

impl WgpuRenderer {
    /// The sky's images ready to bind: the six round the eye, the sun and the moon. An
    /// image the sky does not name, or one never given, is bound as plain white and
    /// the shader is told to leave it out. `turn` is that from the world to them.
    pub(super) fn bind_sky(&mut self, names: &[Option<Rc<str>>], turn: &[[f32; 3]; 3]) {
        let held = self.sky_group.take();
        if matches!(&held, Some((bound, .., turned)) if bound == names && turned == turn) {
            self.sky_group = held;
            return;
        }
        let images = names.iter().map(|name| {
            let held = name.as_ref().and_then(|name| self.images.get(&**name));
            wgpu::BindingResource::TextureView(&held.unwrap_or(&self.white).view)
        });
        let sampler = wgpu::BindingResource::Sampler(&self.sky_sampler);
        let bound = images.chain([sampler]);
        let group = bind(&self.device, "sky", &self.sky_layout, bound);
        let small = |face: usize| {
            let name = names[face].as_ref()?;
            Some(&self.images.get(&**name)?.small)
        };
        // Lit as if every image showed by day; the time of day dims it later.
        let light = sky::sky_light(&[0, 1, 2, 3, 4, 5].map(small), [0.0; 3], turn);
        self.sky_group = Some((names.to_vec(), group, light, *turn));
    }
}

/// How many images the sky shader reads: six round the eye, the sun and the moon.
pub(super) const SKY_IMAGES: usize = 8;

/// The names of the sky's images in the order the shader binds them: +X, +Y, +Z, -X,
/// -Y, -Z, the sun, the moon.
pub(super) fn sky_names(sky: Option<&Sky>) -> Vec<Option<Rc<str>>> {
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

/// Puts an image on the device, with each smaller copy of itself, ready to bind.
pub(super) fn hold(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    image: &Image,
) -> Held {
    let mut levels = image.levels();
    for level in &mut levels {
        if let Some(bled) = level.bled() {
            *level = bled;
        }
    }
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let texture = texture_of_levels(device, queue, "image", format, &levels);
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
        group: bind_image(device, "image", layout, &view, sampler),
        view,
        small,
        texture,
    }
}
