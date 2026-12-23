//! The look of terrain's materials, and what the shader is told of them.

use std::rc::Rc;

use crate::terrain::Terrain;
use crate::Color;

/// How many materials terrain can draw: one for each slot from 2 to 63. A material is
/// numbered by its slot less two, so 0 is grass and 20 pavement, the defaults in the
/// order of `Terrain.MaterialColors`, and 21 to 61 the slots a place sets itself.
pub const TERRAIN_MATERIALS: usize = 62;

/// How many default materials there are, grass to pavement.
pub const DEFAULT_MATERIALS: usize = 21;

/// What `Terrain.MaterialColors` holds in a new place, in sRGB, from grass to pavement.
/// A material whose colour is this shows its image as it is; another colour tints it.
pub const DEFAULT_TERRAIN_COLORS: [Color; DEFAULT_MATERIALS] = {
    const fn c(r: u8, g: u8, b: u8) -> Color {
        Color::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
    }
    [
        c(111, 126, 62),  // Grass
        c(88, 89, 86),    // Slate
        c(152, 152, 152), // Concrete
        c(138, 97, 73),   // Brick
        c(207, 203, 167), // Sand
        c(172, 148, 108), // WoodPlanks
        c(99, 100, 102),  // Rock
        c(221, 228, 229), // Glacier
        c(235, 253, 255), // Snow
        c(148, 124, 95),  // Sandstone
        c(121, 112, 98),  // Mud
        c(75, 74, 74),    // Basalt
        c(140, 130, 104), // Ground
        c(255, 24, 67),   // CrackedLava
        c(80, 84, 84),    // Asphalt
        c(134, 134, 118), // Cobblestone
        c(204, 210, 223), // Ice
        c(106, 134, 64),  // LeafyGrass
        c(255, 255, 254), // Salt
        c(255, 243, 192), // Limestone
        c(143, 144, 135), // Pavement
    ]
};

/// An image laid over terrain, named as a surface names one, and how many studs one
/// tile of it spans, with the maps laid the same way over it, if it has them.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainImage {
    pub name: Rc<str>,
    pub studs: f32,
    /// How its surface faces at each pixel: red the share along the image's width,
    /// green up its height, blue out of it, each from -1 at 0 to 1 at 255.
    pub normal: Option<Rc<str>>,
    /// How rough its surface is at each pixel, from 0 at black to 1 at white.
    pub roughness: Option<Rc<str>>,
}

impl TerrainImage {
    pub fn new(name: impl Into<Rc<str>>, studs: f32) -> TerrainImage {
        TerrainImage {
            name: name.into(),
            studs,
            normal: None,
            roughness: None,
        }
    }

    /// The image with a normal map and a roughness map.
    pub fn with_maps(mut self, normal: impl Into<Rc<str>>, roughness: impl Into<Rc<str>>) -> Self {
        self.normal = Some(normal.into());
        self.roughness = Some(roughness.into());
        self
    }
}

/// How many studs one tile of a default material's image spans.
pub const DEFAULT_TILE_STUDS: f32 = 16.0;

/// One terrain material's look.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainMaterial {
    /// The image laid on the sides, and on the top and bottom unless they have their
    /// own. With none, the material is drawn in its colour alone. The top's is drawn on
    /// ground up to about 66 degrees steep, and the bottom's on what faces down, within
    /// about 53 degrees of straight.
    pub side: Option<TerrainImage>,
    pub top: Option<TerrainImage>,
    pub bottom: Option<TerrainImage>,
    /// The colour that tints the image. Its base material's colour in
    /// [`DEFAULT_TERRAIN_COLORS`] shows the image as it is.
    pub color: Color,
    /// The default material it is made of, 0 for grass to 20 for pavement: how rough it
    /// is where no map says, how much it varies far off, whether it glows, how far it
    /// reaches over another where they meet, and which colour shows its image as it is.
    pub base: u8,
}

impl TerrainMaterial {
    /// A material drawn with one image on every face, a tile to `studs`.
    pub fn plain(image: impl Into<Rc<str>>, studs: f32, color: Color, base: u8) -> Self {
        TerrainMaterial {
            side: Some(TerrainImage::new(image, studs)),
            top: None,
            bottom: None,
            color,
            base,
        }
    }

    /// A material drawn in its colour alone.
    pub fn colour_alone(color: Color, base: u8) -> Self {
        TerrainMaterial {
            side: None,
            top: None,
            bottom: None,
            color,
            base,
        }
    }

