//! How much of a voxel something fills, and what a fill leaves in a voxel that held
//! something.

use placewright_terrain::{Material, Voxel};

/// An amount from 0 to 1 as a grid keeps it, as a block, ball or wedge writes it.
pub(super) fn shape_amount(q: f64) -> u8 {
    if q > 0.0 {
        ((q * 255.0).round() + 1.0).min(255.0) as u8
    } else {
        0
    }
}

/// An amount as `FillCylinder` and `WriteVoxels` write it.
pub(super) fn ceiling_amount(q: f64) -> u8 {
    if q > 0.0 {
        (q * 255.0).ceil().min(255.0) as u8
    } else {
        0
    }
}

/// An amount as `WriteVoxelChannels` writes it.
pub(super) fn floor_amount(q: f64) -> u8 {
    if q > 0.0 {
        (q * 255.0).floor().min(255.0) as u8
    } else {
        0
    }
}

/// An amount in 255ths, as a fill writes the water of a voxel that holds solid.
fn rounded_amount(q: f64) -> u8 {
    if q > 0.0 {
        (q * 255.0).round().min(255.0) as u8
    } else {
        0
    }
}

/// An amount as `ReadVoxels` gives it.
pub(super) fn read_amount(amount: u8) -> f64 {
    if amount == 255 {
        1.0
    } else {
        f64::from(amount) / 256.0
    }
}

/// An amount as `ReadVoxelChannels` gives it.
pub(super) fn channel_amount(amount: u8) -> f64 {
    f64::from(amount) / 255.0
}

/// What a fill of `material`, reaching `q` of the voxel and kept as `n`, leaves in a
/// voxel that held `old`.
///
/// A voxel holding only water is as if made of water. A solid fill takes the voxel if
/// it reaches as far as the voxel's solid, or its water when it has no solid; it keeps
/// the water beside the solid unless it fills the voxel. Water adds to the water of a
/// voxel not full of solid. Air empties a voxel it reaches as far as, and otherwise
/// trims the solid, or the water of a voxel with none, to what it leaves.
pub(super) fn merge(old: Voxel, material: Material, q: f64, n: u8) -> Voxel {
    if n == 0 {
        return old;
    }
    if material == Material::AIR {
        let main = if old.solid > 0 { old.solid } else { old.liquid };
        if main == 0 {
            return old;
        }
        if n >= main {
            return Voxel::EMPTY;
        }
        let left = (256.0 - (q * 255.0).round()).clamp(0.0, 255.0) as u8;
        let mut voxel = old;
        if old.solid > 0 {
            voxel.solid = old.solid.min(left);
        } else {
            voxel.liquid = old.liquid.min(left);
        }
        return voxel;
    }
    if material == Material::WATER {
        return if old.solid == 0 {
            Voxel {
                liquid: old.liquid.max(n),
                ..Voxel::EMPTY
            }
        } else if old.solid == 255 {
            old
        } else {
            Voxel {
                liquid: old.liquid.max(rounded_amount(q)),
                ..old
            }
        };
    }
    if old.solid == 0 {
        if n >= old.liquid {
            Voxel {
                material,
                solid: n,
                liquid: 0,
            }
        } else {
            old
        }
    } else if n >= old.solid {
        Voxel {
            material,
            solid: n,
            liquid: if n == 255 { 0 } else { old.liquid },
        }
    } else {
        old
    }
}
