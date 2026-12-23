//! Draws voxel terrain on the device: its ground, its water and its shadow.
//!
//! Nothing is made until a frame first holds terrain, so a place without any costs
//! nothing. Each chunk's triangles are uploaded into a buffer of its own, again only
//! when the mesh says the chunk changed, and only the chunks a view can see are drawn.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::device::later::Later;
use crate::device::wgpu_renderer::Held;
use crate::math::Mat4;
use crate::terrain::grass::{
    blades, box_distance, grass_floats, Cell, Lawn, Reach, Sown, BLADE_BYTES, BLADE_STUDS,
};
use crate::terrain::{
    material_floats, ripple_images, vertices_into, Sides, Terrain, TerrainChunk, TerrainMesh,
    TerrainTriangles, WaveClock, Waves, MATERIAL_ARRAYS, RIPPLE_LAYERS, RIPPLE_SIDE,
    TERRAIN_MATERIALS, TERRAIN_VERTEX_BYTES,
};
use crate::Image;

/// The side of each layer of the material images, in pixels. An image of another size
/// is drawn at this size first.
pub(crate) const IMAGE_SIDE: u32 = 512;
/// How many layers the material images have at first: room for the defaults and a
/// few more. They double as more are wanted, up to what the device allows.
const FIRST_LAYERS: u32 = 32;
/// The side of each layer of the maps, normal and roughness, in pixels: they show
/// less than the colour, so half its size does.
pub(crate) const MAP_SIDE: u32 = 256;
/// How many layers the maps have at first: two for each default and a few more.
const FIRST_MAP_LAYERS: u32 = 48;
/// How many floats the terrain shader is told: vectors for each material, then the
/// water, the waves and the grass.
pub(crate) const TERRAIN_FLOATS: usize = 4 * (MATERIAL_ARRAYS * TERRAIN_MATERIALS + 4);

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

/// The pipelines that draw terrain, made from its shader.
pub(crate) struct Pipelines {
    ground: wgpu::RenderPipeline,
    grass: wgpu::RenderPipeline,
    water: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
}

/// What is made once a frame first holds terrain.
struct Made {
    uniform: wgpu::Buffer,
    /// The material images, a layer for each image some material is drawn with.
    images: wgpu::Texture,
    /// The maps of the material images, a layer for each, read as numbers.
    maps: wgpu::Texture,
    waves: wgpu::Texture,
    /// The group of what the shader reads, made again when `images` or `maps` grows.
    group: wgpu::BindGroup,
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
    /// The picture of what is solid, one sample a pixel, which the water mirrors and
    /// is seen through.
    pub solid_view: &'a wgpu::TextureView,
    pub sampler: &'a wgpu::Sampler,
    pub source: String,
    pub shadow_source: &'static str,
    pub faults: &'a crate::device::wgpu_renderer::Faults,
}

pub(crate) struct TerrainPainter {
    sampler: wgpu::Sampler,
    /// What the terrain's group is made with.
    layout: wgpu::BindGroupLayout,
    /// What the water's group of the scene's depth is made with.
    depth_layout: wgpu::BindGroupLayout,
    pipelines: Later<Pipelines>,
    made: Option<Made>,
    /// Whether the frame being drawn holds terrain.
    drawn: bool,
    /// The picture's depth, and the water's group of it once made.
    depth_view: wgpu::TextureView,
    solid_view: wgpu::TextureView,
    depth_group: Option<wgpu::BindGroup>,
    /// The mesh the chunks on the device follow: its number, and its revision they
    /// were last brought up to.
    seen: Option<(u64, u64)>,
    /// Each chunk's ground and water, by its place among chunks.
    chunks: BTreeMap<[i32; 3], Slot>,
    /// The places of chunks that may differ from the mesh's, to be brought up to it.
    todo: BTreeSet<[i32; 3]>,
    /// How many chunks have ground, and how many water.
    grounds: usize,
    waters: usize,
    buffers: Buffers,
    /// What the layers of the material images hold.
    colours: Stack,
    /// What the layers of the maps hold.
    maps: Stack,
    /// The blades of grass of the chunks near the camera, while the terrain has any.
    lawn: Lawn<Blades>,
    /// Whether the frame being drawn has grass.
    grass_on: bool,
    /// The waves' clock, which `WaterWaveSpeed` runs faster or slower.
    waves: WaveClock,
    /// How many times the ground on the device has changed: a chunk's put on, taken
    /// off or changed, or all let go.
    changes: u64,
}

