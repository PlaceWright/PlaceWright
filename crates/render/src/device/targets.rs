//! What a frame is drawn into before it is shown.

use crate::device::make::bind_image;
use crate::device::wgpu_renderer::WgpuRenderer;

pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// How many samples each pixel of the picture has, to smooth the edges of blocks.
pub(crate) const SAMPLES: u32 = 4;

/// What a frame is drawn into before it is brought down to one sample a pixel.
pub(super) struct Targets {
    pub(super) color: wgpu::TextureView,
    /// The same, viewed as an interface over the picture is mixed: for the highlights.
    pub(super) flat: wgpu::TextureView,
    pub(super) depth: wgpu::TextureView,
    /// What is solid, one sample a pixel, which the water mirrors and is seen through.
    pub(super) solid: wgpu::TextureView,
    /// The share of the picture's width and height they are drawn at.
    pub(super) resolution: f32,
    /// Where it is less than all, the picture as drawn, one sample a pixel, and that
    /// ready to bind, as the numbers it is stored as, to be stretched over what is shown.
    pub(super) small: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl WgpuRenderer {
    /// Makes what a frame is drawn into anew, at the size the picture is drawn at.
    pub(super) fn remake_targets(&mut self, resolution: f32) {
        self.targets = targets(&self.device, &self.config, self.flat, resolution);
        self.highlights.forget_targets();
        if resolution < 1.0 {
            let picture = target(
                &self.device,
                &self.config,
                resolution,
                ("small", self.config.format, 1),
                wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let view = picture.texture().create_view(&wgpu::TextureViewDescriptor {
                label: Some("flat small"),
                format: Some(self.flat),
                ..Default::default()
            });
            // Read as the sky's images are, so an edge does not take in the far one.
            let group = bind_image(
                &self.device,
                "image",
                &self.image_layout,
                &view,
                &self.sky_sampler,
            );
            self.targets.small = Some((picture, group));
        }
        self.terrain
            .set_depth(&self.targets.depth, &self.targets.solid);
        self.post.forget();
    }

    /// A texture of the picture's size and format, to draw a frame into and read back.
    pub(super) fn picture_texture(&self) -> wgpu::Texture {
        self.shown_texture([self.config.width, self.config.height])
    }

    /// A texture of the picture's format and this size, to draw into and read back, or show
    /// in another.
    pub(super) fn shown_texture(&self, [width, height]: [u32; 2]) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("capture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &self.config.view_formats,
            texture_binding_view_dimension: None,
        })
    }
}

/// Whether the surface encodes what is written to it as sRGB.
pub(crate) fn is_srgb(format: wgpu::TextureFormat) -> bool {
    format.remove_srgb_suffix() != format
}

/// How many pixels are drawn along a side of the picture this long, at this
/// resolution.
pub(super) fn drawn_side(shown: u32, resolution: f32) -> u32 {
    ((shown as f32 * resolution).round() as u32).max(1)
}

/// One image a frame is drawn into: its label, format and samples a pixel, at the
/// picture's size times `resolution`, to be used as `usage` says too.
fn target(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    resolution: f32,
    (label, format, sample_count): (&str, wgpu::TextureFormat, u32),
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    let drawn = |shown: u32| drawn_side(shown, resolution);
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: drawn(config.width),
                height: drawn(config.height),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
            // The picture is drawn into, and read, as plain numbers too.
            view_formats: match format == config.format {
                true => &config.view_formats,
                false => &[],
            },
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

pub(super) fn targets(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    flat: wgpu::TextureFormat,
    resolution: f32,
) -> Targets {
    let read = wgpu::TextureUsages::TEXTURE_BINDING;
    let make = |what, usage| target(device, config, resolution, what, usage);
    let color = make(
        ("picture", config.format, SAMPLES),
        wgpu::TextureUsages::empty(),
    );
    Targets {
        flat: color.texture().create_view(&wgpu::TextureViewDescriptor {
            label: Some("flat picture"),
            format: Some(flat),
            ..Default::default()
        }),
        color,
        // The water reads it.
        depth: make(("depth", DEPTH_FORMAT, SAMPLES), read),
        solid: make(("solid", config.format, 1), read),
        resolution,
        small: None,
    }
}
