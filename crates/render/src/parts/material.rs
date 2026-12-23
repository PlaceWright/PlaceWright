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

/// The numbers of the materials and the finishes and the materials' tints and
/// patterns' fineness, as WGSL: `M_BRICK`, `F_STUDS`, `MATERIAL_TINT`,
/// `MATERIAL_FINE`.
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
    let _ = writeln!(
        source,
        "const MATERIAL_TINT: array<vec3<f32>, {}> = array<vec3<f32>, {}>(",
        TINT.len(),
        TINT.len()
    );
    for [r, g, b] in TINT {
        let _ = writeln!(source, "    vec3<f32>({r:?}, {g:?}, {b:?}),");
    }
    source.push_str(");\n");
    let _ = writeln!(
        source,
        "const MATERIAL_FINE: array<f32, {}> = array<f32, {}>(",
        FINE.len(),
        FINE.len()
    );
    for fine in FINE {
        let _ = writeln!(source, "    {fine:?},");
    }
    source.push_str(");\n");
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_material_and_finish_has_its_number_and_a_tint() {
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
        assert_eq!(
            source.matches("    vec3<f32>(").count(),
            Material::ALL.len()
        );
        assert!(source.contains("const MATERIAL_FINE: array<f32, 43>"));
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
