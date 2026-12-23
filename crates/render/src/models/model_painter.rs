//! Draws custom meshes: each mesh and each image of one is on the device once, however
//! many parts show it, and parts that show the same mesh under the same images are
//! drawn together.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use wgpu::util::DeviceExt;

use crate::device::later::{Later, Runner};
use crate::device::wgpu_renderer::{shader, Faults};
use crate::frame::plan::srgb_to_linear;
use crate::lighting::shadow::{self, Cascade, Cast, CASCADES};
use crate::models::model::MODEL_VERTEX_BYTES;
use crate::parts::material::has_pattern;
use crate::terrain::Sides;
use crate::{AlphaMode, Block, Color, Fit, MapKind, Material, Model, ModelMap, ModelMesh, Skin};

/// Floats in one instance: six groups of four.
const INSTANCE_FLOATS: usize = 24;

/// The flags told to the shader beside the material, which takes the low six bits.
const HAS_COLOR: u32 = 1 << 6;
const HAS_NORMAL: u32 = 1 << 7;
const HAS_ROUGH: u32 = 1 << 8;
const HAS_METAL: u32 = 1 << 9;
/// Whether the part's material's pattern shows.
const HAS_PATTERN: u32 = 1 << 10;
/// What the alpha mode's number is multiplied by.
const ALPHA_MODE: u32 = 1 << 11;

/// The flags as WGSL.
pub(crate) fn shader_constants() -> String {
    [
        ("HAS_COLOR", HAS_COLOR),
        ("HAS_NORMAL", HAS_NORMAL),
        ("HAS_ROUGH", HAS_ROUGH),
        ("HAS_METAL", HAS_METAL),
        ("HAS_PATTERN", HAS_PATTERN),
        ("ALPHA_MODE", ALPHA_MODE),
    ]
    .map(|(name, number)| format!("const {name}: u32 = {number}u;\n"))
    .concat()
}

/// For how many frames a bent mesh that no frame draws is kept.
const KEPT_BENT: u64 = 120;

/// What becomes of a block in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stand {
    /// It is drawn as its own shape.
    Block,
    /// Its mesh is drawn in its place.
    Model,
    /// Nothing is drawn until its mesh has come.
    Waits,
}

/// How a mesh is drawn, which decides its pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Pass {
    Solid,
    /// Solid where the colour image's alpha does not cut it out.
    Cut,
    /// Over what is there, hiding nothing.
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Variant {
    pass: Pass,
    /// Whether the shader draws the materials' patterns.
    patterned: bool,
    double_sided: bool,
}

/// A pipeline made once a frame first wants it.
struct Pipeline {
    made: Later<wgpu::RenderPipeline>,
    /// As `Blocks::warmed`.
    #[cfg(target_arch = "wasm32")]
    warmed: Option<Rc<std::cell::Cell<bool>>>,
}

impl Pipeline {
    /// Whether making it here costs no wait for its shader.
    fn may_make(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(warmed) = &self.warmed {
            return warmed.get();
        }
        true
    }
}

struct HeldMesh {
    id: u32,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    low: [f32; 3],
    high: [f32; 3],
    bends: Option<Box<placewright_mesh::Mesh>>,
}

/// The images bound for one look, by name; `None` where there is none to show.
type Look = [Option<(Rc<str>, MapKind)>; 4];

/// One part's mesh in a frame.
struct Item {
    variant: Variant,
    mesh: u32,
    look: u32,
    /// Its place among the frame's blocks.
    block: usize,
    /// The box round it in the world.
    low: [f32; 3],
    high: [f32; 3],
    casts: bool,
    /// The mark of the highlight it is in, or 0.
    mark: u32,
    instance: [f32; INSTANCE_FLOATS],
}

/// One call to the device.
struct Draw {
    variant: Variant,
    mesh: u32,
    look: u32,
    instances: Range<u32>,
}

