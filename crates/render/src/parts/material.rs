//! What the block shader is told about materials and finishes.

use std::fmt::Write;

use crate::{Finish, Material};

/// What a block's colour is multiplied by for each material, in linear light and in
/// the order of [`Material::ALL`]: how the material's own colour differs from
/// plastic's. Fitted to Studio's picture of a mid grey block of each material.
const TINT: [[f32; 3]; Material::ALL.len()] = [
    [1.0, 1.0, 1.0],       // Plastic
    [1.0, 1.0, 1.0],       // SmoothPlastic
    [1.0, 1.0, 1.0],       // Neon
    [0.633, 0.631, 0.632], // Wood
    [0.582, 0.6, 0.632],   // WoodPlanks
    [0.405, 0.435, 0.519], // Marble
    [0.394, 0.413, 0.413], // Basalt
    [0.89, 0.885, 0.912],  // Slate
    [0.066, 0.075, 0.09],  // CrackedLava
    [0.77, 0.785, 0.815],  // Concrete
    [0.949, 0.97, 0.966],  // Limestone
    [0.703, 0.714, 0.719], // Granite
    [0.838, 0.854, 0.864], // Pavement
    [0.922, 0.85, 0.766],  // Brick
    [0.85, 0.844, 0.804],  // Pebble
    [0.84, 0.863, 0.89],   // Cobblestone
    [0.541, 0.563, 0.576], // Rock
    [0.877, 0.825, 0.823], // Sandstone
    [0.862, 0.76, 0.742],  // CorrodedMetal
    [1.0, 1.0, 1.0],       // DiamondPlate
    [1.0, 1.0, 1.0],       // Foil
    [0.72, 0.72, 0.72],    // Metal
    [0.697, 0.665, 0.657], // Grass
    [0.474, 0.515, 0.552], // LeafyGrass
    [0.835, 0.83, 0.796],  // Sand
    [0.761, 0.776, 0.796], // Fabric
    [0.863, 0.875, 0.918], // Snow
    [0.429, 0.432, 0.457], // Mud
    [0.45, 0.472, 0.474],  // Ground
    [0.97, 0.974, 1.0],    // Asphalt
    [0.967, 0.979, 1.011], // Salt
    [0.879, 0.897, 0.902], // Ice
    [1.044, 0.935, 0.854], // Glacier
    [0.849, 0.904, 0.99],  // Glass
    [1.0, 1.0, 1.0],       // ForceField
    [0.388, 0.405, 0.432], // Cardboard
    [0.828, 0.85, 0.857],  // Carpet
    [0.87, 0.879, 0.905],  // CeramicTiles
    [0.439, 0.479, 0.46],  // ClayRoofTiles
    [0.632, 0.641, 0.623], // RoofShingles
    [0.752, 0.777, 0.796], // Leather
    [0.723, 0.741, 0.758], // Plaster
    [0.51, 0.539, 0.56],   // Rubber
];

/// How many of a material's finest marks there are to a stud, in the order of
/// [`Material::ALL`]: where a pixel covers more than a few of them the pattern fades
/// out. 0 for a material with no pattern.
const FINE: [f32; Material::ALL.len()] = [
    0.0,  // Plastic
    0.0,  // SmoothPlastic
    0.0,  // Neon
    12.0, // Wood
    8.0,  // WoodPlanks
    4.0,  // Marble
    6.0,  // Basalt
    5.0,  // Slate
    5.0,  // CrackedLava
    10.0, // Concrete
    6.0,  // Limestone
    16.0, // Granite
    8.0,  // Pavement
    8.0,  // Brick
    6.0,  // Pebble
    5.0,  // Cobblestone
    4.0,  // Rock
    6.0,  // Sandstone
    5.0,  // CorrodedMetal
    6.0,  // DiamondPlate
    4.0,  // Foil
    20.0, // Metal
    16.0, // Grass
    12.0, // LeafyGrass
    4.0,  // Sand
    40.0, // Fabric
    6.0,  // Snow
    4.0,  // Mud
    12.0, // Ground
    20.0, // Asphalt
    10.0, // Salt
    3.0,  // Ice
    2.0,  // Glacier
    0.0,  // Glass
    0.0,  // ForceField
    18.0, // Cardboard
    24.0, // Carpet
    10.0, // CeramicTiles
    3.0,  // ClayRoofTiles
    6.0,  // RoofShingles
    6.0,  // Leather
    8.0,  // Plaster
    10.0, // Rubber
];

