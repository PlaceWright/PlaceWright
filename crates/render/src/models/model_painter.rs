//! Draws custom meshes: each mesh and each image of one is on the device once, however
//! many parts show it, and parts that show the same mesh under the same images are
//! drawn together.

use std::collections::HashMap;
use std::rc::Rc;

use crate::device::faults::{shader, Faults};
use crate::device::later::{Later, Runner};
use crate::device::make::{group_layout, image_entry, pipeline_layout, sampler_entry};
use crate::math::{Mat4, Sides};
use crate::models::held::{hold_map, hold_mesh, HeldMesh};
use crate::models::model_pipelines::{
    instance_buffer, shadow_pipelines, Maker, Pass, Pipeline, Variant,
};
use crate::models::model_plan::{Draw, Item};
use crate::parts::material::has_pattern;
use crate::{AlphaMode, Block, MapKind, Material, Model, ModelMap, ModelMesh, Skin};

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

/// The images bound for one look, by name; `None` where there is none to show.
pub(super) type Look = [Option<(Rc<str>, MapKind)>; 4];

/// What the painter is made from.
pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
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
    pub(super) map_layout: wgpu::BindGroupLayout,
    pub(super) sampler: wgpu::Sampler,
    /// What stands for an image there is none of: white, a level normal, and white.
    pub(super) blanks: [wgpu::TextureView; 3],
    pub(super) meshes: HashMap<Rc<str>, Option<HeldMesh>>,
    /// Bent meshes, by their mesh and a key of the pose, with the frame last drawn in.
    pub(super) bent: HashMap<(u32, u64), (HeldMesh, u64)>,
    pub(super) maps: HashMap<(Rc<str>, MapKind), Option<wgpu::TextureView>>,
    pub(super) looks: HashMap<Look, u32>,
    pub(super) groups: Vec<wgpu::BindGroup>,
    pub(super) instances: wgpu::Buffer,
    pub(super) room: usize,
    pub(super) items: Vec<Item>,
    pub(super) next_mesh: u32,
    pub(super) frame: u64,
}

/// The images of a block's mesh, each with what it is held as.
pub(super) fn wanted<'a>(model: &'a Model, block: &Block) -> [Option<(&'a Rc<str>, MapKind)>; 4] {
    model
        .skin
        .as_ref()
        .map_or([None; 4], |skin| skin.maps(block.transparency))
}

impl ModelPainter {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, setup: Setup<'_>) -> ModelPainter {
        let entries = [
            image_entry(0),
            image_entry(1),
            image_entry(2),
            image_entry(3),
            sampler_entry(4),
        ];
        let map_layout = group_layout(device, "model images", &entries);
        let shadow = {
            let layout = pipeline_layout(device, "model shadow", &[setup.shadow, &map_layout]);
            let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
            let source = setup.shadow_source;
            Later::new(Box::new(move || {
                shadow_pipelines(&device, &layout, source, &faults)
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
                layout: pipeline_layout(
                    device,
                    "model",
                    &[setup.globals.0, &map_layout, setup.sky.0],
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
    pub(super) fn variant(&self, model: &Model, block: &Block) -> Variant {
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

    /// The layout of the images of one mesh.
    pub fn map_layout(&self) -> &wgpu::BindGroupLayout {
        &self.map_layout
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
    pub fn cast(&self, pass: &mut wgpu::RenderPass<'_>, to_map: &Mat4) {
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
    pub fn draw_solid(&self, pass: &mut wgpu::RenderPass<'_>, view: &Mat4) -> bool {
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
        view: &Mat4,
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