/// What the painter is made from.
pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
    pub depth: wgpu::TextureFormat,
    pub samples: u32,
    /// The layout and its entries of the globals, bound at 0, and of the sky, at 2.
    pub globals: (&'a wgpu::BindGroupLayout, &'a [wgpu::BindGroupLayoutEntry]),
    pub sky: (&'a wgpu::BindGroupLayout, &'a [wgpu::BindGroupLayoutEntry]),
    pub shadow: &'a wgpu::BindGroupLayout,
    pub sampler: &'a wgpu::Sampler,
    /// The shader without the materials' patterns and with them.
    pub sources: [String; 2],
    pub shadow_source: &'static str,
    pub faults: &'a Faults,
}

/// What making a pipeline takes.
#[derive(Clone)]
struct Maker {
    format: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    samples: u32,
    layout: wgpu::PipelineLayout,
}

pub(crate) struct ModelPainter {
    maker: Maker,
    sources: Rc<[String; 2]>,
    modules: [Option<wgpu::ShaderModule>; 2],
    #[cfg(target_arch = "wasm32")]
    entries: [Vec<wgpu::BindGroupLayoutEntry>; 3],
    faults: Faults,
    pipelines: HashMap<Variant, Pipeline>,
    /// The four pipelines that cast shadows: `[cut][double sided]`.
    shadow: Later<[[wgpu::RenderPipeline; 2]; 2]>,
    map_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// What stands for an image there is none of: white, a level normal, and white.
    blanks: [wgpu::TextureView; 3],
    meshes: HashMap<Rc<str>, Option<HeldMesh>>,
    /// Bent meshes, by their mesh and a key of the pose, with the frame last drawn in.
    bent: HashMap<(u32, u64), (HeldMesh, u64)>,
    maps: HashMap<(Rc<str>, MapKind), Option<wgpu::TextureView>>,
    looks: HashMap<Look, u32>,
    groups: Vec<wgpu::BindGroup>,
    instances: wgpu::Buffer,
    room: usize,
    items: Vec<Item>,
    next_mesh: u32,
    frame: u64,
}

fn image_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("model instances"),
        size: (room * INSTANCE_FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

const CORNER: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x2, 2 => Snorm16x4, 3 => Snorm16x4, 4 => Unorm8x4
];
const INSTANCE: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4,
    9 => Float32x4, 10 => Float32x4
];

/// The vertex buffers, each with its first so many attributes.
fn buffers(corner: usize, instance: usize) -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: MODEL_VERTEX_BYTES as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &CORNER[..corner],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: INSTANCE_FLOATS as u64 * 4,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE[..instance],
        }),
    ]
}

/// The vertex buffers as the pass that marks what is highlighted reads them.
pub(crate) fn mark_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    buffers(2, INSTANCE.len())
}

fn cull(double_sided: bool) -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        cull_mode: (!double_sided).then_some(wgpu::Face::Back),
        ..Default::default()
    }
}