/// What the layers of an array of images hold, which materials read by layer, and the
/// images of another size drawn at a layer's size to be copied in.
struct Stack {
    side: u32,
    /// What the array is made in. An image is copied in as its bytes are, so one in
    /// sRGB goes into an array of numbers as it is.
    format: wgpu::TextureFormat,
    label: &'static str,
    /// The image each layer holds.
    layers: Vec<Option<Rc<str>>>,
    /// Images of another size than a layer, drawn at a layer's size, by name.
    resized: HashMap<String, wgpu::Texture>,
    /// Every image a material has been drawn with, so one that comes later at another
    /// size is drawn at a layer's size as it comes.
    named: HashSet<Rc<str>>,
}

impl Stack {
    fn new(side: u32, format: wgpu::TextureFormat, label: &'static str, layers: u32) -> Stack {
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
    fn texture(&self, device: &wgpu::Device, layers: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(self.label),
            size: wgpu::Extent3d {
                width: self.side,
                height: self.side,
                depth_or_array_layers: layers,
            },
            mip_level_count: mip_levels(self.side),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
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
    fn offer(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, name: &str, image: &Image) {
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
    fn place(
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
            copy_layer(encoder, source, texture, free as u32);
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
        for level in 0..grown.mip_level_count() {
            let side = (self.side >> level).max(1);
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &grown,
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
        *texture = grown;
        self.layers.resize(next as usize, None);
        true
    }
}

impl TerrainPainter {
    /// Readies the painter; its pipelines are made later, see [`Later`].
    pub fn new(device: &wgpu::Device, setup: Setup<'_>) -> Self {
        let layout = group_layout(device);
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water depth"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: true,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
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
        let pipelines = {
            let device = device.clone();
            let maker = PipelineMaker {
                faults: std::sync::Arc::clone(setup.faults),
                format: setup.format,
                depth: setup.depth,
                samples: setup.samples,
                globals: setup.globals.clone(),
                shadow_layout: setup.shadow.clone(),
                sky_layout: setup.sky.clone(),
                layout: layout.clone(),
                depth_layout: depth_layout.clone(),
                source: setup.source,
                shadow_source: setup.shadow_source,
            };
            Later::new(Box::new(move || maker.make(&device)))
        };
        TerrainPainter {
            sampler: setup.sampler.clone(),
            layout,
            depth_layout,
            pipelines,
            made: None,
            drawn: false,
            depth_view: setup.depth_view.clone(),
            solid_view: setup.solid_view.clone(),
            depth_group: None,
            seen: None,
            chunks: BTreeMap::new(),
            todo: BTreeSet::new(),
            grounds: 0,
            waters: 0,
            buffers: Buffers::default(),
            colours: Stack::new(
                IMAGE_SIDE,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                "terrain images",
                FIRST_LAYERS,
            ),
            maps: Stack::new(
                MAP_SIDE,
                wgpu::TextureFormat::Rgba8Unorm,
                "terrain maps",
                FIRST_MAP_LAYERS,
            ),
            lawn: Lawn::default(),
            grass_on: false,
            waves: WaveClock::default(),
            changes: 0,
        }
    }

    /// Whether the pipelines are not yet ready.
    pub fn waits(&self) -> bool {
        self.pipelines.waits()
    }

    /// Gives the making of the pipelines to `run`, if it has not started.
    pub fn start(&mut self, run: &crate::device::later::Runner) {
        self.pipelines.start(run);
    }

    /// Takes in the pipelines if the runner has made them. Says whether they are
    /// ready.
    pub fn poll(&mut self) -> bool {
        self.pipelines.poll()
    }

    /// Why the pipelines could not be made, if they could not.
    pub fn failed(&self) -> Option<&str> {
        self.pipelines.failed()
    }

    /// Makes the pipelines here, or waits for the runner to.
    pub fn now(&mut self) {
        self.pipelines.now();
    }

    /// The pipelines, if the frame being drawn holds terrain and they are ready.
    fn drawing(&self) -> Option<(&Pipelines, &Made)> {
        if !self.drawn {
            return None;
        }
        Some((self.pipelines.get()?, self.made.as_ref()?))
    }

    /// Whether there is ground to cast a shadow.
    pub fn has_ground(&self) -> bool {
        self.drawing().is_some() && self.grounds > 0
    }

    /// A number that changes whenever the ground [`cast`](Self::cast) would draw into
    /// a shadow map does, so a map need not be drawn again while it stays the same.
    pub fn ground_key(&self) -> u64 {
        if self.has_ground() {
            self.changes
        } else {
            u64::MAX
        }
    }

    /// Whether there is water to draw that `view` can see: the box of some chunk's
    /// water is in it.
    pub fn sees_water(&self, view: &Mat4) -> bool {
        if self.drawing().is_none() || self.waters == 0 {
            return false;
        }
        let sides = Sides::new(view);
        self.chunks.values().any(|slot| {
            slot.water
                .as_ref()
                .is_some_and(|part| sides.hold(part.low, part.high))
        })
    }

    /// Brings the chunks on the device up to a frame's terrain while `more` says so,
    /// asked before each chunk, and says how many may still differ. The first time
    /// there is terrain what it is drawn with is made, before any chunk. With no
    /// terrain, every chunk is let go.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        terrain: Option<&Terrain>,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        let Some(terrain) = terrain else {
            if self.seen.is_some() || !self.chunks.is_empty() {
                self.changes += 1;
            }
            self.seen = None;
            self.chunks.clear();
            self.todo.clear();
            self.grounds = 0;
            self.waters = 0;
            self.buffers = Buffers::default();
            return 0;
        };
        if self.made.is_none() {
            if !more() {
                return 1 + terrain.mesh.chunks().count();
            }
            self.made = Some(self.make(device, queue));
        }
        self.follow(device, queue, &terrain.mesh, more)
    }

    /// Brings the chunks on the device up to a mesh while `more` says so: only those it
    /// says changed since the revision last seen, or, for another mesh or one that no
    /// longer remembers that far back, each that differs. Says how many may still
    /// differ.
    fn follow(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &TerrainMesh,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        let now = (mesh.id(), mesh.revision());
        let changed = match self.seen {
            Some(seen) if seen == now => None,
            Some((id, revision)) if id == mesh.id() => Some(
                mesh.changed_since(revision)
                    .map(|changed| changed.collect::<BTreeSet<_>>()),
            ),
            _ => Some(None),
        };
        match changed {
            None => {}
            Some(Some(changed)) => self.todo.extend(changed),
            Some(None) => {
                self.todo.extend(self.chunks.keys().copied());
                self.todo.extend(mesh.chunks().map(|(at, _)| at));
            }
        }
        self.seen = Some(now);
        while let Some(&at) = self.todo.first() {
            if !more() {
                break;
            }
            self.todo.pop_first();
            self.update(device, queue, at, mesh.chunk(at));
        }
        self.todo.len()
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
        self.changes += 1;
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
    pub fn set_depth(&mut self, view: &wgpu::TextureView, solid: &wgpu::TextureView) {
        self.depth_view = view.clone();
        self.solid_view = solid.clone();
        self.depth_group = None;
    }

    /// An image of this name was given, perhaps again: a layer that holds it is read
    /// anew. One of another size than a layer, that a material is drawn with, is drawn
    /// at a layer's size to be read from.
    pub fn offer(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, name: &str, image: &Image) {
        self.colours.offer(device, queue, name, image);
        self.maps.offer(device, queue, name, image);
    }

    /// Readies the blades of grass of the chunks near `eye`, while the terrain has
    /// grass, and says how many chunks still want theirs: while `more` says so, asked
    /// before each chunk, or with no `more` a few chunks. With no grass, lets them
    /// go.
    pub fn follow_grass(
        &mut self,
        device: &wgpu::Device,
        terrain: Option<&Terrain>,
        eye: [f32; 3],
        reach: Reach,
        more: Option<&mut dyn FnMut() -> bool>,
    ) -> usize {
        self.grass_on = reach.most > 0.0 && terrain.is_some_and(|terrain| terrain.grass.is_some());
        match terrain {
            Some(terrain) if self.grass_on => {
                let plant = |_: [i32; 3], chunk: &TerrainChunk, kept: u16| {
                    plant(device, &chunk.solid, kept)
                };
                match more {
                    Some(more) => self
                        .lawn
                        .follow_within(&terrain.mesh, eye, reach, more, plant),
                    None => self.lawn.follow(&terrain.mesh, eye, reach, plant),
                }
            }
            _ => {
                self.lawn.clear();
                0
            }
        }
    }

    /// Readies a frame's terrain to be drawn as far as [`upload`](Self::upload) has
    /// brought it: the images that have come, and what the shader is told. With no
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
        self.drawn = terrain.is_some();
        let Some(terrain) = terrain else {
            return;
        };
        if self.made.is_none() {
            return;
        }
        if self.depth_group.is_none() {
            self.depth_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("water depth"),
                layout: &self.depth_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.depth_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.solid_view),
                    },
                ],
            }));
        }
        let (at, maps_at) = self.place_images(device, encoder, terrain, images);
        let Some(made) = &self.made else {
            return;
        };
        let mut floats = material_floats(terrain, &|name| at.get(name).copied(), &|name| {
            maps_at.get(name).copied()
        });
        let water = &terrain.water;
        let linear =
            [water.color.r, water.color.g, water.color.b].map(crate::frame::plan::srgb_to_linear);
        floats.extend(linear);
        floats.push(1.0 - water.transparency.clamp(0.0, 1.0));
        let run = self.waves.advance(time, water.wave_speed);
        let waves = Waves::new(water.wave_size, run);
        floats.extend([waves.rise, waves.crests, waves.run, waves.ripple]);
        floats.extend([time as f32, water.reflectance.clamp(0.0, 1.0), 0.0, 0.0]);
        floats.extend(grass_floats(terrain.grass));
        debug_assert_eq!(floats.len(), TERRAIN_FLOATS);
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(&made.uniform, 0, &bytes);
    }

    /// Puts the images of the materials some ground is drawn with into layers of the
    /// material images, and their maps into layers of the maps, those that have come.
    /// Gives each image's layer and each map's.
    fn place_images(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        terrain: &Terrain,
        images: &HashMap<String, Held>,
    ) -> (HashMap<Rc<str>, u32>, HashMap<Rc<str>, u32>) {
        let used = terrain.mesh.used_materials();
        let mut colours: Vec<Rc<str>> = Vec::new();
        let mut maps: Vec<Rc<str>> = Vec::new();
        for (material, used) in terrain.materials.iter().zip(used) {
            for (stack, wanted, names) in [
                (
                    &mut self.colours,
                    &mut colours,
                    material.colour_images().collect::<Vec<_>>(),
                ),
                (&mut self.maps, &mut maps, material.maps().collect()),
            ] {
                for name in names {
                    if !stack.named.contains(name) {
                        stack.named.insert(Rc::clone(name));
                    }
                    if used && !wanted.contains(name) {
                        wanted.push(Rc::clone(name));
                    }
                }
            }
        }
        let Some(made) = &mut self.made else {
            return Default::default();
        };
        let (at, grown) = self
            .colours
            .place(device, encoder, &mut made.images, &colours, images);
        let (maps_at, maps_grown) = self
            .maps
            .place(device, encoder, &mut made.maps, &maps, images);
        if grown || maps_grown {
            made.group = group(
                device,
                &self.layout,
                &made.uniform,
                &made.images,
                &made.maps,
                &self.sampler,
                &made.waves,
            );
        }
        (at, maps_at)
    }

    /// Draws the ground that `to_map` can see into a shadow map, whose pass has the
    /// map's group bound at 0. `to_map` only culls: the map's group places what is
    /// drawn, so it may be held to a part of the map.
    pub fn cast(&self, pass: &mut wgpu::RenderPass<'_>, to_map: &Mat4) {
        let Some((pipelines, _)) = self.drawing() else {
            return;
        };
        if self.grounds == 0 {
            return;
        }
        pass.set_pipeline(&pipelines.shadow);
        let sides = Sides::new(to_map);
        for slot in self.chunks.values() {
            if let Some(ground) = &slot.ground {
                ground.draw(pass, &sides);
            }
        }
    }

    /// Draws the ground the camera can see, without its grass, which
    /// [`draw_grass`](Self::draw_grass) draws after it. The pass has the globals bound
    /// at 0; this binds its own group at 1 and its own vertex buffer at 0.
    pub fn draw_land(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4) {
        self.draw(pass, view, false);
    }

    /// Draws the blades of grass of the chunks in view and in reach: for each cell of
    /// each chunk the share of its ranked blades whose reach is past the cell's
    /// distance.
    pub fn draw_grass(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &Mat4,
        eye: [f32; 3],
        reach: Reach,
    ) {
        let Some((pipelines, made)) = self.drawing() else {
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
                let count = blades.sown.drawn(cell, box_distance(low, high, eye), reach);
                if count == 0 || !sides.hold(low, high) {
                    continue;
                }
                if !bound {
                    pass.set_pipeline(&pipelines.grass);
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
        let Some((pipelines, made)) = self.drawing() else {
            return;
        };
        if (if water { self.waters } else { self.grounds }) == 0 {
            return;
        }
        pass.set_pipeline(if water {
            &pipelines.water
        } else {
            &pipelines.ground
        });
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

    /// What terrain is drawn with besides its pipelines.
    fn make(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Made {
        let waves = ripple_texture(device, queue);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrain"),
            size: TERRAIN_FLOATS as u64 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let images = self
            .colours
            .texture(device, self.colours.layers.len() as u32);
        let maps = self.maps.texture(device, self.maps.layers.len() as u32);
        let group = group(
            device,
            &self.layout,
            &uniform,
            &images,
            &maps,
            &self.sampler,
            &waves,
        );

        Made {
            uniform,
            images,
            maps,
            waves,
            group,
        }
    }
}

/// What the terrain's pipelines are made from.
struct PipelineMaker {
    /// Where a shader that does not compile is told.
    faults: crate::device::wgpu_renderer::Faults,
    format: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    samples: u32,
    globals: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    sky_layout: wgpu::BindGroupLayout,
    layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
    source: String,
    shadow_source: &'static str,
}

impl PipelineMaker {
    fn make(&self, device: &wgpu::Device) -> Pipelines {
        let module = |label: &str, source: &str| {
            crate::device::wgpu_renderer::shader(device, label, source, &self.faults)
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
            bind_group_layouts: &[Some(&self.globals), Some(&self.layout)],
            immediate_size: 0,
        });
        let water_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("water"),
            bind_group_layouts: &[
                Some(&self.globals),
                Some(&self.layout),
                Some(&self.sky_layout),
                Some(&self.depth_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = |label: &str, corner: &str, entry: &str, see_through: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(if see_through {
                    &water_layout
                } else {
                    &ground_layout
                }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(corner),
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
        let ground = pipeline("terrain", "vertex", "ground", false);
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
        let water = pipeline("water", "water_vertex", "water", true);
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
        Pipelines {
            ground,
            grass,
            water,
            shadow,
        }
    }
}

/// The layout of the group of what the terrain's shader reads.
fn group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
        ],
    })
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

/// The water's ripples on the device, with each smaller copy, which evens them out far
/// off. Their slopes are numbers, not colours, so they are not decoded, nor weighted by
/// the fourth as a colour by its alpha.
fn ripple_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ripples"),
        size: wgpu::Extent3d {
            width: RIPPLE_SIDE,
            height: RIPPLE_SIDE,
            depth_or_array_layers: RIPPLE_LAYERS,
        },
        mip_level_count: mip_levels(RIPPLE_SIDE),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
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
fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    images: &wgpu::Texture,
    maps: &wgpu::Texture,
    sampler: &wgpu::Sampler,
    waves: &wgpu::Texture,
) -> wgpu::BindGroup {
    let array = |texture: &wgpu::Texture, label| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some(label),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    };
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
                resource: wgpu::BindingResource::TextureView(&array(images, "terrain images")),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&array(waves, "ripples")),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&array(maps, "terrain maps")),
            },
        ],
    })
}

