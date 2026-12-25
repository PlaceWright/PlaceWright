//! What a part's faces are covered with: the images on them, the variant of its material
//! that `MaterialService` holds, and the pins some of its surface types show.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::material::{find_variant, override_of};
use placewright_core::{DataModel, InstanceId, Reader, Value};
use placewright_render::{
    AlphaMode, Block, Color, Face, Finish, Fit, Lay, Maps, Material, Model, Placing, Shape, Skin,
    Surface, Tiling, Transform,
};

use super::worn::Worn;
use crate::{color, transform, transparency};

/// The look of each variant, by its base material and its name.
type Found = HashMap<(u32, Rc<str>), Option<Skin>>;

/// The variants of materials the parts of one picture are made of, each looked for once.
#[derive(Default)]
pub(crate) struct Variants {
    /// By the number of the base material and the name a part gives, empty for none.
    found: RefCell<Found>,
}

impl Variants {
    /// What covers a part of this material that names a variant so.
    pub fn of(&self, model: &DataModel, part: InstanceId) -> Option<Skin> {
        let of = model.read(part);
        let Some(Value::Enum(base)) = of.value("Material") else {
            return None;
        };
        let named = of.text("MaterialVariant").unwrap_or_default();
        let mut found = self.found.borrow_mut();
        let skin = found.entry((base.value, named.clone())).or_insert_with(|| {
            // One that names a variant there is none of is as one that names none.
            let find = |name: &str| find_variant(model, base.value, name);
            let id = find(&named).or_else(|| {
                let material = of.item_name("Material")?;
                find(&override_of(model, &material)?)
            })?;
            Some(variant(model, id))
        });
        // The part's own colour tints it.
        skin.clone().map(|skin| Skin {
            tint: color(of, "Color", Color::WHITE),
            ..skin
        })
    }
}

fn variant(model: &DataModel, id: InstanceId) -> Skin {
    let of = model.read(id);
    Skin {
        color: of.content("ColorMapContent"),
        maps: maps(of),
        // Its alpha says nothing unless it is asked to cut.
        alpha: match of.item_name("AlphaMode").as_deref() {
            Some("Transparency") => AlphaMode::Transparency,
            Some("TintMask") => AlphaMode::TintMask,
            _ => AlphaMode::Opaque,
        },
        tint: Color::WHITE,
        shines_as_material: false,
        lay: Lay::Tiled {
            studs: of.number("StudsPerTile", 10.0),
            organic: of.item_name("MaterialPattern").as_deref() == Some("Organic"),
        },
        pixelated: false,
    }
}

/// The images beside the colour that a decal, a `SurfaceAppearance` and a
/// `MaterialVariant` alike may name.
pub(crate) fn maps(of: Reader<'_>) -> Maps {
    let strength = of.number("EmissiveStrength", 1.0).max(0.0);
    let tint = of.color("EmissiveTint", [1.0; 3]);
    Maps {
        normal: of.content("NormalMapContent"),
        roughness: of.content("RoughnessMapContent"),
        metalness: of.content("MetalnessMapContent"),
        glow: of.content("EmissiveMaskContent"),
        light: tint.map(|n| n * strength),
    }
}

pub(crate) fn pixelated(of: Reader<'_>) -> bool {
    of.item_name("ResampleMode").as_deref() == Some("Pixelated")
}

/// What a `Decal` or a `Texture` draws, if it names an image.
pub(crate) fn surface(model: &DataModel, id: InstanceId) -> Option<Surface> {
    let of = model.read(id);
    // A `Texture` is a `Decal` that repeats.
    if !of.is("Decal") {
        return None;
    }
    let maps = maps(of);
    let plain = [&maps.normal, &maps.roughness, &maps.metalness, &maps.glow];
    let plain = plain.into_iter().all(Option::is_none);
    let image = of
        .content("TextureContent")
        .or_else(|| of.content("ColorMapContent"))?;
    let Some(Value::Enum(face)) = of.value("Face") else {
        return None;
    };
    let tiling = if of.is("Texture") {
        let studs = |name: &str| of.any_number(name).map(|n| n as f32);
        Tiling::Repeat {
            studs_per_tile: [studs("StudsPerTileU")?, studs("StudsPerTileV")?],
            offset_studs: ["OffsetStudsU", "OffsetStudsV"].map(|name| of.number(name, 0.0)),
        }
    } else {
        Tiling::Stretch
    };
    Some(Surface {
        face: face_of(face.value)?,
        image,
        tiling,
        tint: color(of, "Color3", Color::WHITE),
        transparency: transparency(model, id),
        placing: Placing {
            turn: of.number("Rotation", 0.0),
            scale: of.pair("UVScale").unwrap_or([1.0; 2]),
            offset: of.pair("UVOffset").unwrap_or([0.0; 2]),
        },
        order: of.whole("ZIndex", 1) as i32,
        maps: (!plain).then(|| Box::new(maps)),
        pixelated: pixelated(of),
    })
}

/// The least transparency an image laid on a mesh is drawn with, so that it blends with
/// what is under it. One of a solid block is all there or not at all.
const BLENDS: f32 = 0.002;

