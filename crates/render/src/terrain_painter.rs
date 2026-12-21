//! Draws voxel terrain on the device: its ground, its water and its shadow.
//!
//! Nothing is made until a frame first holds terrain, so a place without any costs
//! nothing. Each chunk's triangles are uploaded once, when the frame hands over a mesh
//! the painter has not seen, and only the chunks a view can see are drawn.

use std::collections::HashMap;
use std::rc::Rc;

use wgpu::util::DeviceExt;

use crate::math::Mat4;
use crate::terrain::{
    material_tints, seen, vertices, wave_image, Terrain, TerrainMesh, TerrainTriangles,
    TERRAIN_MATERIALS, TERRAIN_VERTEX_BYTES, WAVE_SIDE,
};
use crate::wgpu_renderer::Held;

/// The side of each material's image, in pixels. An image of another size is not
/// used, and its material is drawn in its own colour.
pub(crate) const IMAGE_SIDE: u32 = 512;
/// How many studs one tile of a material's image spans, along each axis.
pub(crate) const TILE_STUDS: f32 = 16.0;
/// How many floats the terrain shader is told: a colour for each material, then the
/// water, the waves and the tile.
pub(crate) const TERRAIN_FLOATS: usize = 4 * (TERRAIN_MATERIALS + 3);

/// Triangles on the device, and the box that holds them.
struct Part {
    buffer: wgpu::Buffer,
    corners: u32,
    low: [f32; 3],
    high: [f32; 3],
}

impl Part {
    fn new(device: &wgpu::Device, triangles: &TerrainTriangles) -> Option<Part> {
        let (low, high) = triangles.bounds()?;
        let bytes = vertices(triangles);
        Some(Part {
            buffer: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("terrain chunk"),
                contents: &bytes,
                usage: wgpu::BufferUsages::VERTEX,
            }),
            corners: (bytes.len() / TERRAIN_VERTEX_BYTES) as u32,
            low,
            high,
        })
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4) {
        if seen(view, self.low, self.high) {
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..self.corners, 0..1);
        }
    }
}

/// What is made once a frame first holds terrain.
struct Made {
    ground: wgpu::RenderPipeline,
    water: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    images: wgpu::Texture,
    group: wgpu::BindGroup,
    /// What the water's group of the scene's depth is made with.
    depth_layout: wgpu::BindGroupLayout,
}

/// What the painter is made with.
pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
    pub depth: wgpu::TextureFormat,
    pub samples: u32,
    pub globals: &'a wgpu::BindGroupLayout,
    pub shadow: &'a wgpu::BindGroupLayout,
    /// The sky's images, which the water mirrors.
    pub sky: &'a wgpu::BindGroupLayout,
    /// The depth of the picture, multisampled, which the water reads.
    pub depth_view: &'a wgpu::TextureView,
    pub sampler: &'a wgpu::Sampler,
    pub source: String,
    pub shadow_source: &'static str,
}

pub(crate) struct TerrainPainter {
    format: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    samples: u32,
    globals: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    sky_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    source: String,
    shadow_source: &'static str,
    made: Option<Made>,
    /// The picture's depth, and the water's group of it once made.
    depth_view: wgpu::TextureView,
    depth_group: Option<wgpu::BindGroup>,
    /// The mesh the chunks on the device were made from.
    mesh: Option<Rc<TerrainMesh>>,
    /// Each chunk's ground and water.
    chunks: Vec<(Option<Part>, Option<Part>)>,
    /// The image each layer of the material images holds.
    layers: Vec<Option<Rc<str>>>,
}

impl TerrainPainter {
    pub fn new(setup: Setup<'_>) -> Self {
        TerrainPainter {
            format: setup.format,
            depth: setup.depth,
            samples: setup.samples,
            globals: setup.globals.clone(),
            shadow_layout: setup.shadow.clone(),
            sky_layout: setup.sky.clone(),
            sampler: setup.sampler.clone(),
            source: setup.source,
            shadow_source: setup.shadow_source,
            made: None,
            depth_view: setup.depth_view.clone(),
            depth_group: None,
            mesh: None,
            chunks: Vec::new(),
            layers: vec![None; TERRAIN_MATERIALS],
        }
    }

