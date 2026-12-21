//! A place's voxel terrain, read into what the renderer draws.
//!
//! Meshing takes a while, so a [`TerrainCache`] keeps the mesh and makes again only
//! the chunks whose mesh the terrain's grid says changed, a few at a time, nearest the
//! camera first. Everything else is read each frame.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{
    Color, Terrain, TerrainChunk, TerrainMaterial, TerrainMesh, TerrainTriangles, Water,
    DEFAULT_TERRAIN_COLORS, TERRAIN_MATERIALS,
};
use placewright_terrain::{Grid, Live, Material, Mesh, Mesher, CHUNK_STUDS};

/// The most chunks meshed again in one read, once a terrain has some mesh. A chunk
/// takes about a quarter of a millisecond.
pub const CHUNKS_PER_READ: usize = 16;

/// The content id of a terrain material's image in the engine's pack:
/// `placewright://terrain/` and the lower-case name of its `Enum.Material` item, such
/// as `placewright://terrain/grass`.
pub fn image_id(material: &str) -> String {
    format!("placewright://terrain/{}", material.to_ascii_lowercase())
}

/// The names of the solid terrain materials, in the order of `Terrain.MaterialColors`.
pub fn material_names() -> impl Iterator<Item = &'static str> {
    Material::solids().map(Material::name)
}

/// Keeps a terrain's mesh between frames, and follows its grid.
#[derive(Default)]
pub struct TerrainCache {
    /// The `Terrain` followed and its grid.
    live: Option<(InstanceId, Rc<RefCell<Live>>)>,
    /// The grid's revision whose changes are in `mesh` or `waiting`.
    revision: u64,
    /// The chunks whose mesh changed and is not made again yet.
    waiting: BTreeSet<[i32; 3]>,
    mesh: Rc<TerrainMesh>,
    mesher: Mesher,
    /// What went wrong reading the grid, until it is taken.
    warning: Option<String>,
    /// How many chunks have been meshed, for tests.
    made: u64,
}

impl TerrainCache {
    pub fn new() -> TerrainCache {
        TerrainCache::default()
    }

    /// The terrain under `Workspace`, if there is any to draw: its mesh, its materials'
    /// images and `MaterialColors`, and its water's look.
    ///
    /// The first read meshes the whole grid, as does a read while there is no mesh at
    /// all. After that a read meshes again at most [`CHUNKS_PER_READ`] of the chunks
    /// whose mesh changed, those nearest the camera first, and leaves the rest to the
    /// reads after it.
    pub fn read(&mut self, model: &DataModel) -> Option<Terrain> {
        let workspace = model.service("Workspace")?;
        let id = model
            .find_first_child_of_class(workspace, "Terrain")
            .ok()??;
        let live = model.attached::<RefCell<Live>>(id).ok()?;
        if !matches!(&self.live, Some((was, kept)) if *was == id && Rc::ptr_eq(kept, &live)) {
            self.live = Some((id, Rc::clone(&live)));
            self.revision = 0;
            self.waiting.clear();
            self.mesh = Rc::new(TerrainMesh::new());
        }
        let bytes = match model.get(id, "SmoothGrid") {
            Ok(Value::Bytes(bytes)) => bytes,
            _ => Rc::from(&[][..]),
        };
        {
            let mut live = live.borrow_mut();
            live.sync(&bytes);
            if let Some(error) = live.take_error() {
                self.warning = Some(format!("cannot read the terrain: {error}"));
            }
        }
        let camera = crate::camera(model).map_or([0.0; 3], |camera| camera.transform.position);
        self.follow(live.borrow().grid(), camera);
        if self.mesh.is_empty() {
            return None;
        }
        let colors = material_colors(model, id);
        Some(Terrain {
            mesh: Rc::clone(&self.mesh),
            materials: material_names()
                .zip(colors)
                .map(|(name, color)| TerrainMaterial {
                    image: image_id(name).into(),
                    color,
                })
                .collect(),
            water: water(model, id),
        })
    }

    /// Takes in the chunks of `grid` whose mesh changed since the last read, and meshes
    /// as many of those waiting as this read may, nearest `eye` first.
    fn follow(&mut self, grid: &Grid, eye: [f32; 3]) {
        let now = grid.revision();
        self.waiting
            .extend(grid.meshes_changed_since(self.revision));
        self.revision = now;
        if self.waiting.is_empty() {
            return;
        }
        let chosen: Vec<[i32; 3]> = if self.mesh.is_empty() || self.waiting.len() <= CHUNKS_PER_READ
        {
            std::mem::take(&mut self.waiting).into_iter().collect()
        } else {
            let away = |at: &[i32; 3]| -> f32 {
                (0..3)
                    .map(|a| ((at[a] as f32 + 0.5) * CHUNK_STUDS - eye[a]).powi(2))
                    .sum()
            };
            let mut waiting: Vec<_> = self.waiting.iter().copied().collect();
            waiting.select_nth_unstable_by(CHUNKS_PER_READ - 1, |a, b| {
                away(a).total_cmp(&away(b)).then(a.cmp(b))
            });
            waiting.truncate(CHUNKS_PER_READ);
            for at in &waiting {
                self.waiting.remove(at);
            }
            waiting
        };
        // The renderer keeps no hold on the mesh between frames, so this changes it in
        // place rather than copying it.
        let mesh = Rc::make_mut(&mut self.mesh);
        for at in chosen {
            let made = self.mesher.mesh(grid, at);
            mesh.set(
                at,
                TerrainChunk {
                    solid: triangles(made.solid),
                    water: triangles(made.water),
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
}

/// A material's number for the renderer: its place in `MaterialColors`, or one past
/// the last for water and air.
fn number(material: Material) -> u8 {
    material
        .color_index()
        .map_or(TERRAIN_MATERIALS as u8, |i| i as u8)
}

fn triangles(mesh: Mesh) -> TerrainTriangles {
    TerrainTriangles {
        positions: mesh.positions,
        normals: mesh.normals,
        materials: mesh.materials.into_iter().map(number).collect(),
        indices: mesh.indices,
        triangle_materials: mesh.triangle_materials.into_iter().map(number).collect(),
    }
}

/// `Terrain.MaterialColors`. The tree holds it as a value the core does not decode,
/// whose bytes are six nobody reads, then a red, green and blue byte for each solid
/// material from grass to pavement. A place that holds none, or too few bytes, has
/// the defaults.
fn material_colors(model: &DataModel, id: InstanceId) -> [Color; TERRAIN_MATERIALS] {
    let mut colors = DEFAULT_TERRAIN_COLORS;
    let bytes = match model.get(id, "MaterialColors") {
        Ok(Value::Other(other)) => placewright_classdata::wire::encode_other(&other),
        Ok(Value::Bytes(bytes)) => Some(bytes.to_vec()),
        _ => None,
    };
    let Some(bytes) = bytes else {
        return colors;
    };
    let Some(triples) = bytes.get(6..6 + 3 * TERRAIN_MATERIALS) else {
        return colors;
    };
    for (color, rgb) in colors.iter_mut().zip(triples.chunks_exact(3)) {
        *color = Color::new(
            f32::from(rgb[0]) / 255.0,
            f32::from(rgb[1]) / 255.0,
            f32::from(rgb[2]) / 255.0,
        );
    }
    colors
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
