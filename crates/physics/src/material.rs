//! What each material is made of. The numbers are the core's; see
//! [`placewright_core::material::physical`].

use placewright_core::material::physical;

use crate::world::Surface;

/// The surface of a part of the named material with no custom physical properties.
/// A material not listed is Plastic.
pub fn surface(material: &str) -> Surface {
    let numbers = physical(material);
    Surface {
        density: numbers.density,
        friction: numbers.friction,
        elasticity: numbers.elasticity,
        friction_weight: numbers.friction_weight,
        elasticity_weight: numbers.elasticity_weight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plastic_is_the_fallback() {
        assert_eq!(surface("Plastic"), Surface::PLASTIC);
        assert_eq!(surface("NoSuchMaterial"), Surface::PLASTIC);
        assert_eq!(surface("Ice").friction, 0.02);
        assert_eq!(surface("Rubber").elasticity_weight, 2.0);
    }
}
