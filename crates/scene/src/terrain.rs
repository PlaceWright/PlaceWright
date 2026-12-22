//! A place's voxel terrain, read into what the renderer draws.
//!
//! Meshing takes a while, so a [`TerrainCache`] keeps the mesh and makes again only
//! the chunks whose mesh the terrain's grid says changed, or whose detail the camera's
//! distance changed, a few at a time, nearest the camera first. A host with a clock
//! gives each read a budget instead, so a large terrain is first meshed over many
//! frames. Everything else is read each frame.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use placewright_core::{DataModel, EnumKey, InstanceId, Value};
use placewright_render::{
    Color, Detail, Grass, Terrain, TerrainChunk, TerrainImage, TerrainMaterial, TerrainMesh,
    TerrainTriangles, Water, DEFAULT_MATERIALS, DEFAULT_TILE_STUDS, TERRAIN_MATERIALS,
};
use placewright_terrain::{
    Grid, Live, Material, Mesh, Mesher, Slot, Slots, CHUNK_STUDS, FREED_COLOR, SLOTS,
};

/// The most chunks meshed again in one read, once a terrain has some mesh. A chunk
/// takes about a quarter of a millisecond.
pub const CHUNKS_PER_READ: usize = 16;

/// How far past a distance of [`Detail::coarse_terrain`] a chunk must go before its detail
/// changes, either way, so one at the boundary does not change back and forth.
pub const DETAIL_MARGIN: f32 = 32.0;

/// How far the camera moves, in studs, before each chunk's detail is looked at again.
const LOOK_AGAIN: f32 = 8.0;

/// The level of detail for a chunk at a distance from the camera, given the one it has
/// now: 0 for its full mesh, 1 to 3 for less, each past its distance in `coarse`,
/// measured to the nearest point of the chunk's box. A chunk with none yet gets the
/// plain one.
pub fn detail_level(distance: f32, now: Option<u8>, coarse: [f32; 3]) -> u8 {
    let past = |margin: f32| {
        coarse
            .iter()
            .filter(|&&from| distance > from + margin)
            .count() as u8
    };
    match now {
        None => past(0.0),
        Some(now) => now.clamp(past(DETAIL_MARGIN), past(-DETAIL_MARGIN)),
    }
}

/// How far a chunk's box is from a point, in studs: 0 inside it.
fn distance_to(at: [i32; 3], eye: [f32; 3]) -> f32 {
    (0..3)
        .map(|a| {
            let low = at[a] as f32 * CHUNK_STUDS;
            (low - eye[a])
                .max(eye[a] - low - CHUNK_STUDS)
                .max(0.0)
                .powi(2)
        })
        .sum::<f32>()
        .sqrt()
}

/// The content id of a terrain material's image in the engine's pack:
/// `placewright://terrain/` and the lower-case name of its `Enum.Material` item, such
/// as `placewright://terrain/grass`.
pub fn image_id(material: &str) -> String {
    format!("placewright://terrain/{}", material.to_ascii_lowercase())
}

/// The content id of a terrain material's normal map in the engine's pack: its
/// [`image_id`] and `-normal`.
pub fn normal_id(material: &str) -> String {
    format!("{}-normal", image_id(material))
}

/// The content id of a terrain material's roughness map in the engine's pack: its
/// [`image_id`] and `-roughness`.
pub fn roughness_id(material: &str) -> String {
    format!("{}-roughness", image_id(material))
}

/// The default materials whose steep faces show another image, as in Studio, by their
/// `Enum.Material` names.
const SIDES: [(&str, Side); 8] = [
    ("Grass", Side::new("grass-side", true)),
    ("LeafyGrass", Side::new("grass-side", true)),
    ("Sand", Side::new("sand-side", false)),
    ("Glacier", Side::new("glacier-side", true)),
    ("Sandstone", Side::new("sandstone-side", false)),
    ("Asphalt", Side::new("asphalt-side", false)),
    ("Ice", Side::new("ice-side", false)),
    ("Pavement", Side::new("pavement-side", false)),
];