    /// The image of each face, the sides first, then the top and the bottom.
    pub fn faces(&self) -> [Option<&TerrainImage>; 3] {
        let side = self.side.as_ref();
        [
            side,
            self.top.as_ref().or(side),
            self.bottom.as_ref().or(side),
        ]
    }

    /// The names of the images it is drawn with, its maps included.
    pub fn images(&self) -> impl Iterator<Item = &Rc<str>> {
        self.colour_images().chain(self.maps())
    }

    /// The names of its colour images, without their maps.
    pub fn colour_images(&self) -> impl Iterator<Item = &Rc<str>> {
        [&self.side, &self.top, &self.bottom]
            .into_iter()
            .flatten()
            .map(|image| &image.name)
    }

    /// The names of its images' normal and roughness maps.
    pub fn maps(&self) -> impl Iterator<Item = &Rc<str>> {
        [&self.side, &self.top, &self.bottom]
            .into_iter()
            .flatten()
            .flat_map(|image| [&image.normal, &image.roughness])
            .flatten()
    }
}

/// How rough a default material is where its image has no roughness map, 0 to 1, grass
/// to pavement: ice is glassy, glacier a little less, and the rest matte, as their maps
/// have them on the whole.
const ROUGHNESS: [f32; DEFAULT_MATERIALS] = [
    0.9,  // Grass
    0.65, // Slate
    0.85, // Concrete
    0.85, // Brick
    0.85, // Sand
    0.85, // WoodPlanks
    0.8,  // Rock
    0.35, // Glacier
    0.75, // Snow
    0.85, // Sandstone
    0.7,  // Mud
    0.85, // Basalt
    0.85, // Ground
    0.85, // CrackedLava
    0.85, // Asphalt
    0.85, // Cobblestone
    0.15, // Ice
    0.9,  // LeafyGrass
    0.85, // Salt
    0.85, // Limestone
    0.85, // Pavement
];

/// How much a default material's image is varied across wide ground, by a larger copy
/// of itself and its widest patches: fully for natural ground, little for laid courses
/// and planks, whose rows would show through as larger ones.
fn variation(base: usize) -> f32 {
    match base {
        3 | 5 | 20 => 0.15,
        15 => 0.5,
        _ => 1.0,
    }
}

/// How brightly a default material's image glows of itself where it is bright red:
/// only cracked lava's cracks do.
fn glow(base: usize) -> f32 {
    if base == 13 {
        1.6
    } else {
        0.0
    }
}

/// How far a default material reaches over another where the two meet, as a share
/// of the way across a triangle: brick and wood planks keep their faces nearly to a
/// corner of another material, which smudges only a little over them, as in Studio.
fn reach(base: usize) -> f32 {
    match base {
        3 | 5 => 0.5,
        _ => 0.0,
    }
}

/// How many arrays of a vector for each material the terrain shader is told.
pub(crate) const MATERIAL_ARRAYS: usize = 7;