/// One noise a pattern is made of, as `Noise` in `material.wgsl` has it.
#[derive(Clone, Copy)]
struct Noise {
    scale: [f32; 2],
    skew: [f32; 2],
    bend: [f32; 2],
    offset: f32,
    bent_by: usize,
    salt: i32,
    sizes: i32,
}

/// So many sizes of cloud over each other, 1 or 3, with this many marks to a stud across and up.
fn noise(scale: [f32; 2], salt: i32, sizes: i32) -> Noise {
    Noise {
        scale,
        skew: [0.0; 2],
        bend: [0.0; 2],
        offset: 0.0,
        bent_by: 0,
        salt,
        sizes,
    }
}

/// Three sizes of cloud.
fn cloud(across: f32, up: f32, salt: i32) -> Noise {
    noise([across, up], salt, 3)
}

/// One size of cloud.
fn grain(across: f32, up: f32, salt: i32) -> Noise {
    noise([across, up], salt, 1)
}

/// The face cut into cells, which the pattern reads as `stone`.
fn cells(across: f32, up: f32, salt: i32) -> Noise {
    noise([across, up], salt, 0)
}

impl Noise {
    /// Moved along by noise `by` of the list, the first or the last cloud before this,
    /// so far for each 1 of it.
    fn bent(self, by: usize, across: f32, up: f32) -> Noise {
        Noise {
            bend: [across, up],
            bent_by: by,
            ..self
        }
    }

    fn moved(self, offset: f32) -> Noise {
        Noise { offset, ..self }
    }
}

