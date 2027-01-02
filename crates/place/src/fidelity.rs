//! How closely a part's collision follows its mesh, where a file does not say it in so
//! many words.
//!
//! Studio writes no `CollisionFidelity`: what it saves is `PhysicalConfigData`, the shape
//! it cut, which begins with the version of its layout and, from version 8, a number for
//! the fidelity it was cut for. This reads that much of it and no more. The numbers are
//! from observation: files of parts whose fidelity was known, and parts Studio saved.

use placewright_core::{union, Reader, Value};
use rbx_dom_weak::Instance;

pub(crate) const FIDELITY: &str = "CollisionFidelity";
const SHAPE: &str = "PhysicalConfigData";

/// What every shape begins with. The version is the four bytes after it.
const MAGIC: &[u8] = b"CSGPHS";

/// The items of `CollisionFidelity`.
const DEFAULT: u32 = 0;
const HULL: u32 = 1;
const BOX: u32 = 2;
const PRECISE: u32 = 3;

/// The fidelity a loaded part has, or none where the file states it itself, or the part
/// has no such property. A part that is laid `over` another has that one's, unless it
/// states a shape.
pub(crate) fn told_by_shape(instance: &Instance, of: Reader<'_>, over: bool) -> Option<Value> {
    let mesh = of.is("MeshPart");
    let states = |property: &str| instance.properties.keys().any(|name| name == property);
    if states(FIDELITY) || (over && !states(SHAPE)) || !(mesh || of.is(union::CLASS)) {
        return None;
    }
    let shape = of.bytes(SHAPE).filter(|shape| !shape.is_empty());
    let item = match shape.filter(|_| states(SHAPE)) {
        Some(shape) => item_of(&shape),
        // Studio gives a mesh with no shape saved its box.
        None if mesh => BOX,
        None => DEFAULT,
    };
    Some(Value::enum_item(FIDELITY, item))
}

/// The item a shape was cut for. One of a layout that does not say is the default.
fn item_of(shape: &[u8]) -> u32 {
    let Some((version, rest)) = shape
        .strip_prefix(MAGIC)
        .and_then(|rest| rest.split_first_chunk::<4>())
    else {
        return DEFAULT;
    };
    match (u32::from_le_bytes(*version), rest) {
        (0, b"BLOCK") => BOX,
        // These are not the numbers of the enum's items: 2 is the default.
        (8, [1, ..]) => HULL,
        (8, [3, ..]) => PRECISE,
        _ => DEFAULT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_says_what_it_was_cut_for() {
        assert_eq!(item_of(b"CSGPHS\x08\0\0\0\x01\0more"), HULL);
        assert_eq!(item_of(b"CSGPHS\x08\0\0\0\x02\0more"), DEFAULT);
        assert_eq!(item_of(b"CSGPHS\x08\0\0\0\x03\0more"), PRECISE);
        assert_eq!(item_of(b"CSGPHS\0\0\0\0BLOCK"), BOX);
        // An older layout holds other things there.
        assert_eq!(item_of(b"CSGPHS\x06\0\0\0\x01\0more"), DEFAULT);
        for damaged in [&b""[..], b"CSG", b"CSGPHS\x08\0", b"CSGPHS\x08\0\0\0"] {
            assert_eq!(item_of(damaged), DEFAULT);
        }
    }
}
