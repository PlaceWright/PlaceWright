//! Laying out a frame's meshes: which are drawn, bent and bound how, and what they
//! cast shadows into.

use std::collections::hash_map::Entry;
use std::hash::{Hash, Hasher};
use std::ops::Range;

use crate::device::make::{bind, bytes};
use crate::lighting::shadow::{self, Cascade, Cast, CASCADES};
use crate::math;
use crate::models::held::hold_mesh;
use crate::models::model_painter::{wanted, Look, ModelPainter, Stand};
use crate::models::model_pipelines::{instance_buffer, Pass, Variant, INSTANCE_FLOATS};
use crate::{AlphaMode, Block, Color, Fit, Material, Model, ModelMesh};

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

/// One part's mesh in a frame.
pub(super) struct Item {
    pub(super) variant: Variant,
    mesh: u32,
    look: u32,
    /// Its place among the frame's blocks.
    pub(super) block: usize,
    /// The box round it in the world.
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
    pub(super) casts: bool,
    /// The mark of the highlight it is in, or 0.
    pub(super) mark: u32,
    instance: [f32; INSTANCE_FLOATS],
}

/// One call to the device.
pub(super) struct Draw {
    pub(super) variant: Variant,
    pub(super) mesh: u32,
    pub(super) look: u32,
    pub(super) instances: Range<u32>,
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

impl ModelPainter {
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
        let resources = views
            .map(wgpu::BindingResource::TextureView)
            .into_iter()
            .chain([wgpu::BindingResource::Sampler(&self.sampler)]);
        let group = bind(device, "model images", &self.map_layout, resources);
        let number = self.groups.len() as u32;
        self.groups.push(group);
        self.looks.insert(look, number);
        (number, flags)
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
            let bytes = bytes(items.iter().flat_map(|item| &item.instance));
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
        let whole = math::minus(high, low);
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
        let color = block.color.linear();
        let tint = skin.map_or(Color::WHITE, |skin| skin.tint).linear();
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
    pub(super) fn draws(&self, shown: impl Fn(&Item) -> bool) -> Vec<Draw> {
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
            let radius = 0.5 * math::away(item.high, item.low);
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
            item.casts && math::dot(off, off) <= range * range
        });
        near.fold(0, |key, item| {
            let bits: Vec<u32> = item.instance[..15].iter().map(|n| n.to_bits()).collect();
            hash((key, item.mesh, bits))
        })
    }
}
