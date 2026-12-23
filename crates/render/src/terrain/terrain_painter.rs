//! Draws voxel terrain on the device: its ground, its water and its shadow.
//!
//! Nothing is made until a frame first holds terrain, so a place without any costs
//! nothing. Each chunk's triangles are uploaded into a buffer of its own, again only
//! when the mesh says the chunk changed, and only the chunks a view can see are drawn.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use crate::device::faults::Faults;
use crate::device::images::Held;
use crate::device::later::Later;
use crate::device::make::{bind, bytes, group_layout, image_entry, samples_entry, uniform_buffer};
use crate::math::{Mat4, Sides};
use crate::terrain::blades::{blade_box, plant, Blades, BLADE_CORNERS};
use crate::terrain::chunks::{Buffers, Slot};
use crate::terrain::grass::{box_distance, grass_floats, Lawn, Reach, BLADE_BYTES};
use crate::terrain::group::{group, ripple_texture, terrain_layout, Made, TERRAIN_FLOATS};
use crate::terrain::layers::{Stack, FIRST_LAYERS, FIRST_MAP_LAYERS, IMAGE_SIDE, MAP_SIDE};
use crate::terrain::material::material_floats;
use crate::terrain::terrain_pipelines::{PipelineMaker, Pipelines};
use crate::terrain::water::{WaveClock, Waves};
use crate::terrain::{Terrain, TerrainChunk, TerrainMesh};
use crate::Image;

/// What the painter is made with.
pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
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
    pub faults: &'a Faults,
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

impl TerrainPainter {
    /// Readies the painter; its pipelines are made later, see [`Later`].
    pub fn new(device: &wgpu::Device, setup: Setup<'_>) -> Self {
        let layout = terrain_layout(device);
        let depth_entries = [
            samples_entry(0, wgpu::TextureSampleType::Depth),
            image_entry(1),
        ];
        let depth_layout = group_layout(device, "water depth", &depth_entries);
        let pipelines = {
            let device = device.clone();
            let maker = PipelineMaker {
                faults: std::sync::Arc::clone(setup.faults),
                format: setup.format,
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
            let views = [&self.depth_view, &self.solid_view];
            let views = views.map(wgpu::BindingResource::TextureView);
            self.depth_group = Some(bind(device, "water depth", &self.depth_layout, views));
        }
        let (at, maps_at) = self.place_images(device, encoder, terrain, images);
        let Some(made) = &self.made else {
            return;
        };
        let mut floats = material_floats(terrain, &|name| at.get(name).copied(), &|name| {
            maps_at.get(name).copied()
        });
        let water = &terrain.water;
        floats.extend(water.color.linear());
        floats.push(1.0 - water.transparency.clamp(0.0, 1.0));
        let run = self.waves.advance(time, water.wave_speed);
        let waves = Waves::new(water.wave_size, run);
        floats.extend([waves.rise, waves.crests, waves.run, waves.ripple]);
        floats.extend([time as f32, water.reflectance.clamp(0.0, 1.0), 0.0, 0.0]);
        floats.extend(grass_floats(terrain.grass));
        debug_assert_eq!(floats.len(), TERRAIN_FLOATS);
        queue.write_buffer(&made.uniform, 0, &bytes(&floats));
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
        let uniform = uniform_buffer(device, "terrain", TERRAIN_FLOATS * 4);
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
