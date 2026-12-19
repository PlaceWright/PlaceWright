//! What each material is made of: the numbers `PhysicalProperties.new(material)`
//! gives in Studio.

use crate::world::Surface;

/// Each material's density, friction, elasticity, friction weight and elasticity
/// weight, by name.
const MATERIALS: [(&str, [f32; 5]); 45] = [
    ("Air", [0.01, 0.01, 0.01, 1.0, 1.0]),
    ("Asphalt", [2.36, 0.8, 0.2, 0.3, 1.0]),
    ("Basalt", [2.69, 0.7, 0.15, 0.3, 1.0]),
    ("Brick", [1.92, 0.8, 0.15, 0.3, 1.0]),
    ("Cardboard", [0.7, 0.5, 0.05, 1.0, 2.0]),
    ("Carpet", [1.1, 0.4, 0.25, 1.0, 2.0]),
    ("CeramicTiles", [2.4, 0.51, 0.2, 1.0, 1.0]),
    ("ClayRoofTiles", [2.0, 0.51, 0.2, 1.0, 1.0]),
    ("Cobblestone", [2.69, 0.5, 0.17, 1.0, 1.0]),
    ("Concrete", [2.4, 0.7, 0.2, 0.3, 1.0]),
    ("CorrodedMetal", [7.85, 0.7, 0.2, 1.0, 1.0]),
    ("CrackedLava", [2.69, 0.65, 0.15, 1.0, 1.0]),
    ("DiamondPlate", [7.85, 0.35, 0.25, 1.0, 1.0]),
    ("Fabric", [0.7, 0.35, 0.05, 1.0, 1.0]),
    ("Foil", [2.7, 0.4, 0.25, 1.0, 1.0]),
    ("ForceField", [2.4, 0.25, 0.2, 1.0, 1.0]),
    ("Glacier", [0.919, 0.05, 0.15, 2.0, 1.0]),
    ("Glass", [2.4, 0.25, 0.2, 1.0, 1.0]),
    ("Granite", [2.69, 0.4, 0.2, 1.0, 1.0]),
    ("Grass", [0.9, 0.4, 0.1, 1.0, 1.5]),
    ("Ground", [0.9, 0.45, 0.1, 1.0, 1.0]),
    ("Ice", [0.919, 0.02, 0.15, 3.0, 1.0]),
    ("LeafyGrass", [0.9, 0.4, 0.1, 2.0, 2.0]),
    ("Leather", [0.86, 0.35, 0.25, 1.0, 1.0]),
    ("Limestone", [2.69, 0.5, 0.15, 1.0, 1.0]),
    ("Marble", [2.56, 0.2, 0.17, 1.0, 1.0]),
    ("Metal", [7.85, 0.4, 0.25, 1.0, 1.0]),
    ("Mud", [0.9, 0.3, 0.07, 3.0, 4.0]),
    ("Neon", [0.7, 0.3, 0.2, 1.0, 1.0]),
    ("Pavement", [2.69, 0.5, 0.17, 0.3, 1.0]),
    ("Pebble", [2.4, 0.4, 0.17, 1.0, 1.5]),
    ("Plaster", [0.75, 0.6, 0.2, 0.3, 1.0]),
    ("Plastic", [0.7, 0.3, 0.5, 1.0, 1.0]),
    ("Rock", [2.69, 0.5, 0.17, 1.0, 1.0]),
    ("RoofShingles", [2.36, 0.8, 0.2, 0.3, 1.0]),
    ("Rubber", [1.3, 1.5, 0.95, 3.0, 2.0]),
    ("Salt", [2.16, 0.5, 0.05, 1.0, 1.0]),
    ("Sand", [1.6, 0.5, 0.05, 5.0, 2.5]),
    ("Sandstone", [2.69, 0.5, 0.15, 5.0, 1.0]),
    ("Slate", [2.69, 0.4, 0.2, 1.0, 1.0]),
    ("SmoothPlastic", [0.7, 0.2, 0.5, 1.0, 1.0]),
    ("Snow", [0.9, 0.3, 0.03, 3.0, 4.0]),
    ("Water", [1.0, 0.005, 0.01, 1.0, 1.0]),
    ("Wood", [0.35, 0.48, 0.2, 1.0, 1.0]),
    ("WoodPlanks", [0.35, 0.48, 0.2, 1.0, 1.0]),
];

/// The surface of a part of the named material with no custom physical properties.
/// A material not listed is Plastic.
pub fn surface(material: &str) -> Surface {
    MATERIALS
        .binary_search_by(|(name, _)| (*name).cmp(material))
        .map_or(Surface::PLASTIC, |at| {
            let [density, friction, elasticity, friction_weight, elasticity_weight] =
                MATERIALS[at].1;
            Surface {
                density,
                friction,
                elasticity,
                friction_weight,
                elasticity_weight,
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_sorted_and_plastic_is_the_fallback() {
        assert!(MATERIALS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(surface("Plastic"), Surface::PLASTIC);
        assert_eq!(surface("NoSuchMaterial"), Surface::PLASTIC);
        assert_eq!(surface("Ice").friction, 0.02);
        assert_eq!(surface("Rubber").elasticity_weight, 2.0);
    }
}