    /// Whether there is ground to cast a shadow.
    pub fn has_ground(&self) -> bool {
        self.made.is_some() && self.chunks.iter().any(|(ground, _)| ground.is_some())
    }

    /// Whether there is water to draw.
    pub fn has_water(&self) -> bool {
        self.made.is_some() && self.chunks.iter().any(|(_, water)| water.is_some())
    }

    /// The picture's depth is now this, as after the window changed size.
    pub fn set_depth(&mut self, view: &wgpu::TextureView) {
        self.depth_view = view.clone();
        self.depth_group = None;
    }

    /// An image of this name was given again: a layer that holds it is read anew.
    pub fn forget(&mut self, name: &str) {
        for layer in &mut self.layers {
            if layer.as_deref() == Some(name) {
                *layer = None;
            }
        }
    }

    /// Readies a frame's terrain: the pipelines the first time, the chunks when the
    /// mesh is new, the images that have come, and what the shader is told. With no
    /// terrain, nothing is drawn.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        terrain: Option<&Terrain>,
        images: &HashMap<String, Held>,
        time: f64,
    ) {
        let Some(terrain) = terrain else {
            self.mesh = None;
            self.chunks.clear();
            return;
        };
        if self.made.is_none() {
            self.made = Some(self.make(device, queue));
        }
        let Some(made) = &self.made else {
            return;
        };
        if self.depth_group.is_none() {
            self.depth_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("water depth"),
                layout: &made.depth_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.depth_view),
                }],
            }));
        }
        if !matches!(&self.mesh, Some(mesh) if Rc::ptr_eq(mesh, &terrain.mesh)) {
            self.chunks = terrain
                .mesh
                .chunks
                .iter()
                .map(|chunk| {
                    (
                        Part::new(device, &chunk.solid),
                        Part::new(device, &chunk.water),
                    )
                })
                .collect();
            self.mesh = Some(Rc::clone(&terrain.mesh));
        }

        let mut has = [false; TERRAIN_MATERIALS];
        for (layer, (held_name, has)) in self.layers.iter_mut().zip(&mut has).enumerate() {
            let Some(material) = terrain.materials.get(layer) else {
                continue;
            };
            if held_name.as_deref() != Some(&*material.image) {
                let Some(held) = images.get(&*material.image) else {
                    continue;
                };
                if !copy_layer(encoder, &held.texture, &made.images, layer as u32) {
                    continue;
                }
                *held_name = Some(Rc::clone(&material.image));
            }
            *has = true;
        }

        let mut floats: Vec<f32> = material_tints(terrain, &has)
            .into_iter()
            .flatten()
            .collect();
        let water = &terrain.water;
        let linear = [water.color.r, water.color.g, water.color.b].map(crate::plan::srgb_to_linear);
        floats.extend(linear);
        floats.push(1.0 - water.transparency.clamp(0.0, 1.0));
        floats.extend([
            water.wave_size.clamp(0.0, 1.0),
            water.wave_speed.clamp(0.0, 100.0),
            time as f32,
            water.reflectance.clamp(0.0, 1.0),
        ]);
        floats.extend([TILE_STUDS, 0.0, 0.0, 0.0]);
        debug_assert_eq!(floats.len(), TERRAIN_FLOATS);
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(&made.uniform, 0, &bytes);
    }

    /// Draws the ground that `to_map` can see into a shadow map, whose pass has the
    /// map's group bound at 0.
    pub fn cast(&self, pass: &mut wgpu::RenderPass<'_>, to_map: &Mat4) {
        let Some(made) = &self.made else {
            return;
        };
        pass.set_pipeline(&made.shadow);
        for (ground, _) in &self.chunks {
            if let Some(ground) = ground {
                ground.draw(pass, to_map);
            }
        }
    }

    /// Draws the ground the camera can see. The pass has the globals bound at 0; this
    /// binds its own group at 1 and its own vertex buffer at 0.
    pub fn draw_ground(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4) {
        self.draw(pass, view, false);
    }

    /// Draws the water the camera can see, over what is drawn already. The pass has
    /// the globals bound at 0 and the sky's images at 2, and the picture's depth
    /// attached read only; this binds the terrain's group at 1 and the depth at 3.
    pub fn draw_water(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4) {
        self.draw(pass, view, true);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4, water: bool) {
        let Some(made) = &self.made else {
            return;
        };
        if self.chunks.is_empty() {
            return;
        }
        pass.set_pipeline(if water { &made.water } else { &made.ground });
        pass.set_bind_group(1, &made.group, &[]);
        if water {
            let Some(depth) = &self.depth_group else {
                return;
            };
            pass.set_bind_group(3, depth, &[]);
        }
        for (ground, wet) in &self.chunks {
            if let Some(part) = if water { wet } else { ground } {
                part.draw(pass, view);
            }
        }
    }

    fn make(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Made {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water depth"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            }],
        });
        let waves = wave_texture(device, queue);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrain"),
            size: TERRAIN_FLOATS as u64 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let images = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("terrain images"),
            size: wgpu::Extent3d {
                width: IMAGE_SIDE,
                height: IMAGE_SIDE,
                depth_or_array_layers: TERRAIN_MATERIALS as u32,
            },
            mip_level_count: mip_levels(IMAGE_SIDE),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrain"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&images.create_view(
                        &wgpu::TextureViewDescriptor {
                            label: Some("terrain images"),
                            dimension: Some(wgpu::TextureViewDimension::D2Array),
                            ..Default::default()
                        },
                    )),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &waves.create_view(&Default::default()),
                    ),
                },
            ],
        });

        let module = |label: &str, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let shader = module("terrain", &self.source);
        let shadow_shader = module("terrain shadow", self.shadow_source);
        const CORNER: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Uint8x4];
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: TERRAIN_VERTEX_BYTES as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &CORNER,
        })];
        let ground_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrain"),
            bind_group_layouts: &[Some(&self.globals), Some(&layout)],
            immediate_size: 0,
        });
        let water_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("water"),
            bind_group_layouts: &[
                Some(&self.globals),
                Some(&layout),
                Some(&self.sky_layout),
                Some(&depth_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = |label: &str, entry: &str, see_through: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(if see_through {
                    &water_layout
                } else {
                    &ground_layout
                }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: wgpu::PrimitiveState {
                    // Water is seen from below too.
                    cull_mode: (!see_through).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: self.depth,
                    depth_write_enabled: Some(!see_through),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: self.samples,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: see_through.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let ground = pipeline("terrain", "ground", false);
        let water = pipeline("water", "water", true);
        let shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain shadow"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("terrain shadow"),
                    bind_group_layouts: &[Some(&self.shadow_layout)],
                    immediate_size: 0,
                }),
            ),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                // The faces turned to the sun, as for blocks.
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        Made {
            ground,
            water,
            shadow,
            uniform,
            images,
            group,
            depth_layout,
        }
    }
}