impl Maker {
    fn with_descriptor<R>(
        &self,
        variant: Variant,
        shader: &wgpu::ShaderModule,
        with: impl FnOnce(&wgpu::RenderPipelineDescriptor<'_>) -> R,
    ) -> R {
        let buffers = buffers(CORNER.len(), INSTANCE.len());
        let clear = variant.pass == Pass::Clear;
        let cut = variant.pass == Pass::Cut;
        let targets = [Some(wgpu::ColorTargetState {
            format: self.format,
            blend: clear.then_some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        with(&wgpu::RenderPipelineDescriptor {
            label: Some("model"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: cull(variant.double_sided),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth,
                depth_write_enabled: Some(!clear),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                // The edge of what is cut out is as smooth as a mesh's own edge.
                alpha_to_coverage_enabled: cut,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(if cut { "fragment_cut" } else { "fragment" }),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

fn shadow_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    depth: wgpu::TextureFormat,
    faults: &Faults,
) -> [[wgpu::RenderPipeline; 2]; 2] {
    let shader = shader(device, "model shadow", source, faults);
    let buffers = buffers(2, 4);
    [false, true].map(|cut| {
        [false, true].map(|double_sided| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("model shadow"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: cull(double_sided),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: cut.then_some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("cut"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    })
}

fn hold_mesh(device: &wgpu::Device, id: u32, mesh: ModelMesh) -> Option<HeldMesh> {
    if mesh.indices.is_empty() {
        return None;
    }
    let buffer = |label, contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage,
        })
    };
    let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    Some(HeldMesh {
        id,
        vertices: buffer("model", &mesh.vertices, wgpu::BufferUsages::VERTEX),
        indices: buffer("model corners", &indices, wgpu::BufferUsages::INDEX),
        count: mesh.indices.len() as u32,
        low: mesh.low,
        high: mesh.high,
        bends: mesh.bends,
    })
}

fn hold_map(device: &wgpu::Device, queue: &wgpu::Queue, map: &ModelMap) -> wgpu::TextureView {
    let size = |width, height| wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let (width, height) = map.levels.first().map_or((1, 1), |(w, h, _)| (*w, *h));
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("model image"),
        size: size(width, height),
        mip_level_count: map.levels.len().max(1) as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: map.kind.format(),
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (level, (width, height, pixels)) in map.levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * map.kind.bytes() as u32),
                rows_per_image: None,
            },
            size(*width, *height),
        );
    }
    texture.create_view(&Default::default())
}

/// The images of a block's mesh, each with what it is held as.
fn wanted<'a>(model: &'a Model, block: &Block) -> [Option<(&'a Rc<str>, MapKind)>; 4] {
    model
        .skin
        .as_ref()
        .map_or([None; 4], |skin| skin.maps(block.transparency))
}

fn hash(of: impl Hash) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// A key of where a model's bones are.
fn pose_key(model: &Model, stretch: [f32; 3]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    stretch.map(f32::to_bits).hash(&mut hasher);
    for (name, bone) in &model.pose {
        name.hash(&mut hasher);
        bone.position.map(f32::to_bits).hash(&mut hasher);
        for row in bone.rotation {
            row.map(f32::to_bits).hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn linear(color: Color) -> [f32; 3] {
    [color.r, color.g, color.b].map(srgb_to_linear)
}

impl ModelPainter {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, setup: Setup<'_>) -> ModelPainter {
        let entries = [
            image_entry(0),
            image_entry(1),
            image_entry(2),
            image_entry(3),
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        let map_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model images"),
            entries: &entries,
        });
        let layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let shadow = {
            let layout = layout("model shadow", &[Some(setup.shadow), Some(&map_layout)]);
            let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
            let (source, depth) = (setup.shadow_source, setup.depth);
            Later::new(Box::new(move || {
                shadow_pipelines(&device, &layout, source, depth, &faults)
            }))
        };
        let blank = |kind, pixel: &[u8]| {
            let map = ModelMap {
                kind,
                levels: vec![(1, 1, pixel.to_vec())],
            };
            hold_map(device, queue, &map)
        };
        ModelPainter {
            maker: Maker {
                format: setup.format,
                depth: setup.depth,
                samples: setup.samples,
                layout: layout(
                    "model",
                    &[Some(setup.globals.0), Some(&map_layout), Some(setup.sky.0)],
                ),
            },
            sources: Rc::new(setup.sources),
            modules: [None, None],
            #[cfg(target_arch = "wasm32")]
            entries: [
                setup.globals.1.to_vec(),
                entries.to_vec(),
                setup.sky.1.to_vec(),
            ],
            faults: std::sync::Arc::clone(setup.faults),
            pipelines: HashMap::new(),
            shadow,
            map_layout,
            sampler: setup.sampler.clone(),
            blanks: [
                blank(MapKind::Color, &[255; 4]),
                blank(MapKind::Normal, &[128; 2]),
                blank(MapKind::Grey, &[255]),
            ],
            meshes: HashMap::new(),
            bent: HashMap::new(),
            maps: HashMap::new(),
            looks: HashMap::new(),
            groups: Vec::new(),
            instances: instance_buffer(device, 256),
            room: 256,
            items: Vec::new(),
            next_mesh: 0,
            frame: 0,
        }
    }

    pub fn set_mesh(&mut self, device: &wgpu::Device, name: &str, mesh: Option<ModelMesh>) {
        self.next_mesh += 1;
        let held = mesh.and_then(|mesh| hold_mesh(device, self.next_mesh, mesh));
        self.meshes.insert(name.into(), held);
    }

    pub fn set_map(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        kind: MapKind,
        map: Option<ModelMap>,
    ) {
        let held = map.map(|map| hold_map(device, queue, &map));
        self.maps.insert((name.into(), kind), held);
        // What is bound may have been bound without it.
        self.looks.clear();
        self.groups.clear();
    }

    /// What becomes of a block, by what has been given so far. A mesh cut out by an
    /// image waits for that too, or leaves would first show as the cards they are on.
    pub fn stand(&self, block: &Block) -> Stand {
        let Some(model) = &block.model else {
            return Stand::Block;
        };
        match self.meshes.get(&model.mesh) {
            None => return Stand::Waits,
            Some(None) => return Stand::Block,
            Some(Some(_)) => {}
        }
        let cuts = matches!(
            &model.skin,
            Some(Skin {
                alpha: AlphaMode::Transparency,
                ..
            })
        );
        match wanted(model, block)[0] {
            Some((name, kind)) if cuts && !self.maps.contains_key(&(name.clone(), kind)) => {
                Stand::Waits
            }
            _ => Stand::Model,
        }
    }

    /// How a block's mesh is drawn.
    fn variant(&self, model: &Model, block: &Block) -> Variant {
        let shows = |map: Option<(&Rc<str>, MapKind)>| {
            map.is_some_and(|(name, kind)| {
                matches!(self.maps.get(&(name.clone(), kind)), Some(Some(_)))
            })
        };
        let cuts = matches!(&model.skin, Some(skin) if skin.alpha == AlphaMode::Transparency);
        Variant {
            pass: if block.transparency > 0.0 || block.material == Material::ForceField {
                Pass::Clear
            } else if cuts && shows(wanted(model, block)[0]) {
                Pass::Cut
            } else {
                Pass::Solid
            },
            patterned: model.skin.is_none() && has_pattern(block.material),
            double_sided: model.double_sided,
        }
    }

    /// Asks for the pipelines `blocks` are drawn with: each not yet there is started on
    /// the runner if there is one, else made here while `more` says so. Says how many
    /// still wait.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        blocks: &[Block],
        runner: Option<&Runner>,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        let mut variants: Vec<Variant> = blocks
            .iter()
            .filter(|block| self.stand(block) == Stand::Model)
            .filter_map(|block| Some(self.variant(block.model.as_ref()?, block)))
            .collect();
        variants.sort_unstable();
        variants.dedup();
        if variants.is_empty() {
            return 0;
        }
        let mut waiting = 0;
        for variant in variants {
            if !self.pipelines.contains_key(&variant) {
                let made = self.pipeline(device, variant);
                self.pipelines.insert(variant, made);
            }
            let Some(pipeline) = self.pipelines.get_mut(&variant) else {
                continue;
            };
            if pipeline.may_make() {
                match runner {
                    Some(runner) => pipeline.made.start(runner),
                    None if pipeline.made.waits() && more() => {
                        pipeline.made.now();
                    }
                    None => {}
                }
            }
            waiting += usize::from(!pipeline.made.poll());
        }
        match runner {
            Some(runner) => self.shadow.start(runner),
            None if self.shadow.waits() && more() => {
                self.shadow.now();
            }
            None => {}
        }
        waiting + usize::from(!self.shadow.poll())
    }

    /// As [`prepare`](Self::prepare), waiting for each.
    pub fn prepare_all(&mut self, device: &wgpu::Device, blocks: &[Block]) {
        self.prepare(device, blocks, None, &mut || true);
        // Those a runner had been given are waited for.
        for pipeline in self.pipelines.values_mut() {
            if pipeline.made.waits() && pipeline.may_make() {
                pipeline.made.now();
            }
        }
    }

    fn pipeline(&mut self, device: &wgpu::Device, variant: Variant) -> Pipeline {
        let which = usize::from(variant.patterned);
        let module = self.modules[which]
            .get_or_insert_with(|| shader(device, "model", &self.sources[which], &self.faults))
            .clone();
        #[cfg(target_arch = "wasm32")]
        let warmed = self.maker.with_descriptor(variant, &module, |descriptor| {
            let groups = [&*self.entries[0], &*self.entries[1], &*self.entries[2]];
            crate::device::warm::start(device, &self.sources[which], descriptor, &groups)
        });
        let (maker, device) = (self.maker.clone(), device.clone());
        Pipeline {
            made: Later::new(Box::new(move || {
                maker.with_descriptor(variant, &module, |descriptor| {
                    device.create_render_pipeline(descriptor)
                })
            })),
            #[cfg(target_arch = "wasm32")]
            warmed,
        }
    }

    /// Why a pipeline could not be made, if one could not.
    pub fn failed(&self) -> Option<&str> {
        let mut made = self.pipelines.values();
        self.shadow
            .failed()
            .or_else(|| made.find_map(|pipeline| pipeline.made.failed()))
    }

    /// The bent mesh a model with a pose draws, made if it is not there.
    fn bend(&mut self, device: &wgpu::Device, model: &Model, stretch: [f32; 3]) -> Option<u32> {
        let held = self.meshes.get(&model.mesh)?.as_ref()?;
        let mesh = held.bends.as_ref()?;
        if model.pose.is_empty() {
            return None;
        }
        let key = (held.id, pose_key(model, stretch));
        match self.bent.entry(key) {
            Entry::Occupied(mut found) => {
                found.get_mut().1 = self.frame;
                Some(found.get().0.id)
            }
            Entry::Vacant(room) => {
                let pose = placewright_mesh::Pose {
                    bones: model
                        .pose
                        .iter()
                        .map(|(name, bone)| {
                            let frame = placewright_mesh::Frame {
                                position: bone.position,
                                rotation: bone.rotation,
                            };
                            (name.clone(), frame)
                        })
                        .collect(),
                    scale: stretch,
                };
                let mut bent = mesh.posed(&pose);
                // Bent once and drawn so, it is not bent again.
                bent.bones.clear();
                self.next_mesh += 1;
                let made = hold_mesh(device, self.next_mesh, ModelMesh::new(bent))?;
                let id = made.id;
                room.insert((made, self.frame));
                Some(id)
            }
        }
    }

    /// The number of the bind group of a model's images, made if it is not there, and
    /// the flags of those there are.
    fn look(&mut self, device: &wgpu::Device, model: &Model, block: &Block) -> (u32, u32) {
        let mut flags = 0;
        let mut look: Look = [None, None, None, None];
        let bits = [HAS_COLOR, HAS_NORMAL, HAS_ROUGH, HAS_METAL];
        for ((slot, map), bit) in look.iter_mut().zip(wanted(model, block)).zip(bits) {
            let Some((name, kind)) = map else {
                continue;
            };
            let key = (name.clone(), kind);
            if matches!(self.maps.get(&key), Some(Some(_))) {
                flags |= bit;
                *slot = Some(key);
            }
        }
        if let Some(number) = self.looks.get(&look) {
            return (*number, flags);
        }
        let views = [0, 1, 2, 3].map(|slot: usize| {
            let held = look[slot]
                .as_ref()
                .and_then(|key| self.maps.get(key)?.as_ref());
            held.unwrap_or(&self.blanks[slot.min(2)])
        });
        let mut entries: Vec<_> = views
            .into_iter()
            .enumerate()
            .map(|(binding, view)| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: wgpu::BindingResource::TextureView(view),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: 4,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model images"),
            layout: &self.map_layout,
            entries: &entries,
        });
        let number = self.groups.len() as u32;
        self.groups.push(group);
        self.looks.insert(look, number);
        (number, flags)
    }

    /// The layout of the images of one mesh.
    pub fn map_layout(&self) -> &wgpu::BindGroupLayout {
        &self.map_layout
    }

    /// Lays out a frame's meshes, for the draws after it. `marks` has the mark of each
    /// block's highlight, or is empty.
    pub fn plan(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        blocks: &[Block],
        marks: &[u32],
    ) {
        self.frame += 1;
        let mut items = std::mem::take(&mut self.items);
        items.clear();
        for (index, block) in blocks.iter().enumerate() {
            let sized = block
                .size
                .iter()
                .all(|side| side.is_finite() && *side > 0.0);
            if let (true, Some(model), Stand::Model) = (sized, &block.model, self.stand(block)) {
                let mut item = self.item(device, index, block, model);
                if let (Some(item), Some(mark)) = (&mut item, marks.get(index)) {
                    item.mark = *mark;
                    item.instance[23] = *mark as f32;
                }
                items.extend(item);
            }
        }
        items.sort_by_key(|item| (item.variant, item.mesh, item.look));
        let frame = self.frame;
        self.bent.retain(|_, (_, last)| *last + KEPT_BENT > frame);
        if items.len() > self.room {
            self.room = items.len().next_power_of_two();
            self.instances = instance_buffer(device, self.room);
        }
        if !items.is_empty() {
            let bytes: Vec<u8> = items
                .iter()
                .flat_map(|item| &item.instance)
                .flat_map(|n| n.to_le_bytes())
                .collect();
            queue.write_buffer(&self.instances, 0, &bytes);
        }
        self.items = items;
    }

    fn item(
        &mut self,
        device: &wgpu::Device,
        index: usize,
        block: &Block,
        model: &Model,
    ) -> Option<Item> {
        let held = self.meshes.get(&model.mesh)?.as_ref()?;
        let (id, low, high) = (held.id, held.low, held.high);
        let whole = [0, 1, 2].map(|i| high[i] - low[i]);
        let (stretch, middle) = match model.fit {
            Fit::Times => (block.size, [0.0; 3]),
            Fit::Fill => (
                // A mesh with no depth, as a flat card, keeps none.
                [0, 1, 2].map(|i| {
                    if whole[i] > 1e-6 {
                        block.size[i] / whole[i]
                    } else {
                        1.0
                    }
                }),
                [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0),
            ),
        };
        let mesh = self.bend(device, model, stretch);
        // The box round what is drawn, in the mesh's own space.
        let bent = mesh.and_then(|mesh| self.bent.values().find(|(held, _)| held.id == mesh));
        let (low, high) = bent.map_or((low, high), |(held, _)| (held.low, held.high));
        let (look, flags) = self.look(device, model, block);
        let variant = self.variant(model, block);

        let at = &block.transform;
        let place = at.point_to_world([0, 1, 2].map(|i| -middle[i] * stretch[i]));
        let (mut box_low, mut box_high) = (place, place);
        for row in 0..3 {
            for axis in 0..3 {
                let ends =
                    [low, high].map(|end| at.rotation[row][axis] * stretch[axis] * end[axis]);
                box_low[row] += ends[0].min(ends[1]);
                box_high[row] += ends[0].max(ends[1]);
            }
        }

        let skin = model.skin.as_ref();
        let material = match skin {
            Some(skin) if !skin.shines_as_material => Material::SmoothPlastic,
            _ => block.material,
        };
        let mode = match skin.map(|skin| skin.alpha) {
            None | Some(AlphaMode::Overlay) => 0,
            Some(AlphaMode::Transparency) => 1,
            Some(AlphaMode::TintMask) => 2,
            Some(AlphaMode::Opaque) => 3,
        };
        let pattern = if skin.is_none() { HAS_PATTERN } else { 0 };
        let packed = material.number() | flags | pattern | (mode * ALPHA_MODE);
        let color = linear(block.color);
        let tint = linear(skin.map_or(Color::WHITE, |skin| skin.tint));
        let mut instance = [0.0; INSTANCE_FLOATS];
        for axis in 0..3 {
            instance[axis * 4..axis * 4 + 3].copy_from_slice(&at.axis(axis));
            instance[axis * 4 + 3] = stretch[axis];
        }
        instance[12..15].copy_from_slice(&place);
        instance[15] = packed as f32;
        instance[16..19].copy_from_slice(&color);
        instance[19] = 1.0 - block.transparency.clamp(0.0, 1.0);
        instance[20..23].copy_from_slice(&tint);
        Some(Item {
            variant,
            mesh: mesh.unwrap_or(id),
            look,
            block: index,
            low: box_low,
            high: box_high,
            casts: block.cast_shadow && variant.pass != Pass::Clear,
            mark: 0,
            instance,
        })
    }

    /// The draws of the planned meshes that `shown` takes, those of neighbours alike
    /// made one.
    fn draws(&self, shown: impl Fn(&Item) -> bool) -> Vec<Draw> {
        let mut draws: Vec<Draw> = Vec::new();
        for (index, item) in self.items.iter().enumerate() {
            if !shown(item) {
                continue;
            }
            let index = index as u32;
            match draws.last_mut() {
                Some(last)
                    if last.instances.end == index
                        && (last.variant, last.mesh, last.look)
                            == (item.variant, item.mesh, item.look) =>
                {
                    last.instances.end += 1;
                }
                _ => draws.push(Draw {
                    variant: item.variant,
                    mesh: item.mesh,
                    look: item.look,
                    instances: index..index + 1,
                }),
            }
        }
        draws
    }

    /// Whether any mesh planned casts a shadow.
    pub fn casts_any(&self) -> bool {
        self.items.iter().any(|item| item.casts)
    }

    /// Adds to each shadow map's casts the meshes that can cast into it.
    pub fn casts(&self, maps: &[Cascade; CASCADES], side: u32, casts: &mut [Vec<Cast>; CASCADES]) {
        for item in self.items.iter().filter(|item| item.casts) {
            let place = [0, 1, 2].map(|i| (item.low[i] + item.high[i]) / 2.0);
            let across = [0, 1, 2].map(|i| item.high[i] - item.low[i]);
            let radius = 0.5 * across.iter().map(|n| n * n).sum::<f32>().sqrt();
            // What moves or reshapes the shadow; the look only where it cuts.
            let cut = (item.variant.pass == Pass::Cut).then_some(item.look);
            let placed = &item.instance[..15];
            let bits: Vec<u32> = placed.iter().map(|n| n.to_bits()).collect();
            let key = hash((item.mesh, cut, bits));
            shadow::cast_into(maps, side, key, place, radius, casts);
        }
    }

    /// A key of the meshes that cast a shadow within `range` of `middle`: which they
    /// are and where.
    pub fn cast_key(&self, middle: [f32; 3], range: f32) -> u64 {
        let near = self.items.iter().filter(|item| {
            let off = [0, 1, 2].map(|i| {
                let held = middle[i].clamp(item.low[i], item.high[i]);
                held - middle[i]
            });
            item.casts && off.iter().map(|n| n * n).sum::<f32>() <= range * range
        });
        near.fold(0, |key, item| {
            let bits: Vec<u32> = item.instance[..15].iter().map(|n| n.to_bits()).collect();
            hash((key, item.mesh, bits))
        })
    }

    /// The meshes on the device by number: those as they were made and those bent.
    fn by_number(&self) -> HashMap<u32, &HeldMesh> {
        let made = self.meshes.values().flatten();
        let bent = self.bent.values().map(|(held, _)| held);
        made.chain(bent).map(|held| (held.id, held)).collect()
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        draws: &[Draw],
        pipeline: impl Fn(Variant) -> Option<wgpu::RenderPipeline>,
    ) -> bool {
        if draws.is_empty() {
            return true;
        }
        let meshes = self.by_number();
        let mut whole = true;
        let mut set: Option<(Variant, bool)> = None;
        let mut bound = (None, None);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for draw in draws {
            if set.map(|(variant, _)| variant) != Some(draw.variant) {
                let made = pipeline(draw.variant);
                whole &= made.is_some();
                if let Some(made) = &made {
                    pass.set_pipeline(made);
                }
                set = Some((draw.variant, made.is_some()));
            }
            let (Some((_, true)), Some(mesh), Some(group)) = (
                set,
                meshes.get(&draw.mesh),
                self.groups.get(draw.look as usize),
            ) else {
                continue;
            };
            if bound.0 != Some(draw.mesh) {
                bound.0 = Some(draw.mesh);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            }
            if bound.1 != Some(draw.look) {
                bound.1 = Some(draw.look);
                pass.set_bind_group(1, group, &[]);
            }
            pass.draw_indexed(0..mesh.count, 0, draw.instances.clone());
        }
        whole
    }

    /// Draws into a shadow map the meshes that can cast into what `to_map` maps to its
    /// clip space. The pass has the map's group bound at 0.
    pub fn cast(&self, pass: &mut wgpu::RenderPass<'_>, to_map: &crate::math::Mat4) {
        let Some(shadow) = self.shadow.get() else {
            return;
        };
        let sides = Sides::new(to_map);
        let draws = self.draws(|item| item.casts && sides.hold(item.low, item.high));
        self.draw(pass, &draws, |variant| {
            let cut = usize::from(variant.pass == Pass::Cut);
            Some(shadow[cut][usize::from(variant.double_sided)].clone())
        });
    }

    fn pipeline_for(&self, variant: Variant) -> Option<wgpu::RenderPipeline> {
        self.pipelines.get(&variant)?.made.get().cloned()
    }

    /// Draws the solid meshes in view, and says whether each there was a pipeline for.
    /// The pass has the globals bound at 0 and the sky at 2; this binds its own images
    /// at 1.
    pub fn draw_solid(&self, pass: &mut wgpu::RenderPass<'_>, view: &crate::math::Mat4) -> bool {
        let sides = Sides::new(view);
        let draws =
            self.draws(|item| item.variant.pass != Pass::Clear && sides.hold(item.low, item.high));
        self.draw(pass, &draws, |variant| self.pipeline_for(variant))
    }

    /// The boxes round the marked meshes that can be in view.
    pub fn marked(&self, sides: &Sides) -> Vec<([f32; 3], [f32; 3])> {
        let marked = self.items.iter().filter(|item| item.mark != 0);
        marked
            .filter(|item| sides.hold(item.low, item.high))
            .map(|item| (item.low, item.high))
            .collect()
    }

    /// Draws the marked meshes in view with `pipelines`, one sided and both, which read
    /// [`mark_buffers`]. The pass has what they need bound but the images, at 1.
    pub fn draw_marked(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &crate::math::Mat4,
        pipelines: &[wgpu::RenderPipeline; 2],
    ) {
        let sides = Sides::new(view);
        let draws = self.draws(|item| item.mark != 0 && sides.hold(item.low, item.high));
        self.draw(pass, &draws, |variant| {
            Some(pipelines[usize::from(variant.double_sided)].clone())
        });
    }

    /// Draws the mesh of one block of the frame that can be seen through.
    pub fn draw_clear(&self, pass: &mut wgpu::RenderPass<'_>, block: usize) -> bool {
        let draws = self.draws(|item| item.block == block);
        self.draw(pass, &draws, |variant| self.pipeline_for(variant))
    }
}