/// What the terrain shader is told of the materials: [`MATERIAL_ARRAYS`] arrays of a
/// vector for each material, one after the other.
///
/// - The colour its images are multiplied by, linear: its colour over its base
///   material's default, so the default shows an image as it is.
/// - Its own colour, linear, which a face with no image to read is drawn in.
/// - The layer among the material images of its side's, top's and bottom's image, or
///   -1 for none there to read; w unused.
/// - How many studs a tile of each of the three spans; w unused.
/// - The layer among the maps of the normal map of its side's, top's and bottom's
///   image, or -1 for none; w unused.
/// - The same of their roughness maps.
/// - How rough it is where no roughness map is read, how much its image is varied
///   across wide ground, how brightly it glows, and how far it reaches over another
///   material where the two meet.
///
/// `layer` says where an image is among the material images, and `map` where a map is
/// among the maps, if it is there to read.
pub(crate) fn material_floats(
    terrain: &Terrain,
    layer: &dyn Fn(&str) -> Option<u32>,
    map: &dyn Fn(&str) -> Option<u32>,
) -> Vec<f32> {
    let mut arrays: [Vec<f32>; MATERIAL_ARRAYS] = Default::default();
    let found = |at: Option<u32>| at.map_or(-1.0, |at| at as f32);
    for i in 0..TERRAIN_MATERIALS {
        let material = terrain.materials.get(i);
        let base = material.map_or(if i < DEFAULT_MATERIALS { i } else { 0 }, |m| {
            usize::from(m.base).min(DEFAULT_MATERIALS - 1)
        });
        let color = material.map_or(DEFAULT_TERRAIN_COLORS[base], |m| m.color);
        let own = color.linear();
        let default = DEFAULT_TERRAIN_COLORS[base].linear();
        arrays[0].extend([
            own[0] / default[0].max(1e-4),
            own[1] / default[1].max(1e-4),
            own[2] / default[2].max(1e-4),
            0.0,
        ]);
        arrays[1].extend([own[0], own[1], own[2], 0.0]);
        let faces = material.map_or([None; 3], TerrainMaterial::faces);
        for face in faces {
            arrays[2].push(found(face.and_then(|image| layer(&image.name))));
            arrays[3].push(face.map_or(DEFAULT_TILE_STUDS, |image| image.studs.max(0.01)));
            // A map is read only where its image is.
            let read = face.filter(|image| layer(&image.name).is_some());
            arrays[4].push(found(read.and_then(|image| map(image.normal.as_deref()?))));
            arrays[5].push(found(
                read.and_then(|image| map(image.roughness.as_deref()?)),
            ));
        }
        for array in &mut arrays[2..6] {
            array.push(0.0);
        }
        arrays[6].extend([ROUGHNESS[base], variation(base), glow(base), reach(base)]);
    }
    arrays.concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Water;

    #[test]
    fn a_default_colour_shows_the_image_as_it_is_and_another_tints_it() {
        let mut materials: Vec<TerrainMaterial> = DEFAULT_TERRAIN_COLORS
            .iter()
            .enumerate()
            .map(|(i, &color)| TerrainMaterial::plain("image", 16.0, color, i as u8))
            .collect();
        // Ice with maps, one of which has come.
        materials[16].side = Some(TerrainImage::new("image", 16.0).with_maps("normal", "rough"));
        // A slot of rock tinted red, with its own top, and one drawn purple.
        let mut red = TerrainMaterial::plain("image", 10.0, Color::new(1.0, 0.0, 0.0), 6);
        red.top = Some(TerrainImage::new("top", 4.0));
        materials.push(red);
        materials.push(TerrainMaterial::colour_alone(Color::new(1.0, 0.0, 1.0), 2));
        let terrain = Terrain {
            mesh: Rc::default(),
            materials,
            water: Water::default(),
            grass: None,
        };
        let layer = |name: &str| match name {
            "image" => Some(0),
            "top" => Some(5),
            _ => None,
        };
        let map = |name: &str| (name == "normal").then_some(3);
        let floats = material_floats(&terrain, &layer, &map);
        assert_eq!(floats.len(), 4 * MATERIAL_ARRAYS * TERRAIN_MATERIALS);
        let vector = |array: usize, i: usize| {
            let at = (array * TERRAIN_MATERIALS + i) * 4;
            [floats[at], floats[at + 1], floats[at + 2], floats[at + 3]]
        };
        for i in 0..DEFAULT_MATERIALS {
            let tint = vector(0, i);
            assert!(
                tint[..3].iter().all(|c| (c - 1.0).abs() < 1e-4),
                "{i}: {tint:?}"
            );
            assert_eq!(&vector(2, i)[..3], &[0.0; 3]);
        }
        // Red over rock's default.
        assert!(vector(0, 21)[0] > 1.0 && vector(0, 21)[1] == 0.0);
        assert_eq!(vector(2, 21), [0.0, 5.0, 0.0, 0.0]);
        assert_eq!(vector(3, 21), [10.0, 4.0, 10.0, 0.0]);
        // No image: its own colour, and no layers.
        assert_eq!(vector(1, 22), [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(&vector(2, 22)[..3], &[-1.0; 3]);
        // Ice's normal map is read on every face; its roughness map has not come, so it
        // is as smooth as ice is.
        assert_eq!(vector(4, 16), [3.0, 3.0, 3.0, 0.0]);
        assert_eq!(vector(5, 16), [-1.0, -1.0, -1.0, 0.0]);
        assert_eq!(vector(4, 0), [-1.0, -1.0, -1.0, 0.0]);
        assert_eq!(vector(6, 16)[0], 0.15);
        // Brick's courses vary little; lava glows.
        assert!(vector(6, 3)[1] < 0.5 && vector(6, 0)[1] == 1.0);
        assert!(vector(6, 13)[2] > 0.0 && vector(6, 0)[2] == 0.0);
        // Brick reaches over grass where they meet.
        assert!(vector(6, 3)[3] > 0.0 && vector(6, 0)[3] == 0.0);
    }
}