/// The water's waves on the device, with each smaller copy, which evens them out far
/// off. Their slopes are numbers, not colours, so they are not decoded.
fn wave_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let mut levels = vec![wave_image()];
    while let Some(next) = levels.last().and_then(crate::Image::halved) {
        levels.push(next);
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("waves"),
        size: wgpu::Extent3d {
            width: WAVE_SIDE,
            height: WAVE_SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (level, pixels) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels.rgba(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pixels.width() * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: pixels.width(),
                height: pixels.height(),
                depth_or_array_layers: 1,
            },
        );
    }
    texture
}

/// How many smaller copies an image of this side has, itself included.
fn mip_levels(side: u32) -> u32 {
    32 - side.max(1).leading_zeros()
}

/// Copies an image, with its smaller copies, into one layer of the material images.
/// Says whether it could: only an image of the layer's size can be.
fn copy_layer(
    encoder: &mut wgpu::CommandEncoder,
    image: &wgpu::Texture,
    layers: &wgpu::Texture,
    layer: u32,
) -> bool {
    let levels = layers.mip_level_count();
    if image.width() != IMAGE_SIDE
        || image.height() != IMAGE_SIDE
        || image.mip_level_count() != levels
        || image.format() != layers.format()
    {
        return false;
    }
    for level in 0..levels {
        let side = (IMAGE_SIDE >> level).max(1);
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: image,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: layers,
                mip_level: level,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
    }
    true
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