/// The noises a material's pattern is made of, in the order its case in `material.wgsl`
/// numbers them.
fn noises(material: Material) -> Vec<Noise> {
    match material {
        Material::Wood => vec![
            cloud(0.4, 1.3, 0),
            grain(0.6, 26.0, 1).bent(0, 0.0, 22.0),
            grain(0.2, 5.0, 2).bent(0, 0.0, 8.0),
        ],
        Material::WoodPlanks => vec![cloud(0.9, 2.2, 3)],
        Material::Marble => vec![
            cloud(0.6, 0.6, 5),
            cloud(1.3, 1.3, 0).bent(0, 2.0, 2.0),
            cloud(2.3, 2.3, 2).moved(7.0).bent(0, -2.0, -2.0),
            cloud(0.8, 0.8, 3),
        ],
        Material::Basalt => vec![
            cloud(1.6, 1.6, 0),
            cloud(0.9, 0.9, 1).bent(0, 1.0, 1.0),
            cloud(2.6, 2.6, 3).moved(9.0),
            grain(9.0, 9.0, 2),
        ],
        Material::Slate => vec![
            cloud(1.1, 1.1, 0),
            cloud(4.0, 4.0, 1),
            cloud(0.8, 1.6, 2).moved(3.0),
        ],
        Material::CrackedLava => vec![
            cloud(1.5, 1.5, 3),
            cells(0.75, 0.75, 0).bent(0, 0.5, 0.5),
            cloud(3.0, 3.0, 1),
            cloud(0.8, 0.8, 2),
        ],
        Material::Concrete => vec![cloud(0.8, 0.8, 0), grain(14.0, 14.0, 1)],
        Material::Limestone => vec![cloud(1.3, 1.3, 0), cloud(4.0, 4.0, 2), cloud(5.0, 5.0, 1)],
        Material::Granite => vec![
            grain(23.0, 23.0, 1),
            grain(11.0, 11.0, 0),
            grain(6.0, 6.0, 2),
        ],
        Material::Pavement => vec![cloud(2.0, 2.0, 1)],
        Material::Brick => vec![cloud(5.0, 5.0, 1)],
        Material::Pebble => vec![
            cloud(2.0, 2.0, 2),
            cells(2.6, 3.4, 0).bent(0, 0.6, 0.6).moved(-0.3),
            grain(12.0, 12.0, 1),
        ],
        Material::Cobblestone => vec![
            cloud(1.4, 1.4, 2),
            cells(1.3, 2.2, 0).bent(0, 0.9, 0.9).moved(-0.45),
            cloud(4.0, 4.0, 1),
        ],
        Material::Rock => vec![cloud(2.4, 2.4, 0), cloud(3.6, 3.6, 1).moved(5.0)],
        Material::Sandstone => vec![grain(0.3, 3.0, 0), cloud(2.0, 2.0, 1), grain(16.0, 16.0, 2)],
        Material::CorrodedMetal => vec![
            cloud(5.0, 5.0, 1),
            cloud(1.3, 1.3, 0),
            cloud(6.0, 6.0, 2),
            cloud(1.1, 1.1, 4),
        ],
        Material::Foil => vec![
            cloud(0.9, 0.9, 1),
            cloud(1.6, 3.2, 0).bent(0, 1.5, 1.5),
            cloud(3.68, 7.36, 2).bent(0, -1.5, -1.5),
        ],
        Material::Metal => vec![grain(2.0, 30.0, 0)],
        Material::Grass | Material::LeafyGrass => {
            let mut all = vec![
                cloud(9.0, 9.0, 0),
                cloud(14.0, 14.0, 1),
                cloud(1.3, 1.3, 3),
                cloud(5.0, 5.0, 2),
            ];
            if material == Material::LeafyGrass {
                all.push(cloud(4.0, 4.0, 6));
                all.push(cells(5.0, 5.0, 5).bent(4, 1.0, 1.0));
            }
            all
        }
        Material::Sand => vec![cloud(0.7, 0.7, 0), cloud(9.0, 9.0, 1)],
        Material::Fabric => vec![cloud(3.0, 3.0, 0)],
        Material::Snow => vec![cloud(1.4, 1.4, 0), cloud(7.0, 7.0, 1)],
        Material::Mud => vec![cloud(1.6, 1.6, 0).moved(3.0), cloud(5.0, 5.0, 1)],
        Material::Ground => vec![cloud(1.5, 1.5, 0), cloud(9.0, 9.0, 1), cloud(3.0, 3.0, 2)],
        Material::Asphalt => vec![cloud(11.0, 11.0, 0), grain(31.0, 31.0, 1)],
        Material::Salt => vec![
            cloud(1.6, 1.6, 2),
            cells(0.9, 0.9, 0).bent(0, 0.8, 0.8),
            cloud(9.0, 9.0, 1),
        ],
        Material::Ice => vec![
            cloud(0.9, 0.9, 1),
            cloud(1.4, 1.4, 0).bent(0, 1.5, 1.5),
            cloud(5.0, 5.0, 2),
        ],
        // Its drifts run aslant.
        Material::Glacier => vec![
            Noise {
                skew: [0.64, -1.44],
                ..cloud(0.36, 1.2, 0)
            },
            cloud(6.0, 6.0, 1),
        ],
        Material::Cardboard => vec![cloud(1.2, 1.2, 0)],
        Material::Carpet => vec![grain(19.0, 19.0, 0), grain(37.0, 37.0, 1)],
        Material::ClayRoofTiles => vec![cloud(3.0, 3.0, 1)],
        Material::RoofShingles => vec![cloud(12.0, 12.0, 1)],
        Material::Leather => vec![
            cloud(1.5, 1.5, 1),
            cloud(2.2, 2.2, 0).bent(0, 1.2, 1.2),
            cloud(4.1, 4.1, 2).bent(0, -1.2, -1.2),
        ],
        Material::Plaster => vec![cloud(3.5, 3.5, 0), grain(11.0, 11.0, 1)],
        Material::Rubber => vec![cloud(0.7, 0.7, 0), grain(24.0, 24.0, 1)],
        _ => Vec::new(),
    }
}

const FINISHES: [Finish; 5] = [
    Finish::Smooth,
    Finish::Studs,
    Finish::Inlets,
    Finish::Universal,
    Finish::Grooves,
];

