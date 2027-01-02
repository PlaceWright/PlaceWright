//! The material slots: what each number a voxel stores is made of and looks like.

use crate::Material;

/// How many slots there are: a voxel's material is 6 bits.
pub const SLOTS: usize = 64;
/// The first slot free for a material of a place's own; those before are air, water
/// and the 21 defaults.
pub const FIRST_CUSTOM: u8 = 23;

/// The variant name a freed slot is stored with.
const FREED_VARIANT: &str = "__RBX_InvalidMaterialVariant__";
/// The colour a freed slot is stored with, and drawn in: bright purple.
pub const FREED_COLOR: [u8; 3] = [255, 0, 254];
/// The version the stored slots start with.
const VERSION: u32 = 1;

/// `Terrain.MaterialColors` in a new place, from grass to pavement, as Studio gives it.
pub const NEW_PLACE_COLORS: [[u8; 3]; 21] = [
    [111, 126, 62],
    [88, 89, 86],
    [152, 152, 152],
    [138, 97, 73],
    [207, 203, 167],
    [172, 148, 108],
    [99, 100, 102],
    [221, 228, 229],
    [235, 253, 255],
    [148, 124, 95],
    [121, 112, 98],
    [75, 74, 74],
    [140, 130, 104],
    [255, 24, 67],
    [80, 84, 84],
    [134, 134, 118],
    [204, 210, 223],
    [106, 134, 64],
    [255, 255, 254],
    [255, 243, 192],
    [143, 144, 135],
];

/// What one slot is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotLook {
    /// The default material it is made of: how it collides and what a ray finds.
    pub base: Material,
    /// The name of the `MaterialVariant` it is drawn with, or empty for none.
    pub variant: String,
    /// The colour that tints it.
    pub color: [u8; 3],
}

/// What a slot holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Never set: a voxel cannot be written with it.
    Unset,
    /// Set by `SetMaterialSlot`, or one of the defaults.
    Set(SlotLook),
    /// Freed by `ResetMaterialSlot`: a voxel can still be written with it, and is drawn
    /// bright purple.
    Freed,
}

/// Why stored slots cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotsError(pub &'static str);

impl std::fmt::Display for SlotsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for SlotsError {}

/// The 64 material slots of a terrain. Slot 0 is air and 1 water, which cannot be
/// changed; 2 to 22 are the default materials, grass to pavement; 23 to 63 are free for
/// a place's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slots {
    slots: Vec<Slot>,
}

impl Default for Slots {
    /// The slots of a new place: the defaults in Studio's colours, the rest unset.
    fn default() -> Slots {
        Slots::with_colors(NEW_PLACE_COLORS)
    }
}

impl Slots {
    /// The defaults in these colours, from grass to pavement, and the rest unset.
    pub fn with_colors(colors: [[u8; 3]; 21]) -> Slots {
        let mut slots = vec![Slot::Unset; SLOTS];
        for (material, color) in Material::solids().zip(colors) {
            slots[usize::from(material.0)] = Slot::Set(SlotLook {
                base: material,
                variant: String::new(),
                color,
            });
        }
        Slots { slots }
    }

    /// What a slot holds. Air and water, and a number past the last, are unset.
    pub fn slot(&self, slot: u8) -> &Slot {
        self.slots.get(usize::from(slot)).unwrap_or(&Slot::Unset)
    }

    /// What a slot is set to, if it is set: as `GetMaterialSlot` gives it.
    pub fn look(&self, slot: u8) -> Option<&SlotLook> {
        match self.slot(slot) {
            Slot::Set(look) => Some(look),
            _ => None,
        }
    }

    /// Whether a voxel may be written with this slot: air, water, and any slot set or
    /// freed.
    pub fn writable(&self, slot: u8) -> bool {
        slot <= 1 || !matches!(self.slot(slot), Slot::Unset)
    }

    /// Sets a slot from 2 to 63. Air and water as a base are refused, as is any other
    /// slot; the caller checks the variant.
    pub fn set(&mut self, slot: u8, look: SlotLook) -> bool {
        if !(2..SLOTS as u8).contains(&slot) || look.base.color_index().is_none() {
            return false;
        }
        self.slots[usize::from(slot)] = Slot::Set(look);
        true
    }

    /// Frees a slot from 2 to 63. One never set stays so: Studio still refuses to
    /// write it.
    pub fn free(&mut self, slot: u8) -> bool {
        if !(2..SLOTS as u8).contains(&slot) {
            return false;
        }
        let held = &mut self.slots[usize::from(slot)];
        if *held != Slot::Unset {
            *held = Slot::Freed;
        }
        true
    }

