//! Draws voxel terrain on the device: its ground, its water and its shadow.
//!
//! Nothing is made until a frame first holds terrain, so a place without any costs
//! nothing. Each chunk's triangles are uploaded into a buffer of its own, again only
//! when the mesh says the chunk changed, and only the chunks a view can see are drawn.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::grass::{
    blades, box_distance, grass_floats, Cell, Lawn, Sown, BLADE_BYTES, BLADE_STUDS,
};
use crate::math::Mat4;
use crate::terrain::{
    material_floats, vertices_into, wave_image, Sides, Terrain, TerrainChunk, TerrainMesh,
    TerrainTriangles, TERRAIN_MATERIALS, TERRAIN_VERTEX_BYTES, WAVE_SIDE,
};
use crate::wgpu_renderer::Held;
use crate::Image;

/// The side of each layer of the material images, in pixels. An image of another size
/// is drawn at this size first.
pub(crate) const IMAGE_SIDE: u32 = 512;
/// How many layers the material images have at first: room for the defaults and a
/// few more. They double as more are wanted, up to what the device allows.
const FIRST_LAYERS: u32 = 32;
/// How many floats the terrain shader is told: four vectors for each material, then
/// the water, the waves and the grass.
pub(crate) const TERRAIN_FLOATS: usize = 4 * (4 * TERRAIN_MATERIALS + 3);

/// The smallest buffer a chunk's triangles are put in, in bytes. A buffer is made a
/// power of two in size, so a chunk that grows a little after an edit still fits.
const SMALLEST_BUFFER: u64 = 4096;
/// How many buffers of chunks taken out are kept to use again.
const SPARE_BUFFERS: usize = 64;

/// Triangles on the device, and the box that holds them.
struct Part {
    buffer: wgpu::Buffer,
    corners: u32,
    low: [f32; 3],
    high: [f32; 3],
}

impl Part {
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, sides: &Sides) {
        if sides.hold(self.low, self.high) {
            let bytes = u64::from(self.corners) * TERRAIN_VERTEX_BYTES as u64;
            pass.set_vertex_buffer(0, self.buffer.slice(..bytes));
            pass.draw(0..self.corners, 0..1);
        }
    }
}

/// One chunk on the device: the chunk it was made from, its ground and its water.
struct Slot {
    from: Rc<TerrainChunk>,
    ground: Option<Part>,
    water: Option<Part>,
}

/// Buffers for chunks' triangles, used again as chunks change.
#[derive(Default)]
struct Buffers {
    spare: Vec<wgpu::Buffer>,
    /// The corners of the chunk being uploaded, as the device takes them.
    bytes: Vec<u8>,
}

impl Buffers {
    /// Puts triangles on the device, in `old`'s buffer if they fit it well, else in a
    /// spare one or a new one. `None` for no triangles.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        triangles: &TerrainTriangles,
        at: [i32; 3],
        level: u8,
        old: Option<Part>,
    ) -> Option<Part> {
        let old = old.map(|part| part.buffer);
        let Some((low, high)) = triangles.bounds() else {
            self.retire(old);
            return None;
        };
        vertices_into(triangles, at, level, &mut self.bytes);
        let size = self.bytes.len() as u64;
        // A buffer fits if it holds the triangles and is no more than four times the
        // size they would get now.
        let wanted = size.next_power_of_two().max(SMALLEST_BUFFER);
        let fits = |buffer: &wgpu::Buffer| buffer.size() >= size && buffer.size() <= 4 * wanted;
        let buffer = match old {
            Some(buffer) if fits(&buffer) => buffer,
            other => {
                self.retire(other);
                let best = self
                    .spare
                    .iter()
                    .enumerate()
                    .filter(|(_, buffer)| fits(buffer))
                    .min_by_key(|(_, buffer)| buffer.size())
                    .map(|(i, _)| i);
                match best {
                    Some(i) => self.spare.swap_remove(i),
                    None => device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("terrain chunk"),
                        size: wanted,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                }
            }
        };
        queue.write_buffer(&buffer, 0, &self.bytes);
        Some(Part {
            buffer,
            corners: (size / TERRAIN_VERTEX_BYTES as u64) as u32,
            low,
            high,
        })
    }

    /// Keeps a buffer no longer used, for another chunk, while there is room.
    fn retire(&mut self, buffer: Option<wgpu::Buffer>) {
        if let Some(buffer) = buffer {
            if self.spare.len() < SPARE_BUFFERS {
                self.spare.push(buffer);
            }
        }
    }
}

