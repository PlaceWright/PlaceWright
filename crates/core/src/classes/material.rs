//! `MaterialService` and the `MaterialVariant`s in it, and what each material is made of.

use crate::value::CustomPhysicalProperties;
use crate::{DataModel, InstanceId, Value};

/// The service that holds the variants.
pub const SERVICE: &str = "MaterialService";

/// The name of the variant that stands in for a base material wherever a part names
/// none, by the material's name: what `MaterialService` keeps under `GrassName` and
/// the like.
pub fn override_of(model: &DataModel, material: &str) -> Option<std::rc::Rc<str>> {
    model
        .read(model.service(SERVICE)?)
        .text(&format!("{material}Name"))
}

/// The `MaterialVariant` of a name and base material under `MaterialService`: the
/// first found, as Studio uses only one of several alike.
pub fn find_variant(model: &DataModel, base: u32, name: &str) -> Option<InstanceId> {
    if name.is_empty() {
        return None;
    }
    let service = model.service(SERVICE)?;
    model.descendants(service).ok()?.into_iter().find(|&id| {
        let of = model.read(id);
        of.is("MaterialVariant")
            && model.name(id).is_ok_and(|n| &*n == name)
            && matches!(of.value("BaseMaterial"), Some(Value::Enum(item)) if item.value == base)
    })
}

/// Each material's density, friction, elasticity, friction weight and elasticity
/// weight, by name: the numbers `PhysicalProperties.new(material)` gives in Studio.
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

/// How much sound a material takes in. No public source gives the number of each.
const ACOUSTIC_ABSORPTION: f32 = 1.0;

/// The physical properties of a material, by the name of its `Enum.Material` item. One
/// not listed is as Plastic.
pub fn physical(material: &str) -> CustomPhysicalProperties {
    let find = |name: &str| MATERIALS.binary_search_by(|(listed, _)| (*listed).cmp(name));
    let at = find(material).or_else(|_| find("Plastic")).unwrap_or(0);
    let [density, friction, elasticity, friction_weight, elasticity_weight] = MATERIALS[at].1;
    CustomPhysicalProperties {
        density,
        friction,
        elasticity,
        friction_weight,
        elasticity_weight,
        acoustic_absorption: ACOUSTIC_ABSORPTION,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_materials_are_in_order_of_name() {
        assert!(MATERIALS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(physical("NoSuchMaterial"), physical("Plastic"));
    }
}