/// The image a default material shows on its steep faces.
struct Side {
    /// Its name, in place of a material's in [`image_id`] and its maps' ids.
    image: &'static str,
    /// Whether what faces down shows it too, in place of the top's.
    under: bool,
}

impl Side {
    const fn new(image: &'static str, under: bool) -> Side {
        Side { image, under }
    }
}

/// The names of the images the default materials show on their steep faces, each once:
/// what [`image_id`], [`normal_id`] and [`roughness_id`] make their ids from.
pub fn side_names() -> impl Iterator<Item = &'static str> {
    SIDES
        .iter()
        .enumerate()
        .filter(|(i, (_, side))| SIDES[..*i].iter().all(|(_, was)| was.image != side.image))
        .map(|(_, (_, side))| side.image)
}

/// The names of the solid terrain materials, in the order of `Terrain.MaterialColors`.
pub fn material_names() -> impl Iterator<Item = &'static str> {
    Material::solids().map(Material::name)
}

/// Keeps a terrain's mesh between frames, and follows its grid.
pub struct TerrainCache {
    /// The `Terrain` followed and its grid.
    live: Option<(InstanceId, Rc<RefCell<Live>>)>,
    /// The grid's revision whose changes are in `mesh` or `waiting`.
    revision: u64,
    /// The chunks to mesh again: their mesh changed, or their detail is to.
    waiting: BTreeSet<[i32; 3]>,
    /// Every chunk that has had a mesh, with the level of detail of the one in `mesh`,
    /// or `None` for one not meshed yet.
    levels: HashMap<[i32; 3], Option<u8>>,
    /// Where the camera was when each chunk's detail was last looked at.
    looked_from: Option<[f32; 3]>,
    /// How far off chunks are meshed with less detail.
    coarse: [f32; 3],
    mesh: Rc<TerrainMesh>,
    mesher: Mesher,
    /// What went wrong reading the grid, until it is taken.
    warning: Option<String>,
    /// How many chunks have been meshed, for tests.
    made: u64,
}

impl Default for TerrainCache {
    fn default() -> TerrainCache {
        TerrainCache {
            live: None,
            revision: 0,
            waiting: BTreeSet::new(),
            levels: HashMap::new(),
            looked_from: None,
            coarse: Detail::FULL.coarse_terrain,
            mesh: Default::default(),
            mesher: Mesher::default(),
            warning: None,
            made: 0,
        }
    }
}

impl TerrainCache {
    pub fn new() -> TerrainCache {
        TerrainCache::default()
    }

    /// Meshes far chunks with less detail as `detail` says, from the next read on. The
    /// chunks a change asks to mesh again wait their turn as any others do.
    pub fn set_detail(&mut self, detail: &Detail) {
        if self.coarse != detail.coarse_terrain {
            self.coarse = detail.coarse_terrain;
            self.looked_from = None;
        }
    }

    /// The terrain under `Workspace`, if there is any to draw: its mesh, its materials'
    /// images and `MaterialColors`, and its water's look.
    ///
    /// The first read meshes the whole grid, as does a read while there is no mesh at
    /// all, each chunk at the detail its distance from the camera asks for. After that
    /// a read meshes again at most [`CHUNKS_PER_READ`] of the chunks whose mesh changed
    /// or whose detail is to change, those nearest the camera first, and leaves the
    /// rest to the reads after it. A chunk's old mesh is drawn until then.
    pub fn read(&mut self, model: &DataModel) -> Option<Terrain> {
        self.read_as(model, None)
    }