/// The images that `WrapTextureTransfer`s lay on a part, each a block of its own that is
/// the part's mesh again with that image over it. Where the image is clear, the part
/// shows.
pub(crate) fn laid(model: &DataModel, part: InstanceId, of: &Block, worn: &Worn) -> Vec<Block> {
    let Some(under) = &of.model else {
        return Vec::new();
    };
    let decals = model.children(part).unwrap_or_default().into_iter();
    let lay = |decal: InstanceId| {
        let mesh = worn.laid(decal)??;
        let surface = surface(model, decal)?;
        let see_through = 1.0 - (1.0 - surface.transparency) * (1.0 - of.transparency);
        if see_through >= 1.0 {
            return None;
        }
        Some(Block {
            transform: transform(model, part)?,
            // It is made as large as it is to be.
            size: [1.0; 3],
            transparency: see_through.max(BLENDS),
            cast_shadow: false,
            surfaces: Vec::new(),
            model: Some(Box::new(Model {
                mesh,
                fit: Fit::Times,
                skin: Some(Skin {
                    color: Some(surface.image),
                    maps: surface.maps.map(|maps| *maps).unwrap_or_default(),
                    alpha: AlphaMode::Transparency,
                    tint: surface.tint,
                    shines_as_material: true,
                    lay: Lay::Own,
                    pixelated: surface.pixelated,
                }),
                ..(**under).clone()
            })),
            ..of.clone()
        })
    };
    decals.filter_map(lay).collect()
}

/// The face an item of the `NormalId` enum names, by its number.
pub fn face_of(normal_id: u32) -> Option<Face> {
    Face::ALL.get(normal_id as usize).copied()
}

/// The properties that hold a part's surface types, in the order of [`Face::ALL`].
const SURFACE_PROPERTIES: [&str; 6] = [
    "RightSurface",
    "TopSurface",
    "BackSurface",
    "LeftSurface",
    "BottomSurface",
    "FrontSurface",
];

/// What is moulded into each face of a part. Only plastic shows its surface types, as
/// in Studio; on every other material the faces are smooth.
pub(crate) fn finish(model: &DataModel, id: InstanceId, material: Material) -> [Finish; 6] {
    let mut finish = [Finish::Smooth; 6];
    if material != Material::Plastic {
        return finish;
    }
    for (face, property) in SURFACE_PROPERTIES.into_iter().enumerate() {
        if let Some(name) = model.read(id).item_name(property) {
            finish[face] = finish_named(&name);
        }
    }
    finish
}

/// The finish an item of the `SurfaceType` enum draws as. Glue and weld look alike.
/// The hinge and the two motors show a [pin](pins) and leave the face smooth.
pub fn finish_named(surface_type: &str) -> Finish {
    match surface_type {
        "Studs" => Finish::Studs,
        "Inlet" => Finish::Inlets,
        "Universal" => Finish::Universal,
        "Glue" | "Weld" => Finish::Grooves,
        _ => Finish::Smooth,
    }
}

/// How wide the pin of a hinge is and how far it stands out of its face, in studs, and
/// the same of the ring round a motor's.
const PIN: [f32; 2] = [0.4, 0.3];
const RING: [f32; 2] = [0.9, 0.12];
const PIN_COLOR: Color = Color::new(0.96, 0.8, 0.19);
const RING_COLOR: Color = Color::new(0.39, 0.37, 0.38);

/// The pin that stands in the middle of each face of a part that is a hinge, and the
/// ring round it on one that is a motor.
pub(crate) fn pins(model: &DataModel, id: InstanceId, part: &Block, out: &mut Vec<Block>) {
    if !model.read(id).is("Part") || matches!(part.shape, Shape::Ball | Shape::Cylinder) {
        return;
    }
    for (face, property) in Face::ALL.into_iter().zip(SURFACE_PROPERTIES) {
        let named = model.read(id).item_name(property);
        let pieces: &[([f32; 2], Color)] = match named.as_deref() {
            Some("Hinge") => &[(PIN, PIN_COLOR)],
            Some("Motor" | "SteppingMotor") => &[(PIN, PIN_COLOR), (RING, RING_COLOR)],
            _ => continue,
        };
        let axis = face.index() % 3;
        let normal = face.normal();
        // A cylinder is round about its X, which here is the way the face points.
        let columns = [normal, face.u_axis(), {
            let (n, u) = (normal, face.u_axis());
            [
                n[1] * u[2] - n[2] * u[1],
                n[2] * u[0] - n[0] * u[2],
                n[0] * u[1] - n[1] * u[0],
            ]
        }]
        .map(|way| part.transform.direction_to_world(way));
        for ([wide, out_by], paint) in pieces {
            let middle = part.size[axis] / 2.0 + out_by / 2.0;
            out.push(Block {
                transform: Transform {
                    position: part.transform.point_to_world(normal.map(|n| n * middle)),
                    rotation: [0, 1, 2].map(|row| [0, 1, 2].map(|of| columns[of][row])),
                },
                size: [*out_by, *wide, *wide],
                shape: Shape::Cylinder,
                bevel: 0.0,
                color: *paint,
                material: Material::SmoothPlastic,
                reflectance: 0.0,
                finish: [Finish::Smooth; 6],
                surfaces: Vec::new(),
                model: None,
                ..part.clone()
            });
        }
    }
}
