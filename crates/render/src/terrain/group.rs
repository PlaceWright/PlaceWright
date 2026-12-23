//! What terrain's shader reads, bound together: what it is told, the material images
//! and their maps, and the water's ripples.

use crate::device::make::{
    bind, group_layout, images_entry, layers_of, layers_view, sampler_entry, uniform_entry,
    write_levels,
};
use crate::terrain::layers::mip_levels;
use crate::terrain::material::{MATERIAL_ARRAYS, TERRAIN_MATERIALS};
use crate::terrain::water::{ripple_images, RIPPLE_LAYERS, RIPPLE_SIDE};
use crate::Image;

/// How many floats the terrain shader is told: vectors for each material, then the
/// water, the waves and the grass.
pub(crate) const TERRAIN_FLOATS: usize = 4 * (MATERIAL_ARRAYS * TERRAIN_MATERIALS + 4);

/// What is made once a frame first holds terrain.
pub(super) struct Made {
    pub(super) uniform: wgpu::Buffer,
    /// The material images, a layer for each image some material is drawn with.
    pub(super) images: wgpu::Texture,
    /// The maps of the material images, a layer for each, read as numbers.
    pub(super) maps: wgpu::Texture,
    pub(super) waves: wgpu::Texture,
    /// The group of what the shader reads, made again when `images` or `maps` grows.
    pub(super) group: wgpu::BindGroup,
}

/// The layout of the group of what the terrain's shader reads.
pub(super) fn terrain_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    // Grass is coloured at its corners.
    let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
    let entries = [
        uniform_entry(0, both),
        images_entry(1, both),
        wgpu::BindGroupLayoutEntry {
            visibility: both,
            ..sampler_entry(2)
        },
        images_entry(3, wgpu::ShaderStages::FRAGMENT),
        images_entry(4, wgpu::ShaderStages::FRAGMENT),
    ];
    group_layout(device, "terrain", &entries)
}

/// The water's ripples on the device, with each smaller copy, which evens them out far
/// off. Their slopes are numbers, not colours, so they are not decoded, nor weighted by
/// the fourth as a colour by its alpha.
pub(super) fn ripple_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let size = [RIPPLE_SIDE, RIPPLE_SIDE, RIPPLE_LAYERS];
    let levels = mip_levels(RIPPLE_SIDE);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    let texture = layers_of(device, "ripples", size, levels, format, usage);
    for (layer, image) in ripple_images().into_iter().enumerate() {
        let mut levels = vec![image];
        while levels.len() < mip_levels(RIPPLE_SIDE) as usize {
            let last = &levels[levels.len() - 1];
            let side = last.width() / 2;
            let next = Image::from_fn(side, side, |x, y| {
                let (x, y) = (x * 2, y * 2);
                let four = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
                let four = four.map(|(x, y)| last.pixel(x, y));
                [0, 1, 2, 3].map(|c| {
                    let sum: u32 = four.iter().map(|p| u32::from(p[c])).sum();
                    ((sum + 2) / 4) as u8
                })
            });
            levels.push(next);
        }
        write_levels(queue, &texture, layer as u32, &levels);
    }
    texture
}

/// The terrain's group: what the shader is told, the material images, their sampler,
/// the waves and the maps.
pub(super) fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    images: &wgpu::Texture,
    maps: &wgpu::Texture,
    sampler: &wgpu::Sampler,
    waves: &wgpu::Texture,
) -> wgpu::BindGroup {
    let resources = [
        uniform.as_entire_binding(),
        wgpu::BindingResource::TextureView(&layers_view(images, "terrain images")),
        wgpu::BindingResource::Sampler(sampler),
        wgpu::BindingResource::TextureView(&layers_view(waves, "ripples")),
        wgpu::BindingResource::TextureView(&layers_view(maps, "terrain maps")),
    ];
    bind(device, "terrain", layout, resources)
}