    /// As [`read`](Self::read), but meshing the chunks that wait, the first read's
    /// too, nearest the camera first, for as long as `more` says so, asked before each
    /// chunk; the rest wait for the reads after it, and [`waiting`](Self::waiting)
    /// counts them. A chunk not meshed yet is not drawn. A host spreads a large
    /// terrain over its frames this way, under a budget of its own clock.
    pub fn read_within(
        &mut self,
        model: &DataModel,
        more: &mut dyn FnMut() -> bool,
    ) -> Option<Terrain> {
        self.read_as(model, Some(more))
    }

    fn read_as(
        &mut self,
        model: &DataModel,
        more: Option<&mut dyn FnMut() -> bool>,
    ) -> Option<Terrain> {
        let workspace = model.service("Workspace")?;
        let id = model
            .find_first_child_of_class(workspace, "Terrain")
            .ok()??;
        let live = model.attached::<RefCell<Live>>(id).ok()?;
        if !matches!(&self.live, Some((was, kept)) if *was == id && Rc::ptr_eq(kept, &live)) {
            self.live = Some((id, Rc::clone(&live)));
            self.revision = 0;
            self.waiting.clear();
            self.levels.clear();
            self.looked_from = None;
            self.mesh = Rc::new(TerrainMesh::new());
        }
        let bytes = match model.get(id, "SmoothGrid") {
            Ok(Value::Bytes(bytes)) => bytes,
            _ => Rc::from(&[][..]),
        };
        let stored_slots = match model.get(id, "Materials") {
            Ok(Value::Bytes(bytes)) => bytes,
            _ => Rc::from(&[][..]),
        };
        {
            let mut live = live.borrow_mut();
            live.sync(&bytes);
            if let Some(error) = live.take_error() {
                self.warning = Some(format!("cannot read the terrain: {error}"));
            }
            live.sync_slots(&stored_slots, || material_colors(model, id));
            if let Some(error) = live.take_slots_error() {
                self.warning = Some(format!("cannot read the terrain's material slots: {error}"));
            }
        }
        let camera = crate::camera(model).map_or([0.0; 3], |camera| camera.transform.position);
        self.follow(live.borrow().grid(), camera, more);
        if self.mesh.is_empty() {
            return None;
        }
        let materials = materials(model, live.borrow().slots());
        Some(Terrain {
            mesh: Rc::clone(&self.mesh),
            materials,
            water: water(model, id),
            grass: grass(model, id),
        })
    }

