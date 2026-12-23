//! What every painter makes on the device alike: buffers, textures, bind groups and
//! their layouts, and passes over a picture. Pipelines are in
//! [`pipeline`](crate::device::pipeline).

use crate::Image;

/// Floats as the bytes the device takes.
pub(crate) fn bytes<'a>(floats: impl IntoIterator<Item = &'a f32>) -> Vec<u8> {
    floats
        .into_iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// A buffer of `size` bytes, all zero.
pub(crate) fn buffer_of(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}

/// A buffer of `size` bytes that a shader is told by.
pub(crate) fn uniform_buffer(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    let usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
    buffer_of(device, label, size as u64, usage)
}

/// A buffer of `size` bytes to write corners or instances into.
pub(crate) fn vertex_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
    buffer_of(device, label, size, usage)
}

/// The entry of a buffer that a shader is told by.
pub(crate) fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
    multisampled: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled,
        },
        count: None,
    }
}

const SMOOTH: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: true };

/// The entry of an image a pixel's shader reads smoothly.
pub(crate) fn image_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    let flat = wgpu::TextureViewDimension::D2;
    texture_entry(binding, wgpu::ShaderStages::FRAGMENT, SMOOTH, flat, false)
}

/// The entry of an array of images read smoothly.
pub(crate) fn images_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    let array = wgpu::TextureViewDimension::D2Array;
    texture_entry(binding, visibility, SMOOTH, array, false)
}

/// The entry of a picture whose samples a pixel's shader reads one by one.
pub(crate) fn samples_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    let flat = wgpu::TextureViewDimension::D2;
    texture_entry(
        binding,
        wgpu::ShaderStages::FRAGMENT,
        sample_type,
        flat,
        true,
    )
}

/// The entry of what a pixel's shader reads images with.
pub(crate) fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// The entry of an array of shadow maps.
pub(crate) fn shadow_maps_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    texture_entry(
        binding,
        // Grass is lit, and shaded, at its corners.
        wgpu::ShaderStages::VERTEX_FRAGMENT,
        wgpu::TextureSampleType::Depth,
        wgpu::TextureViewDimension::D2Array,
        false,
    )
}

/// The layout of a bind group.
pub(crate) fn group_layout(
    device: &wgpu::Device,
    label: &str,
    entries: &[wgpu::BindGroupLayoutEntry],
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries,
    })
}

/// The layout of a pipeline whose bind groups are laid out so, from 0 up.
pub(crate) fn pipeline_layout(
    device: &wgpu::Device,
    label: &str,
    groups: &[&wgpu::BindGroupLayout],
) -> wgpu::PipelineLayout {
    let groups: Vec<_> = groups.iter().copied().map(Some).collect();
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &groups,
        immediate_size: 0,
    })
}

/// What a bind group holds, bound one after another from `first` up.
pub(crate) fn bind_from<'a>(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    first: u32,
    resources: impl IntoIterator<Item = wgpu::BindingResource<'a>>,
) -> wgpu::BindGroup {
    let entries: Vec<_> = (first..)
        .zip(resources)
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &entries,
    })
}

/// What a bind group holds, bound one after another from 0 up.
pub(crate) fn bind<'a>(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    resources: impl IntoIterator<Item = wgpu::BindingResource<'a>>,
) -> wgpu::BindGroup {
    bind_from(device, label, layout, 0, resources)
}

/// The whole of a buffer bound at 0.
pub(crate) fn bind_whole(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    bind(device, label, layout, [buffer.as_entire_binding()])
}

/// An image and what reads it, ready to bind.
pub(crate) fn bind_image(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let resources = [
        wgpu::BindingResource::TextureView(view),
        wgpu::BindingResource::Sampler(sampler),
    ];
    bind(device, label, layout, resources)
}

/// A texture of one level and one sample a pixel.
pub(crate) fn texture_of(
    device: &wgpu::Device,
    label: &str,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    layers_of(device, label, [width, height, 1], 1, format, usage)
}

/// A texture of so many `layers`, each with `levels` copies ever smaller, of one sample
/// a pixel.
pub(crate) fn layers_of(
    device: &wgpu::Device,
    label: &str,
    [width, height, layers]: [u32; 3],
    levels: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// All of a texture's layers at once.
pub(crate) fn layers_view(texture: &wgpu::Texture, label: &str) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(label),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// A texture that holds an image, the first of `levels`, and its smaller copies, to be
/// read by shaders and copied from.
pub(crate) fn texture_of_levels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    format: wgpu::TextureFormat,
    levels: &[Image],
) -> wgpu::Texture {
    let (width, height) = levels
        .first()
        .map_or((1, 1), |image| (image.width(), image.height()));
    let usage = wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::COPY_DST
        | wgpu::TextureUsages::COPY_SRC;
    let count = levels.len() as u32;
    let texture = layers_of(device, label, [width, height, 1], count, format, usage);
    write_levels(queue, &texture, 0, levels);
    texture
}

/// Writes an image and its smaller copies into the levels of a texture's layer.
pub(crate) fn write_levels(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    layer: u32,
    levels: &[Image],
) {
    for (level, pixels) in levels.iter().enumerate() {
        let size = [pixels.width(), pixels.height()];
        let at = [0, 0, layer];
        write_patch(queue, texture, level as u32, at, size, pixels.rgba());
    }
}

/// Writes pixels, rows from the top with nothing between them, into a level of a
/// texture: `size` of them from `at`, which is across, down and a layer.
pub(crate) fn write_patch(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    level: u32,
    [x, y, z]: [u32; 3],
    [width, height]: [u32; 2],
    pixels: &[u8],
) {
    let each = texture.format().block_copy_size(None).unwrap_or(4);
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: level,
            origin: wgpu::Origin3d { x, y, z },
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * each),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// A pass that draws over a picture of one sample a pixel and keeps what it draws.
pub(crate) fn picture_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        timestamp_writes,
        ..Default::default()
    })
}
