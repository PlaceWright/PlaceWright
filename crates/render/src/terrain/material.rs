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

/// How the copies of a terrain image are laid side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerrainTiling {
    /// With a larger copy of itself mixed in with distance, and wide patches lighter and
    /// darker, as much as suits its base material: for the default images.
    #[default]
    Varied,
    /// Each copy as the last, as `MaterialPattern.Regular` is.
    Regular,
    /// Moved about from place to place, so its copies do not show, as
    /// `MaterialPattern.Organic` is.
    Organic,
}

/// An image laid over terrain, named as a surface names one, and how many studs one
/// tile of it spans, with the maps laid the same way over it, if it has them.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainImage {
    /// Its colour, or `None` for its material's own colour alone under its maps.
    pub name: Option<Rc<str>>,
    pub studs: f32,
    pub tiling: TerrainTiling,
    /// How its surface faces at each pixel: red the share along the image's width,
    /// green up its height, blue out of it, each from -1 at 0 to 1 at 255.
    pub normal: Option<Rc<str>>,
    /// How rough its surface is at each pixel, from 0 at black to 1 at white.
    pub roughness: Option<Rc<str>>,
    /// How far it is metal at each pixel, from 0 at black to 1 at white.
    pub metalness: Option<Rc<str>>,
    /// How much of `light` it gives off at each pixel, from 0 at black to 1 at white.
    pub glow: Option<Rc<str>>,
    /// The light it gives off where `glow` is white, as a share of its colour.
    pub light: [f32; 3],
}

impl TerrainImage {
    pub fn new(name: impl Into<Rc<str>>, studs: f32) -> TerrainImage {
        TerrainImage {
            name: Some(name.into()),
            studs,
            tiling: TerrainTiling::Varied,
            normal: None,
            roughness: None,
            metalness: None,
            glow: None,
            light: [1.0; 3],
        }
    }

    /// The image with a normal map and a roughness map.
    pub fn with_maps(mut self, normal: impl Into<Rc<str>>, roughness: impl Into<Rc<str>>) -> Self {
        self.normal = Some(normal.into());
        self.roughness = Some(roughness.into());
        self
    }

    /// The names of its maps.
    fn maps(&self) -> impl Iterator<Item = &Rc<str>> {
        [&self.normal, &self.roughness, &self.metalness, &self.glow]
            .into_iter()
            .flatten()
    }

    /// What the shader is told of how it is laid: how much it is varied across wide
    /// ground, or -1 for moved about.
    fn varied(&self, base: usize) -> f32 {
        match self.tiling {
            TerrainTiling::Varied => variation(base),
            TerrainTiling::Regular => 0.0,
            TerrainTiling::Organic => -1.0,
        }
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
            .filter_map(|image| image.name.as_ref())
    }