    /// Takes in the chunks of `grid` whose mesh changed since the last read, and those
    /// whose detail `eye` now asks to change, and meshes as many of those waiting as
    /// this read may, nearest `eye` first: while `more` says so, if it is given, else
    /// all of them with no mesh yet and [`CHUNKS_PER_READ`] after.
    fn follow(&mut self, grid: &Grid, eye: [f32; 3], more: Option<&mut dyn FnMut() -> bool>) {
        let now = grid.revision();
        let mut grown = false;
        for at in grid.meshes_changed_since(self.revision) {
            if let std::collections::hash_map::Entry::Vacant(entry) = self.levels.entry(at) {
                entry.insert(None);
                grown = true;
            }
            self.waiting.insert(at);
        }
        // A mesh with less detail is made from voxels further out than the grid's
        // record of changed meshes reaches, as far as the chunks touching it.
        for changed in grid.changed_since(self.revision) {
            for slot in 0..27 {
                let near = [slot % 3 - 1, slot / 9 - 1, (slot / 3) % 3 - 1];
                let at: [i32; 3] = std::array::from_fn(|a| changed[a] + near[a]);
                if matches!(self.levels.get(&at), Some(Some(level)) if *level > 0) {
                    self.waiting.insert(at);
                }
            }
        }
        self.revision = now;
        let moved = self.looked_from.is_none_or(|from| {
            (0..3).map(|a| (from[a] - eye[a]).powi(2)).sum::<f32>() > LOOK_AGAIN * LOOK_AGAIN
        });
        if moved || grown {
            self.looked_from = Some(eye);
            for (at, level) in &self.levels {
                if let Some(level) = *level {
                    if detail_level(distance_to(*at, eye), Some(level), self.coarse) != level {
                        self.waiting.insert(*at);
                    }
                }
            }
        }
        if self.waiting.is_empty() {
            return;
        }
        let away = |at: &[i32; 3]| -> f32 {
            (0..3)
                .map(|a| ((at[a] as f32 + 0.5) * CHUNK_STUDS - eye[a]).powi(2))
                .sum()
        };
        let nearest = |a: &[i32; 3], b: &[i32; 3]| away(a).total_cmp(&away(b)).then(a.cmp(b));
        let mut waiting: Vec<_> = self.waiting.iter().copied().collect();
        let mut more: Box<dyn FnMut() -> bool + '_> = match more {
            Some(more) => {
                // Asked once before the chunks are put in order, which a read with no
                // budget left need not do; the answer stands for the first chunk.
                if !more() {
                    return;
                }
                // A distance is never below zero, so its bits are in its order.
                waiting.sort_by_cached_key(|at| (away(at).to_bits(), *at));
                let mut first = true;
                Box::new(move || std::mem::take(&mut first) || more())
            }
            None if self.mesh.is_empty() || waiting.len() <= CHUNKS_PER_READ => Box::new(|| true),
            None => {
                waiting.select_nth_unstable_by(CHUNKS_PER_READ - 1, nearest);
                waiting.truncate(CHUNKS_PER_READ);
                Box::new(|| true)
            }
        };
        // The renderer keeps no hold on the mesh between frames, so this changes it in
        // place rather than copying it.
        let mesh = Rc::make_mut(&mut self.mesh);
        for at in waiting {
            if !more() {
                break;
            }
            self.waiting.remove(&at);
            let had = self.levels.get(&at).copied().flatten();
            let level = detail_level(distance_to(at, eye), had, self.coarse);
            self.levels.insert(at, Some(level));
            let made = self.mesher.mesh_coarse(grid, at, level);
            mesh.set(
                at,
                TerrainChunk {
                    solid: triangles(made.solid),
                    water: triangles(made.water),
                    level,
                },
            );
            self.made += 1;
        }
    }

    /// What went wrong reading the terrain, once.
    pub fn take_warning(&mut self) -> Option<String> {
        self.warning.take()
    }

    /// How many chunks have been meshed, in all.
    pub fn meshed(&self) -> u64 {
        self.made
    }

    /// How many chunks wait to be meshed again.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The level of detail of the mesh drawn for a chunk: 0 for its full mesh, 1 to 3
    /// for less. `None` for a chunk not meshed.
    pub fn level(&self, at: [i32; 3]) -> Option<u8> {
        self.levels.get(&at).copied().flatten()
    }
}

/// A material's number for the renderer: its slot less two, or one past the last for
/// water and air.
fn number(material: Material) -> u8 {
    match material.0 {
        slot @ 2..=63 => slot - 2,
        _ => TERRAIN_MATERIALS as u8,
    }
}

fn triangles(mesh: Mesh) -> TerrainTriangles {
    TerrainTriangles {
        positions: mesh.positions,
        normals: mesh.normals,
        ups: mesh.ups,
        materials: mesh.materials.into_iter().map(number).collect(),
        indices: mesh.indices,
        triangle_materials: mesh.triangle_materials.into_iter().map(number).collect(),
    }
}

/// `Terrain.MaterialColors` as bytes, grass to pavement. The tree holds it as a value
/// the core does not decode, whose bytes are six nobody reads, then a red, green and
/// blue byte for each solid material from grass to pavement. `None` for a place that
/// holds none, or too few bytes.
fn material_colors(model: &DataModel, id: InstanceId) -> Option<[[u8; 3]; DEFAULT_MATERIALS]> {
    let bytes = match model.get(id, "MaterialColors") {
        Ok(Value::Other(other)) => placewright_classdata::wire::encode_other(&other)?,
        Ok(Value::Bytes(bytes)) => bytes.to_vec(),
        _ => return None,
    };
    let triples = bytes.get(6..6 + 3 * DEFAULT_MATERIALS)?;
    let mut colors = [[0; 3]; DEFAULT_MATERIALS];
    for (color, rgb) in colors.iter_mut().zip(triples.chunks_exact(3)) {
        *color = [rgb[0], rgb[1], rgb[2]];
    }
    Some(colors)
}

