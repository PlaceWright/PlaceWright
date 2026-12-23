//! The arrays of images terrain's materials are drawn with: what each layer holds, and
//! putting images into them.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::device::images::Held;
use crate::device::make::{layers_of, texture_of_levels};
use crate::Image;

/// The side of each layer of the material images, in pixels. An image of another size
/// is drawn at this size first.
pub(crate) const IMAGE_SIDE: u32 = 512;

/// How many layers the material images have at first: room for the defaults and a
/// few more. They double as more are wanted, up to what the device allows.
pub(super) const FIRST_LAYERS: u32 = 32;

/// The side of each layer of the maps, normal and roughness, in pixels: they show
/// less than the colour, so half its size does.
pub(crate) const MAP_SIDE: u32 = 256;

/// How many layers the maps have at first: two for each default and a few more.
pub(super) const FIRST_MAP_LAYERS: u32 = 48;

/// What the layers of an array of images hold, which materials read by layer, and the
/// images of another size drawn at a layer's size to be copied in.
pub(super) struct Stack {
    side: u32,
    /// What the array is made in. An image is copied in as its bytes are, so one in
    /// sRGB goes into an array of numbers as it is.
    format: wgpu::TextureFormat,
    label: &'static str,
    /// The image each layer holds.
    pub(super) layers: Vec<Option<Rc<str>>>,
    /// Images of another size than a layer, drawn at a layer's size, by name.
    resized: HashMap<String, wgpu::Texture>,
    /// Every image a material has been drawn with, so one that comes later at another
    /// size is drawn at a layer's size as it comes.
    pub(super) named: HashSet<Rc<str>>,
}

impl Stack {
    pub(super) fn new(
        side: u32,
        format: wgpu::TextureFormat,
        label: &'static str,
        layers: u32,
    ) -> Stack {
        Stack {
            side,
            format,
            label,
            layers: vec![None; layers as usize],
            resized: HashMap::new(),
            named: HashSet::new(),
        }
    }

    /// The array on the device, with room for `layers` images and their smaller copies.
    pub(super) fn texture(&self, device: &wgpu::Device, layers: u32) -> wgpu::Texture {
        let size = [self.side, self.side, layers];
        let usage = wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC;
        let levels = mip_levels(self.side);
        layers_of(device, self.label, size, levels, self.format, usage)
    }

    /// Whether an image can be copied into a layer as it is: a layer's size, with each
    /// smaller copy, and its bytes laid out as a layer's.
    fn fits(&self, image: &wgpu::Texture) -> bool {
        image.width() == self.side
            && image.height() == self.side
            && image.mip_level_count() == mip_levels(self.side)
            && image.format().remove_srgb_suffix() == self.format.remove_srgb_suffix()
    }

    /// An image of this name was given, perhaps again: a layer that holds it is read
    /// anew. One of another size than a layer, that a material is drawn with, is drawn
    /// at a layer's size to be read from.
    pub(super) fn offer(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        image: &Image,
    ) {
        for layer in &mut self.layers {
            if layer.as_deref() == Some(name) {
                *layer = None;
            }
        }
        self.resized.remove(name);
        let sized = image.width() == self.side && image.height() == self.side;
        if !sized && self.named.contains(name) {
            let mut source = image.clone();
            // Halved first, so every pixel counts, then drawn at the layer's size.
            while source.width() >= 2 * self.side && source.height() >= 2 * self.side {
                match source.halved() {
                    Some(half) => source = half,
                    None => break,
                }
            }
            let resized = source.resized(self.side, self.side);
            let texture = layer_texture(device, queue, &resized, self.format);
            self.resized.insert(name.to_owned(), texture);
        }
    }

    /// Puts the images wanted into layers, those that have come: a layer that holds
    /// one already keeps it, and one no longer wanted is free for another. Grows the
    /// array when there are too few layers, saying so. Gives each image's layer.
    pub(super) fn place(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &mut wgpu::Texture,
        wanted: &[Rc<str>],
        images: &HashMap<String, Held>,
    ) -> (HashMap<Rc<str>, u32>, bool) {
        let mut at: HashMap<Rc<str>, u32> = HashMap::new();
        let mut grown = false;
        for (layer, held) in self.layers.iter_mut().enumerate() {
            match held {
                Some(name) if wanted.contains(name) => {
                    at.insert(Rc::clone(name), layer as u32);
                }
                _ => *held = None,
            }
        }
        for name in wanted {
            if at.contains_key(name) {
                continue;
            }
            let source = match self.resized.get(&**name) {
                Some(texture) => texture,
                None => match images.get(&**name) {
                    Some(held) => &held.texture,
                    None => continue,
                },
            };
            if !self.fits(source) {
                continue;
            }
            let free = match self.layers.iter().position(Option::is_none) {
                Some(free) => free,
                None => {
                    if !self.grow(device, encoder, texture) {
                        break;
                    }
                    grown = true;
                    self.layers.iter().position(Option::is_none).unwrap_or(0)
                }
            };
            let source = match self.resized.get(&**name) {
                Some(texture) => texture,
                None => &images[&**name].texture,
            };
            copy_layers(encoder, source, texture, free as u32);
            self.layers[free] = Some(Rc::clone(name));
            at.insert(Rc::clone(name), free as u32);
        }
        (at, grown)
    }

    /// Doubles the layers, keeping what they hold, unless the device allows no more.
    /// Says whether it did.
    fn grow(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &mut wgpu::Texture,
    ) -> bool {
        let now = self.layers.len() as u32;
        let most = device.limits().max_texture_array_layers;
        let next = (now * 2).min(most);
        if next <= now {
            return false;
        }
        let grown = self.texture(device, next);
        copy_layers(encoder, texture, &grown, 0);
        *texture = grown;
        self.layers.resize(next as usize, None);
        true
    }
}

/// An image on the device as a layer is copied from: a layer's size, with each
/// smaller copy.
fn layer_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &Image,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    texture_of_levels(device, queue, "terrain image", format, &image.levels())
}

/// How many smaller copies an image of this side has, itself included.
pub(super) fn mip_levels(side: u32) -> u32 {
    32 - side.max(1).leading_zeros()
}

/// Copies all of `from`'s layers, with their smaller copies, into those of `to` from
/// `first` on. The two are alike in size, levels and how their bytes are laid out.
fn copy_layers(
    encoder: &mut wgpu::CommandEncoder,
    from: &wgpu::Texture,
    to: &wgpu::Texture,
    first: u32,
) {
    let part = |texture, mip_level, z| wgpu::TexelCopyTextureInfo {
        texture,
        mip_level,
        origin: wgpu::Origin3d { x: 0, y: 0, z },
        aspect: wgpu::TextureAspect::All,
    };
    for level in 0..to.mip_level_count() {
        let size = wgpu::Extent3d {
            width: (from.width() >> level).max(1),
            height: (from.height() >> level).max(1),
            depth_or_array_layers: from.depth_or_array_layers(),
        };
        encoder.copy_texture_to_texture(part(from, level, 0), part(to, level, first), size);
    }
}

#[cfg(test)]
mod tests {
    use super::mip_levels;

    #[test]
    fn an_image_has_a_copy_for_each_halving() {
        assert_eq!(mip_levels(512), 10);
        assert_eq!(mip_levels(1), 1);
    }
}