/// An image on the device as a layer is copied from: a layer's size, with each
/// smaller copy.
fn layer_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &Image,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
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
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    write_levels(queue, &texture, 0, &levels);
    texture
}

/// Writes an image and its smaller copies into the levels of a texture's layer.
fn write_levels(queue: &wgpu::Queue, texture: &wgpu::Texture, layer: u32, levels: &[Image]) {
    for (level, pixels) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d {
                    z: layer,
                    ..Default::default()
                },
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

/// How many smaller copies an image of this side has, itself included.
fn mip_levels(side: u32) -> u32 {
    32 - side.max(1).leading_zeros()
}

/// Copies an image, with its smaller copies, into one layer of an array of images.
/// Says whether it could: only an image of the layer's size, its bytes laid out as the
/// layer's, can be.
fn copy_layer(
    encoder: &mut wgpu::CommandEncoder,
    image: &wgpu::Texture,
    layers: &wgpu::Texture,
    layer: u32,
) -> bool {
    let levels = layers.mip_level_count();
    let side = layers.width();
    if image.width() != side
        || image.height() != side
        || image.mip_level_count() != levels
        || image.format().remove_srgb_suffix() != layers.format().remove_srgb_suffix()
    {
        return false;
    }
    for level in 0..levels {
        let side = (side >> level).max(1);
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
