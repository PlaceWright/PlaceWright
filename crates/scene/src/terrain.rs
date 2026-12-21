//! A place's voxel terrain, read into what the renderer draws.
//!
//! Meshing a terrain takes a while, so it is done only when `Terrain.SmoothGrid`
//! changes: a [`TerrainCache`] keeps the mesh made from the bytes it last read and
//! hands the same mesh over every frame until they change. Everything else is read
//! each frame.

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{
    Color, Terrain, TerrainChunk, TerrainMaterial, TerrainMesh, TerrainTriangles, Water,
    DEFAULT_TERRAIN_COLORS, TERRAIN_MATERIALS,
};
use placewright_terrain::{mesh_chunk, Grid, Material, Mesh};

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

/// Keeps a terrain's mesh between frames.
#[derive(Default)]
pub struct TerrainCache {
    /// The `SmoothGrid` the mesh was made from.
    bytes: Option<Rc<[u8]>>,
    mesh: Rc<TerrainMesh>,
    /// What went wrong reading the grid, until it is taken.
    warning: Option<String>,
    /// How many times a mesh has been made, for tests.
    made: u32,
}

impl TerrainCache {
    pub fn new() -> TerrainCache {
        TerrainCache::default()
    }

    /// The terrain under `Workspace`, if there is any to draw: its mesh, made anew only
    /// if `SmoothGrid` has changed since the last call, its materials' images and
    /// `MaterialColors`, and its water's look.
    pub fn read(&mut self, model: &DataModel) -> Option<Terrain> {
        let workspace = model.service("Workspace")?;
        let id = model
            .find_first_child_of_class(workspace, "Terrain")
            .ok()??;
        let bytes = match model.get(id, "SmoothGrid") {
            Ok(Value::Bytes(bytes)) => bytes,
            _ => Rc::from(&[][..]),
        };
        let same = self
            .bytes
            .as_ref()
            .is_some_and(|old| Rc::ptr_eq(old, &bytes) || **old == *bytes);
        if !same {
            self.mesh = Rc::new(match Grid::decode(&bytes) {
                Ok(grid) => mesh(&grid),
                Err(error) => {
                    self.warning = Some(format!("cannot read the terrain: {error}"));
                    TerrainMesh::default()
                }
            });
            self.made += 1;
        }
        self.bytes = Some(bytes);
        if self.mesh.chunks.is_empty() {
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

    /// What went wrong reading the terrain, once.
    pub fn take_warning(&mut self) -> Option<String> {
        self.warning.take()
    }

    /// How many times the terrain has been meshed.
    pub fn meshed(&self) -> u32 {
        self.made
    }
}

/// The mesh of a whole grid, chunk by chunk, leaving out chunks with nothing to draw.
pub fn mesh(grid: &Grid) -> TerrainMesh {
    let chunks = grid
        .meshed_chunks()
        .into_iter()
        .map(|at| mesh_chunk(grid, at))
        .filter(|chunk| !(chunk.solid.is_empty() && chunk.water.is_empty()))
        .map(|chunk| TerrainChunk {
            solid: triangles(chunk.solid),
            water: triangles(chunk.water),
        })
        .collect();
    TerrainMesh { chunks }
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