    /// The names of its images' maps: normal, roughness, metalness and glow.
    pub fn maps(&self) -> impl Iterator<Item = &Rc<str>> {
        [&self.side, &self.top, &self.bottom]
            .into_iter()
            .flatten()
            .flat_map(TerrainImage::maps)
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
pub(crate) const MATERIAL_ARRAYS: usize = 13;

/// What the terrain shader is told of the materials: [`MATERIAL_ARRAYS`] arrays of a
/// vector for each material, one after the other.
///
/// - The colour its images are multiplied by, linear: its colour over its base
///   material's default, so the default shows an image as it is.
/// - Its own colour, linear, which a face with no image to read is drawn in.
/// - The layer among the material images of its side's, top's and bottom's image, or
///   -1 for none there to read; w unused.
/// - How many studs a tile of each of the three spans; w which of the three are not as
///   the sides' is, 2 for the top's and 4 for the bottom's.
/// - The layer among the maps of the normal map of its side's, top's and bottom's
///   image, or -1 for none; w unused.
/// - The same of their roughness maps, of their metalness maps, and of their glow maps.
/// - How much each of the three is varied across wide ground, or -1 for one moved about
///   so its copies do not show; w unused.
/// - How rough it is where no roughness map is read, how brightly its image glows where
///   it is bright red, and how far it reaches over another material where the two meet;
///   w unused.
/// - The light its side's image gives off where its glow map is white, then its top's,
///   then its bottom's, an array for each; w unused.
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
        for (at, face) in faces.into_iter().enumerate() {
            let colour = face.and_then(|image| layer(image.name.as_deref()?));
            arrays[2].push(found(colour));
            arrays[3].push(face.map_or(DEFAULT_TILE_STUDS, |image| image.studs.max(0.01)));
            // A map waits for its image, where it has one.
            let read = face.filter(|image| image.name.is_none() || colour.is_some());
            let mut push = |array: usize, name: fn(&TerrainImage) -> &Option<Rc<str>>| {
                let at = read.and_then(|image| map(name(image).as_deref()?));
                arrays[array].push(found(at));
            };
            push(4, |image| &image.normal);
            push(5, |image| &image.roughness);
            push(6, |image| &image.metalness);
            push(7, |image| &image.glow);
            arrays[8].push(face.map_or(0.0, |image| image.varied(base)));
            let light = face.map_or([0.0; 3], |image| image.light);
            arrays[10 + at].extend([light[0], light[1], light[2], 0.0]);
        }
        let unlike = |at: usize| if faces[at] == faces[0] { 0.0 } else { 1.0 };
        for (n, array) in arrays[2..9].iter_mut().enumerate() {
            array.push(if n == 1 {
                2.0 * unlike(1) + 4.0 * unlike(2)
            } else {
                0.0
            });
        }
        // Only the default image has cracks that glow by their colour.
        let own_glow = match faces[0] {
            Some(image) if image.tiling == TerrainTiling::Varied => glow(base),
            _ => 0.0,
        };
        arrays[9].extend([ROUGHNESS[base], own_glow, reach(base), 0.0]);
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
        // A lava slot of a variant with every map and no colour, moved about, whose top
        // is laid as it is and gives off other light.
        let mut worn = TerrainMaterial::colour_alone(Color::new(1.0, 1.0, 1.0), 13);
        let side = TerrainImage {
            name: None,
            studs: 8.0,
            tiling: TerrainTiling::Organic,
            normal: Some("normal".into()),
            roughness: None,
            metalness: Some("metal".into()),
            glow: Some("glow".into()),
            light: [1.0, 2.0, 3.0],
        };
        worn.top = Some(TerrainImage {
            tiling: TerrainTiling::Regular,
            light: [4.0, 0.0, 0.0],
            ..side.clone()
        });
        worn.side = Some(side);
        materials.push(worn);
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
        let map = |name: &str| match name {
            "normal" => Some(3),
            "metal" => Some(7),
            "glow" => Some(9),
            _ => None,
        };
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
        assert_eq!(vector(3, 21), [10.0, 4.0, 10.0, 2.0]);
        // No image: its own colour, and no layers.
        assert_eq!(vector(1, 22), [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(&vector(2, 22)[..3], &[-1.0; 3]);
        // Ice's normal map is read on every face; its roughness map has not come, so it
        // is as smooth as ice is.
        assert_eq!(vector(4, 16), [3.0, 3.0, 3.0, 0.0]);
        assert_eq!(vector(5, 16), [-1.0, -1.0, -1.0, 0.0]);
        assert_eq!(vector(4, 0), [-1.0, -1.0, -1.0, 0.0]);
        assert_eq!(vector(9, 16)[0], 0.15);
        // Brick's courses vary little; lava glows.
        assert!(vector(8, 3)[0] < 0.5 && vector(8, 0)[0] == 1.0);
        assert!(vector(9, 13)[1] > 0.0 && vector(9, 0)[1] == 0.0);
        // Brick reaches over grass where they meet.
        assert!(vector(9, 3)[2] > 0.0 && vector(9, 0)[2] == 0.0);
        // The variant's maps are read with no colour image under them, and its lava has
        // no cracks to glow but where its own map says.
        assert_eq!(&vector(2, 23)[..3], &[-1.0; 3]);
        assert_eq!(vector(3, 23), [8.0, 8.0, 8.0, 2.0]);
        assert_eq!(&vector(4, 23)[..3], &[3.0; 3]);
        assert_eq!(&vector(5, 23)[..3], &[-1.0; 3]);
        assert_eq!(&vector(6, 23)[..3], &[7.0; 3]);
        assert_eq!(&vector(7, 23)[..3], &[9.0; 3]);
        assert_eq!(vector(8, 23), [-1.0, 0.0, -1.0, 0.0]);
        assert_eq!(vector(9, 23)[1], 0.0);
        assert_eq!(vector(10, 23), [1.0, 2.0, 3.0, 0.0]);
        assert_eq!(vector(11, 23), [4.0, 0.0, 0.0, 0.0]);
        assert_eq!(vector(12, 23), [1.0, 2.0, 3.0, 0.0]);
    }
}
