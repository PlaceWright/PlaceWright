//! The overlay: flat shapes drawn over the finished picture, in its pixels, such as a
//! loading screen's words and buttons. Whoever lays the shapes out hands them over as
//! meshes of triangles; the renderer knows nothing of text or buttons.

use std::collections::HashMap;

use crate::device::faults::{shader, Faults};
use crate::device::make::{
    bind_image, bind_whole, bytes, image_entry, picture_pass, sampler_entry, texture_of,
    uniform_buffer, uniform_entry,
};
use crate::Image;

/// What is drawn over every frame until it is replaced. The default draws nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// Drawn in order, each over the last.
    pub meshes: Vec<OverlayMesh>,
}

/// Triangles that read one overlay image.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayMesh {
    /// The overlay image its corners read, as given to
    /// [`set_overlay_image`](crate::Renderer::set_overlay_image). A mesh naming an image
    /// never given is not drawn.
    pub image: u64,
    /// What it may cover: left, top, right and bottom edges in pixels.
    pub clip: [f32; 4],
    pub vertices: Vec<OverlayVertex>,
    /// Three for each triangle.
    pub indices: Vec<u32>,
}

/// One corner of an overlay triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayVertex {
    /// In pixels from the picture's top left.
    pub position: [f32; 2],
    /// Where on its image, from 0 to 1 across and down.
    pub uv: [f32; 2],
    /// sRGB, alpha premultiplied; the image's colour is multiplied by it.
    pub colour: [u8; 4],
}

/// The bytes of one vertex on the device: position, uv, colour.
const VERTEX_BYTES: u64 = 20;

/// An overlay image on the device.
struct Held {
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
}

/// Draws the overlay with `wgpu`, in a pass of its own over the finished picture.
pub(crate) struct OverlayPainter {
    pipeline: wgpu::RenderPipeline,
    screen: wgpu::Buffer,
    screen_group: wgpu::BindGroup,
    image_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    images: HashMap<u64, Held>,
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    overlay: Overlay,
}

pub(crate) const SOURCE: &str = include_str!("overlay.wgsl");