    /// Makes a slot from 2 to 63 what one of another terrain is.
    pub(crate) fn put(&mut self, slot: u8, held: Slot) {
        self.slots[usize::from(slot)] = held;
    }

    /// The default material a voxel of this slot is made of, which says how it
    /// collides and what a ray or `FloorMaterial` finds: the slot's base. Air and water
    /// are themselves; a freed or unset slot is grass, as Studio's ray casts find it.
    pub fn base(&self, material: Material) -> Material {
        if material.0 <= 1 {
            return material;
        }
        match self.slot(material.0) {
            Slot::Set(look) => look.base,
            _ => Material::GRASS,
        }
    }

    /// The material `ReadVoxels` and the `SolidMaterial` channel give for a slot: air,
    /// water and the defaults by their slot, whatever it is set to, and every other
    /// slot grass.
    pub fn reported(material: Material) -> Material {
        if material.0 < FIRST_CUSTOM {
            material
        } else {
            Material::GRASS
        }
    }

    /// Each slot's [`base`](Slots::base), by slot.
    pub fn bases(&self) -> [Material; SLOTS] {
        std::array::from_fn(|slot| self.base(Material(slot as u8)))
    }

    /// Sets the colour of a default material's slot, as `SetMaterialColor` does.
    pub fn set_default_color(&mut self, material: Material, color: [u8; 3]) {
        if material.0 >= 2 && material.0 < FIRST_CUSTOM {
            match &mut self.slots[usize::from(material.0)] {
                Slot::Set(look) => look.color = color,
                other => {
                    *other = Slot::Set(SlotLook {
                        base: material,
                        variant: String::new(),
                        color,
                    })
                }
            }
        }
    }

    /// Reads the slots as `Terrain.Materials` stores them: a version, 1, and a count,
    /// each a little-endian 32-bit integer; then for each slot that is set or freed its
    /// number as a 32-bit integer, its colour as three bytes, its base material's
    /// number in `Enum.Material` as a 32-bit integer, and the variant's name as a 32-bit
    /// length and its bytes. A freed slot is stored purple, as sand, with a variant name
    /// of its own. Slots not stored are unset, defaults among them.
    pub fn decode(bytes: &[u8]) -> Result<Slots, SlotsError> {
        let mut at = 0;
        let mut take = |n: usize| -> Result<&[u8], SlotsError> {
            let taken = bytes
                .get(at..at + n)
                .ok_or(SlotsError("the material slots end too soon"))?;
            at += n;
            Ok(taken)
        };
        let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if word(take(4)?) != VERSION {
            return Err(SlotsError("the material slots are of an unknown version"));
        }
        let count = word(take(4)?);
        let mut slots = Slots {
            slots: vec![Slot::Unset; SLOTS],
        };
        for _ in 0..count {
            let slot = word(take(4)?);
            let color = take(3)?;
            let color = [color[0], color[1], color[2]];
            let base = word(take(4)?);
            let length = word(take(4)?) as usize;
            let name = String::from_utf8_lossy(take(length)?).into_owned();
            let Some(place) = usize::try_from(slot)
                .ok()
                .filter(|&s| (2..SLOTS).contains(&s))
            else {
                continue;
            };
            slots.slots[place] = if name == FREED_VARIANT {
                Slot::Freed
            } else {
                match Material::from_enum_value(base).filter(|m| m.color_index().is_some()) {
                    Some(base) => Slot::Set(SlotLook {
                        base,
                        variant: name,
                        color,
                    }),
                    None => Slot::Freed,
                }
            };
        }
        Ok(slots)
    }

    /// The slots as `Terrain.Materials` stores them; see [`Slots::decode`].
    pub fn encode(&self) -> Vec<u8> {
        let stored: Vec<(usize, &Slot)> = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| !matches!(slot, Slot::Unset))
            .collect();
        let mut out = Vec::with_capacity(8 + stored.len() * 15);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
        for (slot, held) in stored {
            let (color, base, name) = match held {
                Slot::Set(look) => (look.color, look.base, look.variant.as_str()),
                _ => (FREED_COLOR, Material(6), FREED_VARIANT),
            };
            out.extend_from_slice(&(slot as u32).to_le_bytes());
            out.extend_from_slice(&color);
            out.extend_from_slice(&base.enum_value().to_le_bytes());
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
        }
        out
    }
}