fn color(rgb: [u8; 3]) -> Color {
    Color::new(
        f32::from(rgb[0]) / 255.0,
        f32::from(rgb[1]) / 255.0,
        f32::from(rgb[2]) / 255.0,
    )
}

/// How each slot from 2 to 63 is drawn, by its number less two.
///
/// A slot set is its base material's images tinted by its colour, with another on steep
/// faces where the material has one in [`SIDES`], unless it names a
/// `MaterialVariant`, or names none and its base material is overridden in
/// `MaterialService`: then the variant's images. A freed slot, or one never set, is
/// bright purple.
fn materials(model: &DataModel, slots: &Slots) -> Vec<TerrainMaterial> {
    let purple = TerrainMaterial::colour_alone(color(FREED_COLOR), 0);
    (2..SLOTS as u8)
        .map(|slot| match slots.slot(slot) {
            Slot::Set(look) => {
                let base = look.base.color_index().unwrap_or(0) as u8;
                let number = look.base.enum_value();
                let variant = if look.variant.is_empty() {
                    base_override(model, number)
                } else {
                    find_variant(model, number, &look.variant)
                };
                let name = look.base.name();
                let image = |name: &str| {
                    TerrainImage::new(image_id(name), DEFAULT_TILE_STUDS)
                        .with_maps(normal_id(name), roughness_id(name))
                };
                let mut plain = TerrainMaterial::colour_alone(color(look.color), base);
                plain.side = Some(image(name));
                if let Some((_, side)) = SIDES.iter().find(|(of, _)| *of == name) {
                    plain.top = plain.side.replace(image(side.image));
                    if !side.under {
                        plain.bottom = plain.top.clone();
                    }
                }
                match variant {
                    Some(variant) => from_variant(model, variant, plain),
                    None => plain,
                }
            }
            _ => purple.clone(),
        })
        .collect()
}

/// A material drawn with a `MaterialVariant`'s images: its colour map at its
/// `StudsPerTile` on every face, and a `TerrainDetail` under it in place of that on the
/// face it names. A face with no colour map keeps the base material's image.
fn from_variant(model: &DataModel, variant: InstanceId, plain: TerrainMaterial) -> TerrainMaterial {
    let mut drawn = plain;
    if let Some(image) = variant_image(model, variant) {
        drawn.side = Some(image);
        drawn.top = None;
        drawn.bottom = None;
    }
    let plain = drawn.clone();
    let mut side_set = false;
    let (mut top_set, mut bottom_set) = (false, false);
    let details = model.children(variant).unwrap_or_default();
    for detail in details {
        if !model.is_a(detail, "TerrainDetail").unwrap_or(false) {
            continue;
        }
        let Some(image) = variant_image(model, detail) else {
            continue;
        };
        let face = match model.get(detail, "Face") {
            Ok(Value::Enum(item)) => model
                .class_db()
                .enum_item("TerrainFace", EnumKey::Number(item.value))
                .map(|item| item.name.clone()),
            _ => None,
        };
        // Only one of several for a face is used, as in Studio: the first.
        match face.as_deref() {
            Some("Top") if !top_set => {
                drawn.top = Some(image);
                top_set = true;
            }
            Some("Bottom") if !bottom_set => {
                drawn.bottom = Some(image);
                bottom_set = true;
            }
            Some("Side") if !side_set => {
                drawn.side = Some(image);
                side_set = true;
            }
            _ => {}
        }
    }
    // A detail of the sides' own leaves the other faces as they were.
    if side_set {
        drawn.top = drawn.top.or_else(|| plain.side.clone());
        drawn.bottom = drawn.bottom.or(plain.side);
    }
    drawn
}