impl OverlayPainter {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        faults: &Faults,
    ) -> OverlayPainter {
        let screen = uniform_buffer(device, "overlay screen", 16);
        let screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay screen"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let screen_group = bind_whole(device, "overlay screen", &screen_layout, &screen);
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay image"),
            entries: &[image_entry(0), sampler_entry(1)],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("overlay"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = shader(device, "overlay", SOURCE, faults);
        const VERTEX: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("overlay"),
                    bind_group_layouts: &[Some(&screen_layout), Some(&image_layout)],
                    immediate_size: 0,
                }),
            ),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: VERTEX_BYTES,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &VERTEX,
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        OverlayPainter {
            pipeline,
            screen,
            screen_group,
            image_layout,
            sampler,
            images: HashMap::new(),
            vertices: None,
            indices: None,
            overlay: Overlay::default(),
        }
    }

    /// Holds `image` as overlay image `id`: the whole of it, or with `at`, a patch
    /// of it whose top left is there.
    pub(crate) fn set_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: u64,
        at: Option<[u32; 2]>,
        image: &Image,
    ) {
        if at.is_none() {
            let texture = texture_of(
                device,
                "overlay image",
                [image.width(), image.height()],
                // sRGB as it is: the shader multiplies colours as they are given.
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            );
            let view = texture.create_view(&Default::default());
            let (layout, sampler) = (&self.image_layout, &self.sampler);
            let group = bind_image(device, "overlay image", layout, &view, sampler);
            self.images.insert(id, Held { texture, group });
        }
        let Some(held) = self.images.get(&id) else {
            return;
        };
        let at = at.unwrap_or([0, 0]);
        let size = held.texture.size();
        // A patch that does not fit the image it patches is left out.
        if at[0] + image.width() > size.width || at[1] + image.height() > size.height {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &held.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: at[0],
                    y: at[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            image.rgba(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width() * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: image.width(),
                height: image.height(),
                depth_or_array_layers: 1,
            },
        );
    }

    pub(crate) fn set(&mut self, overlay: Overlay) {
        self.overlay = overlay;
    }

    /// Draws the overlay over `target`, a picture of `size` pixels; `encodes` says
    /// whether the target encodes sRGB itself.
    pub(crate) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: [u32; 2],
        encodes: bool,
    ) {
        if self.overlay.meshes.is_empty() {
            return;
        }
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        // Each mesh's first index, its count, and where its vertices start.
        let mut draws = Vec::new();
        for mesh in &self.overlay.meshes {
            if !self.images.contains_key(&mesh.image) || mesh.indices.is_empty() {
                continue;
            }
            let base = (vertices.len() as u64 / VERTEX_BYTES) as i32;
            for vertex in &mesh.vertices {
                for value in vertex.position.iter().chain(&vertex.uv) {
                    vertices.extend(value.to_le_bytes());
                }
                vertices.extend(vertex.colour);
            }
            let first = (indices.len() / 4) as u32;
            for index in &mesh.indices {
                indices.extend(index.to_le_bytes());
            }
            draws.push((mesh, first..first + mesh.indices.len() as u32, base));
        }
        if draws.is_empty() {
            return;
        }
        let room = |buffer: &Option<wgpu::Buffer>, bytes: usize| {
            buffer
                .as_ref()
                .is_some_and(|buffer| buffer.size() >= bytes as u64)
        };
        let buffer = |label: &str, usage: wgpu::BufferUsages, bytes: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes as u64).next_power_of_two(),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        if !room(&self.vertices, vertices.len()) {
            self.vertices = Some(buffer(
                "overlay vertices",
                wgpu::BufferUsages::VERTEX,
                vertices.len(),
            ));
        }
        // Copies are made in whole multiples of four bytes; indices always are.
        if !room(&self.indices, indices.len()) {
            self.indices = Some(buffer(
                "overlay indices",
                wgpu::BufferUsages::INDEX,
                indices.len(),
            ));
        }
        let (Some(vertex_buffer), Some(index_buffer)) = (&self.vertices, &self.indices) else {
            return;
        };
        while vertices.len() % 4 != 0 {
            vertices.push(0);
        }
        queue.write_buffer(vertex_buffer, 0, &vertices);
        queue.write_buffer(index_buffer, 0, &indices);
        let screen = bytes(&[
            size[0] as f32,
            size[1] as f32,
            if encodes { 1.0 } else { 0.0 },
            0.0,
        ]);
        queue.write_buffer(&self.screen, 0, &screen);

        let mut pass = picture_pass(encoder, "overlay", target, wgpu::LoadOp::Load, None);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.screen_group, &[]);
        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
        pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        for (mesh, range, base) in draws {
            let Some((x, y, width, height)) = scissor(mesh.clip, size) else {
                continue;
            };
            pass.set_scissor_rect(x, y, width, height);
            pass.set_bind_group(1, &self.images[&mesh.image].group, &[]);
            pass.draw_indexed(range, base, 0..1);
        }
    }
}

/// The whole pixels of a clip that lie in a picture of `size`: left, top, width and
/// height. `None` if none do.
fn scissor(clip: [f32; 4], size: [u32; 2]) -> Option<(u32, u32, u32, u32)> {
    let edge = |value: f32, most: u32| (value.max(0.0) as u32).min(most);
    let left = edge(clip[0].floor(), size[0]);
    let top = edge(clip[1].floor(), size[1]);
    let right = edge(clip[2].ceil(), size[0]);
    let bottom = edge(clip[3].ceil(), size[1]);
    (right > left && bottom > top).then(|| (left, top, right - left, bottom - top))
}

#[cfg(test)]
mod tests {
    use super::scissor;

    #[test]
    fn a_clip_is_cut_to_the_picture() {
        assert_eq!(
            scissor([-5.0, 2.5, 50.2, 300.0], [40, 100]),
            Some((0, 2, 40, 98))
        );
        assert_eq!(scissor([10.0, 10.0, 10.0, 20.0], [40, 100]), None);
        assert_eq!(scissor([50.0, 0.0, 60.0, 20.0], [40, 100]), None);
    }
}