/// One chunk's blades of grass on the device, in cells, each ranked, and the box
/// round them.
struct Blades {
    buffer: wgpu::Buffer,
    /// What was sown, without its bytes, which are on the device.
    sown: Sown,
    low: [f32; 3],
    high: [f32; 3],
}

/// What is made once a frame first holds terrain.
struct Made {
    ground: wgpu::RenderPipeline,
    grass: wgpu::RenderPipeline,
    water: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    /// The material images, a layer for each image some material is drawn with.
    images: wgpu::Texture,
    waves: wgpu::Texture,
    /// What `group` is made with, and the group, made again when `images` grows.
    layout: wgpu::BindGroupLayout,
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
    /// The mesh the chunks on the device follow: its number, and its revision they
    /// were last brought up to.
    seen: Option<(u64, u64)>,
    /// Each chunk's ground and water, by its place among chunks.
    chunks: BTreeMap<[i32; 3], Slot>,
    /// How many chunks have ground, and how many water.
    grounds: usize,
    waters: usize,
    buffers: Buffers,
    /// The image each layer of the material images holds.
    layers: Vec<Option<Rc<str>>>,
    /// Images of another size than a layer, drawn at a layer's size, by name.
    resized: HashMap<String, wgpu::Texture>,
    /// The blades of grass of the chunks near the camera, while the terrain has any.
    lawn: Lawn<Blades>,
    /// Whether the frame being drawn has grass.
    grass_on: bool,
    /// Every image a material has been drawn with, so one that comes later at another
    /// size is drawn at a layer's size as it comes.
    named: HashSet<Rc<str>>,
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
            seen: None,
            chunks: BTreeMap::new(),
            grounds: 0,
            waters: 0,
            buffers: Buffers::default(),
            layers: vec![None; FIRST_LAYERS as usize],
            resized: HashMap::new(),
            lawn: Lawn::default(),
            grass_on: false,
            named: HashSet::new(),
        }
    }

    /// Whether there is ground to cast a shadow.
    pub fn has_ground(&self) -> bool {
        self.made.is_some() && self.grounds > 0
    }

    /// Whether there is water to draw.
    pub fn has_water(&self) -> bool {
        self.made.is_some() && self.waters > 0
    }

    /// Brings the chunks on the device up to a mesh: only those it says changed since
    /// the revision last seen, or, for another mesh or one that no longer remembers
    /// that far back, each that differs.
    fn follow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &TerrainMesh) {
        let now = (mesh.id(), mesh.revision());
        let changed = match self.seen {
            Some(seen) if seen == now => return,
            Some((id, revision)) if id == mesh.id() => mesh
                .changed_since(revision)
                .map(|changed| changed.collect::<BTreeSet<_>>()),
            _ => None,
        };
        match changed {
            Some(changed) => {
                for at in changed {
                    self.update(device, queue, at, mesh.chunk(at));
                }
            }
            None => {
                let gone: Vec<_> = self
                    .chunks
                    .keys()
                    .filter(|at| mesh.chunk(**at).is_none())
                    .copied()
                    .collect();
                for at in gone {
                    self.update(device, queue, at, None);
                }
                for (at, chunk) in mesh.chunks() {
                    self.update(device, queue, at, Some(chunk));
                }
            }
        }
        self.seen = Some(now);
    }

    /// Makes the chunk at a place on the device anew from `chunk`, or takes it out,
    /// unless it was made from that same chunk.
    fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        at: [i32; 3],
        chunk: Option<&Rc<TerrainChunk>>,
    ) {
        if let (Some(slot), Some(chunk)) = (self.chunks.get(&at), chunk) {
            if Rc::ptr_eq(&slot.from, chunk) {
                return;
            }
        }
        let (ground, water) = match self.chunks.remove(&at) {
            Some(slot) => {
                self.grounds -= usize::from(slot.ground.is_some());
                self.waters -= usize::from(slot.water.is_some());
                (slot.ground, slot.water)
            }
            None => (None, None),
        };
        let Some(chunk) = chunk else {
            self.buffers.retire(ground.map(|part| part.buffer));
            self.buffers.retire(water.map(|part| part.buffer));
            return;
        };
        let slot = Slot {
            from: Rc::clone(chunk),
            ground: self
                .buffers
                .upload(device, queue, &chunk.solid, at, chunk.level, ground),
            water: self
                .buffers
                .upload(device, queue, &chunk.water, at, chunk.level, water),
        };
        self.grounds += usize::from(slot.ground.is_some());
        self.waters += usize::from(slot.water.is_some());
        self.chunks.insert(at, slot);
    }

    /// The picture's depth is now this, as after the window changed size.
    pub fn set_depth(&mut self, view: &wgpu::TextureView) {
        self.depth_view = view.clone();
        self.depth_group = None;
    }

    /// An image of this name was given, perhaps again: a layer that holds it is read
    /// anew. One of another size than a layer, that a material is drawn with, is drawn
    /// at a layer's size to be read from.
    pub fn offer(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, name: &str, image: &Image) {
        for layer in &mut self.layers {
            if layer.as_deref() == Some(name) {
                *layer = None;
            }
        }
        self.resized.remove(name);
        let sized = image.width() == IMAGE_SIDE && image.height() == IMAGE_SIDE;
        if !sized && self.named.contains(name) {
            let mut source = image.clone();
            // Halved first, so every pixel counts, then drawn at the layer's size.
            while source.width() >= 2 * IMAGE_SIDE && source.height() >= 2 * IMAGE_SIDE {
                match source.halved() {
                    Some(half) => source = half,
                    None => break,
                }
            }
            let resized = source.resized(IMAGE_SIDE, IMAGE_SIDE);
            self.resized
                .insert(name.to_owned(), layer_texture(device, queue, &resized));
        }
    }

    /// Readies the blades of grass of the chunks near `eye`, while the terrain has
    /// grass; with none, lets them go.
    pub fn follow_grass(
        &mut self,
        device: &wgpu::Device,
        terrain: Option<&Terrain>,
        eye: [f32; 3],
    ) {
        self.grass_on = terrain.is_some_and(|terrain| terrain.grass.is_some());
        match terrain {
            Some(terrain) if self.grass_on => {
                self.lawn.follow(&terrain.mesh, eye, |_, chunk, kept| {
                    plant(device, &chunk.solid, kept)
                })
            }
            _ => self.lawn.clear(),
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
            self.seen = None;
            self.chunks.clear();
            self.grounds = 0;
            self.waters = 0;
            self.buffers = Buffers::default();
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
        self.follow(device, queue, &terrain.mesh);
        let at = self.place_images(device, encoder, terrain, images);
        let Some(made) = &self.made else {
            return;
        };
        let mut floats = material_floats(terrain, &|name| at.get(name).copied());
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
        floats.extend(grass_floats(terrain.grass));
        debug_assert_eq!(floats.len(), TERRAIN_FLOATS);
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(&made.uniform, 0, &bytes);
    }

    /// Puts the images of the materials some ground is drawn with into layers of the
    /// material images, those that have come: a layer that holds one already keeps it,
    /// and one no longer wanted is free for another. Grows the layers when there are
    /// too few. Gives each image's layer.
    fn place_images(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        terrain: &Terrain,
        images: &HashMap<String, Held>,
    ) -> HashMap<Rc<str>, u32> {
        let used = terrain.mesh.used_materials();
        let mut wanted: Vec<Rc<str>> = Vec::new();
        for (material, used) in terrain.materials.iter().zip(used) {
            for name in material.images() {
                if !self.named.contains(name) {
                    self.named.insert(Rc::clone(name));
                }
                if used && !wanted.contains(name) {
                    wanted.push(Rc::clone(name));
                }
            }
        }
        let mut at: HashMap<Rc<str>, u32> = HashMap::new();
        for (layer, held) in self.layers.iter_mut().enumerate() {
            match held {
                Some(name) if wanted.contains(name) => {
                    at.insert(Rc::clone(name), layer as u32);
                }
                _ => *held = None,
            }
        }
        for name in wanted {
            if at.contains_key(&name) {
                continue;
            }
            let source = match self.resized.get(&*name) {
                Some(texture) => texture,
                None => match images.get(&*name) {
                    Some(held) => &held.texture,
                    None => continue,
                },
            };
            if !fits_layer(source) {
                continue;
            }
            let free = match self.layers.iter().position(Option::is_none) {
                Some(free) => free,
                None => {
                    if !self.grow(device, encoder) {
                        break;
                    }
                    self.layers.iter().position(Option::is_none).unwrap_or(0)
                }
            };
            let Some(made) = &self.made else {
                break;
            };
            let source = match self.resized.get(&*name) {
                Some(texture) => texture,
                None => &images[&*name].texture,
            };
            copy_layer(encoder, source, &made.images, free as u32);
            self.layers[free] = Some(Rc::clone(&name));
            at.insert(name, free as u32);
        }
        at
    }

    /// Doubles the layers of the material images, keeping what they hold, unless the
    /// device allows no more. Says whether it did.
    fn grow(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) -> bool {
        let Some(made) = &mut self.made else {
            return false;
        };
        let now = self.layers.len() as u32;
        let most = device.limits().max_texture_array_layers;
        let next = (now * 2).min(most);
        if next <= now {
            return false;
        }
        let images = material_images(device, next);
        for level in 0..images.mip_level_count() {
            let side = (IMAGE_SIDE >> level).max(1);
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &made.images,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &images,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: now,
                },
            );
        }
        made.group = group(
            device,
            &made.layout,
            &made.uniform,
            &images,
            &self.sampler,
            &made.waves,
        );
        made.images = images;
        self.layers.resize(next as usize, None);
        true
    }

    /// Draws the ground that `to_map` can see into a shadow map, whose pass has the
    /// map's group bound at 0.
    pub fn cast(&self, pass: &mut wgpu::RenderPass<'_>, to_map: &Mat4) {
        let Some(made) = &self.made else {
            return;
        };
        if self.grounds == 0 {
            return;
        }
        pass.set_pipeline(&made.shadow);
        let sides = Sides::new(to_map);
        for slot in self.chunks.values() {
            if let Some(ground) = &slot.ground {
                ground.draw(pass, &sides);
            }
        }
    }

    /// Draws the ground the camera can see. The pass has the globals bound at 0; this
    /// binds its own group at 1 and its own vertex buffer at 0.
    pub fn draw_ground(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4, eye: [f32; 3]) {
        self.draw(pass, view, false);
        self.draw_grass(pass, view, eye);
    }

    /// Draws the blades of grass of the chunks in view and in reach: for each cell of
    /// each chunk the share of its ranked blades whose reach is past the cell's
    /// distance.
    fn draw_grass(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4, eye: [f32; 3]) {
        let Some(made) = &self.made else {
            return;
        };
        if !self.grass_on {
            return;
        }
        let sides = Sides::new(view);
        let mut bound = false;
        for (_, blades) in self.lawn.made() {
            if !sides.hold(blades.low, blades.high) {
                continue;
            }
            for cell in &blades.sown.cells {
                let (low, high) = blade_box(cell);
                let count = blades.sown.drawn(cell, box_distance(low, high, eye));
                if count == 0 || !sides.hold(low, high) {
                    continue;
                }
                if !bound {
                    pass.set_pipeline(&made.grass);
                    pass.set_bind_group(1, &made.group, &[]);
                    bound = true;
                }
                // The cell's blades are bound from its first, so the draw starts at
                // instance 0, which every device takes.
                let from = u64::from(cell.first) * BLADE_BYTES as u64;
                pass.set_vertex_buffer(0, blades.buffer.slice(from..));
                pass.draw(0..BLADE_CORNERS, 0..count);
            }
        }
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
        if (if water { self.waters } else { self.grounds }) == 0 {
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
        let sides = Sides::new(view);
        for slot in self.chunks.values() {
            if let Some(part) = if water { &slot.water } else { &slot.ground } {
                part.draw(pass, &sides);
            }
        }
    }

    fn make(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Made {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
        let images = material_images(device, self.layers.len() as u32);
        let group = group(device, &layout, &uniform, &images, &self.sampler, &waves);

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
        const BLADE: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
        let grass = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grass"),
            layout: Some(&ground_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("grass_vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: BLADE_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &BLADE,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                // A blade is seen from both sides.
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth,
                depth_write_enabled: Some(true),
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
                entry_point: Some("grass"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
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
            grass,
            water,
            shadow,
            uniform,
            images,
            waves,
            layout,
            group,
            depth_layout,
        }
    }
}

/// How many corners a blade of grass is drawn with, as a strip: two at each of three
/// heights and its tip.
const BLADE_CORNERS: u32 = 7;

/// The box round the blades of a cell: round their roots, as high as the tallest and
/// as wide as the most a blade leans.
fn blade_box(cell: &Cell) -> ([f32; 3], [f32; 3]) {
    (
        cell.low.map(|v| v - BLADE_STUDS),
        cell.high.map(|v| v + BLADE_STUDS),
    )
}

/// A chunk's blades of grass on the device, those of rank below `kept`, or `None` for
/// a chunk with none. The box round them reaches as high as the tallest blade.
fn plant(device: &wgpu::Device, ground: &crate::TerrainTriangles, kept: u16) -> Option<Blades> {
    use wgpu::util::DeviceExt;
    let mut sown = blades(ground, kept);
    if sown.count() == 0 {
        return None;
    }
    let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
    for cell in &sown.cells {
        let (l, h) = blade_box(cell);
        for a in 0..3 {
            low[a] = low[a].min(l[a]);
            high[a] = high[a].max(h[a]);
        }
    }
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("grass"),
        contents: &sown.bytes,
        usage: wgpu::BufferUsages::VERTEX,
    });
    debug_assert_eq!(sown.bytes.len() % BLADE_BYTES, 0);
    sown.bytes = Vec::new();
    Some(Blades {
        buffer,
        sown,
        low,
        high,
    })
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
    write_levels(queue, &texture, &levels);
    texture
}

/// The material images, with room for `layers` images and their smaller copies.
fn material_images(device: &wgpu::Device, layers: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain images"),
        size: wgpu::Extent3d {
            width: IMAGE_SIDE,
            height: IMAGE_SIDE,
            depth_or_array_layers: layers,
        },
        mip_level_count: mip_levels(IMAGE_SIDE),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// The terrain's group: what the shader is told, the material images, their sampler
/// and the waves.
fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    images: &wgpu::Texture,
    sampler: &wgpu::Sampler,
    waves: &wgpu::Texture,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("terrain"),
        layout,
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
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(
                    &waves.create_view(&Default::default()),
                ),
            },
        ],
    })
}

/// An image on the device as a layer is copied from: a layer's size, with each
/// smaller copy.
fn layer_texture(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image) -> wgpu::Texture {
    let mut levels = vec![image.clone()];
    while let Some(next) = levels.last().and_then(Image::halved) {
        levels.push(next);
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain image"),
        size: wgpu::Extent3d {
            width: image.width(),
            height: image.height(),
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    write_levels(queue, &texture, &levels);
    texture
}

/// Writes an image and its smaller copies into a texture's levels.
fn write_levels(queue: &wgpu::Queue, texture: &wgpu::Texture, levels: &[Image]) {
    for (level, pixels) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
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
}

/// Whether an image can be copied into a layer of the material images as it is: a
/// layer's size, with each smaller copy.
fn fits_layer(image: &wgpu::Texture) -> bool {
    image.width() == IMAGE_SIDE
        && image.height() == IMAGE_SIDE
        && image.mip_level_count() == mip_levels(IMAGE_SIDE)
        && image.format() == wgpu::TextureFormat::Rgba8UnormSrgb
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