/// Whether the material has a pattern of its own, which only the block shader made
/// with its patterns draws.
pub(crate) fn has_pattern(material: Material) -> bool {
    FINE[material.number() as usize] > 0.0
}

/// The numbers of the materials and the finishes, as WGSL, such as `M_BRICK` and
/// `F_STUDS`, and how many materials and noises [`told`] tells of.
pub(crate) fn shader_constants() -> String {
    let mut source = String::new();
    for material in Material::ALL {
        let name = material.name().to_uppercase();
        let _ = writeln!(source, "const M_{name}: u32 = {}u;", material.number());
    }
    for finish in FINISHES {
        let name = format!("{finish:?}").to_uppercase();
        let _ = writeln!(source, "const F_{name}: u32 = {}u;", finish.number());
    }
    let lists = Material::ALL.map(noises);
    let _ = writeln!(source, "const MATERIALS: u32 = {}u;", lists.len());
    let all: usize = lists.iter().map(Vec::len).sum();
    let _ = writeln!(source, "const NOISES: u32 = {all}u;");
    source
}

/// What the shader is told of the materials: `Materials` in `material.wgsl`.
pub(crate) fn told() -> Vec<f32> {
    let (mut looks, mut lists, mut all) = (Vec::new(), Vec::new(), Vec::new());
    let mut first = 0;
    for ((material, tint), fine) in Material::ALL.into_iter().zip(TINT).zip(FINE) {
        looks.extend(tint);
        looks.push(fine);
        let list = noises(material);
        lists.extend([first as f32, list.len() as f32, 0.0, 0.0]);
        first += list.len();
        for noise in list {
            all.extend([noise.scale, noise.skew, noise.bend].concat());
            all.extend([noise.offset, noise.bent_by as f32]);
            all.extend([noise.salt as f32, noise.sizes as f32, 0.0, 0.0]);
        }
    }
    [looks, lists, all].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_material_and_finish_has_its_number() {
        let source = shader_constants();
        for material in Material::ALL {
            let name = material.name().to_uppercase();
            let line = format!("const M_{name}: u32 = {}u;", material.number());
            assert!(source.contains(&line), "{line}");
        }
        for (number, finish) in FINISHES.into_iter().enumerate() {
            assert_eq!(finish.number() as usize, number);
        }
        assert!(source.contains("const F_GROOVES: u32 = 4u;"));
        assert!(source.contains("const MATERIALS: u32 = 43u;"));
    }

    #[test]
    fn a_noise_is_bent_only_by_the_first_or_the_last_cloud_before_it() {
        for material in Material::ALL {
            let list = noises(material);
            for (number, noise) in list.iter().enumerate() {
                assert!([0, 1, 3].contains(&noise.sizes), "{material:?}");
                if noise.bend != [0.0; 2] {
                    let last = list[..number].iter().rposition(|other| other.sizes > 0);
                    let by = noise.bent_by;
                    assert!(by == 0 || Some(by) == last, "{material:?}");
                    assert!(by < number && list[by].sizes > 0, "{material:?}");
                }
            }
            assert!(list.is_empty() || has_pattern(material), "{material:?}");
            assert!(list.iter().filter(|noise| noise.sizes == 0).count() < 2);
        }
    }

    #[test]
    fn plastic_glass_neon_and_force_field_have_no_pattern() {
        let plain: Vec<_> = Material::ALL
            .into_iter()
            .filter(|material| !has_pattern(*material))
            .collect();
        assert_eq!(
            plain,
            [
                Material::Plastic,
                Material::SmoothPlastic,
                Material::Neon,
                Material::Glass,
                Material::ForceField,
            ]
        );
    }

    #[test]
    fn plastic_keeps_the_colour_it_is_given() {
        assert_eq!(TINT[Material::Plastic.number() as usize], [1.0; 3]);
        assert_eq!(TINT[Material::SmoothPlastic.number() as usize], [1.0; 3]);
        assert!(TINT.iter().flatten().all(|share| *share > 0.0));
    }
}