/// The colour map of a `MaterialVariant` or `TerrainDetail`, at its `StudsPerTile`.
fn variant_image(model: &DataModel, id: InstanceId) -> Option<TerrainImage> {
    let name: Rc<str> = match model.get(id, "ColorMapContent") {
        Ok(Value::Content(Some(name))) if !name.is_empty() => name,
        _ => match model.get(id, "ColorMap") {
            Ok(Value::String(name)) if !name.is_empty() => name,
            _ => return None,
        },
    };
    let studs = match model.get(id, "StudsPerTile") {
        Ok(Value::Number(n)) if n > 0.0 => n as f32,
        _ => 10.0,
    };
    Some(TerrainImage::new(name, studs))
}

/// The `MaterialVariant` that overrides a base material, by the number of its
/// `Enum.Material` item: the one `MaterialService`'s property for the material names,
/// such as `GrassName`, if there is one of that name and base material.
pub fn base_override(model: &DataModel, base: u32) -> Option<InstanceId> {
    let service = model.service("MaterialService")?;
    let item = model
        .class_db()
        .enum_item("Material", EnumKey::Number(base))?;
    let name = match model.get(service, &format!("{}Name", item.name)) {
        Ok(Value::String(name)) => name,
        _ => return None,
    };
    find_variant(model, base, &name)
}

/// The `MaterialVariant` of a name and base material under `MaterialService`: the
/// first found, as Studio uses only one of several alike.
pub fn find_variant(model: &DataModel, base: u32, name: &str) -> Option<InstanceId> {
    if name.is_empty() {
        return None;
    }
    let service = model.service("MaterialService")?;
    model.descendants(service).ok()?.into_iter().find(|&id| {
        model.is_a(id, "MaterialVariant").unwrap_or(false)
            && model.name(id).is_ok_and(|n| &*n == name)
            && matches!(model.get(id, "BaseMaterial"), Ok(Value::Enum(item)) if item.value == base)
    })
}

/// The terrain's grass, or `None` where `Decoration` is off: `GrassLength`, held to
/// 0.1 to 1, and `Workspace.GlobalWind`.
pub fn grass(model: &DataModel, id: InstanceId) -> Option<Grass> {
    if model.get(id, "Decoration") == Ok(Value::Bool(false)) {
        return None;
    }
    let plain = Grass::default();
    let length = match model.get(id, "GrassLength") {
        Ok(Value::Number(n)) => n as f32,
        Ok(Value::Int(n)) => n as f32,
        _ => plain.length,
    };
    let wind = model
        .service("Workspace")
        .and_then(|workspace| match model.get(workspace, "GlobalWind") {
            Ok(Value::Vector3(wind)) => Some(wind),
            _ => None,
        })
        .filter(|wind| wind.iter().all(|c| c.is_finite()))
        .unwrap_or(plain.wind);
    Some(Grass {
        length: if length.is_finite() {
            length.clamp(0.1, 1.0)
        } else {
            plain.length
        },
        wind,
    })
}

fn water(model: &DataModel, id: InstanceId) -> Water {
    let plain = Water::default();
    let number = |name: &str, otherwise: f32| match model.get(id, name) {
        Ok(Value::Number(n)) => n as f32,
        Ok(Value::Int(n)) => n as f32,
        _ => otherwise,
    };
    Water {
        color: match model.get(id, "WaterColor") {
            Ok(Value::Color3([r, g, b])) => Color::new(r, g, b),
            _ => plain.color,
        },
        transparency: number("WaterTransparency", plain.transparency),
        reflectance: number("WaterReflectance", plain.reflectance),
        wave_size: number("WaterWaveSize", plain.wave_size),
        wave_speed: number("WaterWaveSpeed", plain.wave_speed),
    }
}
