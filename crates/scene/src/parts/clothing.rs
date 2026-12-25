//! What a character wears that is an image on its limbs, `Shirt`, `Pants` and
//! `ShirtGraphic`, and the meshes a `CharacterMesh` draws them as.
//!
//! A shirt or trousers are one image, cut into a piece for each side of the torso and of
//! two limbs. Each side of a part shows its piece, by an image repeated so large that no
//! second copy is seen.

use std::rc::Rc;

use placewright_core::value::asset::reference_to;
use placewright_core::{DataModel, InstanceId};
use placewright_render::{Color, Face, Fidelity, Fit, Model, Placing, Shade, Surface, Tiling};

use crate::parts::models::painted;

/// The size of the image, in pixels, that the places below are given in. An image of
/// any other size is cut in the same shares.
pub(crate) const SHEET: [f32; 2] = [585.0, 559.0];

/// The top left corner and the size of a piece.
pub(crate) type Piece = [f32; 4];

/// The pieces of one limb: right, top, back, left, bottom and front, as
/// [`Face::ALL`] orders them.
pub(crate) type Pieces = [Piece; 6];

pub(crate) const TORSO: Pieces = [
    [165.0, 74.0, 64.0, 128.0],
    [231.0, 8.0, 128.0, 64.0],
    [427.0, 74.0, 128.0, 128.0],
    [361.0, 74.0, 64.0, 128.0],
    [231.0, 204.0, 128.0, 64.0],
    [231.0, 74.0, 128.0, 128.0],
];
pub(crate) const RIGHT: Pieces = [
    [151.0, 355.0, 64.0, 128.0],
    [217.0, 289.0, 64.0, 64.0],
    [85.0, 355.0, 64.0, 128.0],
    [19.0, 355.0, 64.0, 128.0],
    [217.0, 485.0, 64.0, 64.0],
    [217.0, 355.0, 64.0, 128.0],
];
pub(crate) const LEFT: Pieces = [
    [506.0, 355.0, 64.0, 128.0],
    [308.0, 289.0, 64.0, 64.0],
    [440.0, 355.0, 64.0, 128.0],
    [374.0, 355.0, 64.0, 128.0],
    [308.0, 485.0, 64.0, 64.0],
    [308.0, 355.0, 64.0, 128.0],
];

/// One limb as its parts from the top down, which share the height of its pieces, and
/// what covers it.
struct Limb {
    parts: &'static [&'static str],
    pieces: &'static Pieces,
    /// The classes, the one beneath first.
    worn: &'static [&'static str],
    /// The limb's number in the `BodyPart` enum.
    number: u32,
}

const LIMBS: [Limb; 6] = [
    Limb {
        parts: &["UpperTorso", "LowerTorso"],
        pieces: &TORSO,
        worn: &["Pants", "Shirt", "ShirtGraphic"],
        number: 1,
    },
    Limb {
        parts: &["LeftUpperArm", "LeftLowerArm", "LeftHand"],
        pieces: &LEFT,
        worn: &["Shirt"],
        number: 2,
    },
    Limb {
        parts: &["RightUpperArm", "RightLowerArm", "RightHand"],
        pieces: &RIGHT,
        worn: &["Shirt"],
        number: 3,
    },
    Limb {
        parts: &["LeftUpperLeg", "LeftLowerLeg", "LeftFoot"],
        pieces: &LEFT,
        worn: &["Pants"],
        number: 4,
    },
    Limb {
        parts: &["RightUpperLeg", "RightLowerLeg", "RightFoot"],
        pieces: &RIGHT,
        worn: &["Pants"],
        number: 5,
    },
    Limb {
        parts: &["Head"],
        pieces: &TORSO,
        worn: &[],
        number: 0,
    },
];

/// The names of the same limbs on a body of six parts.
const CLASSIC: [&str; 6] = [
    "Torso",
    "Left Arm",
    "Right Arm",
    "Left Leg",
    "Right Leg",
    "Head",
];

/// The limb a part is, and which of its parts; `None` for one that stands for a whole.
fn limb_of(name: &str) -> Option<(&'static Limb, Option<usize>)> {
    if let Some(at) = CLASSIC.iter().position(|classic| *classic == name) {
        return Some((&LIMBS[at], None));
    }
    LIMBS.iter().find_map(|limb| {
        let at = limb.parts.iter().position(|part| *part == name)?;
        Some((limb, Some(at)))
    })
}

/// The character a part is a limb of: its parent, if that has a `Humanoid`.
fn wearer(model: &DataModel, part: InstanceId) -> Option<InstanceId> {
    let character = model.parent(part).ok()??;
    let humanoid = model.find_first_child_of_class(character, "Humanoid");
    humanoid.ok()?.map(|_| character)
}

/// Where a part is within its limb's height: the share above it, and its own.
fn share(model: &DataModel, character: InstanceId, limb: &Limb, at: usize) -> (f32, f32) {
    let heights = limb.parts.iter().map(|name| {
        let part = model.find_first_child(character, name).ok().flatten();
        let size = part.and_then(|part| model.read(part).vector("Size"));
        size.map_or(0.0, |size| size[1].abs())
    });
    let heights: Vec<f32> = heights.collect();
    let total: f32 = heights.iter().sum::<f32>().max(f32::EPSILON);
    let above: f32 = heights[..at].iter().sum();
    (above / total, heights[at] / total)
}

/// The width and the height of a face of a block.
fn extent(face: Face, size: [f32; 3]) -> [f32; 2] {
    [face.u_axis(), face.v_axis()].map(|axis| {
        let along: f32 = (0..3).map(|n| axis[n] * size[n]).sum();
        along.abs()
    })
}

/// A face that shows one piece of an image of the given size, and nothing else of it.
fn piece_on(face: Face, size: [f32; 3], [x, y, wide, high]: Piece, of: [f32; 2]) -> Tiling {
    let [across, down] = extent(face, size);
    let tile = [across * of[0] / wide, down * of[1] / high];
    Tiling::Repeat {
        studs_per_tile: tile,
        offset_studs: [x / of[0] * tile[0], y / of[1] * tile[1]],
    }
}

/// The images a part shows because of what its character wears, the lowest first.
pub(crate) fn surfaces(model: &DataModel, part: InstanceId, size: [f32; 3]) -> Vec<Surface> {
    let mut shown = Vec::new();
    let name = model.name(part).unwrap_or_default();
    let Some((limb, at)) = limb_of(&name).filter(|(limb, _)| !limb.worn.is_empty()) else {
        return shown;
    };
    let Some(character) = wearer(model, part) else {
        return shown;
    };
    let last = limb.parts.len() - 1;
    let (above, own) = at.map_or((0.0, 1.0), |at| share(model, character, limb, at));
    for class in limb.worn {
        let Ok(Some(worn)) = model.find_first_child_of_class(character, class) else {
            continue;
        };
        let read = model.read(worn);
        let image = read.content_id(match *class {
            "Shirt" => "ShirtTemplate",
            "Pants" => "PantsTemplate",
            _ => "Graphic",
        });
        if image.is_empty() {
            continue;
        }
        let tint = crate::color(read, "Color3", Color::WHITE);
        let mut show = |face, tiling| {
            shown.push(Surface {
                face,
                image: image.clone(),
                tiling,
                tint,
                transparency: crate::transparency(model, part),
                placing: Placing::default(),
                // Under any decal of the part's own.
                order: i32::MIN,
                maps: None,
                pixelated: false,
            });
        };
        if *class == "ShirtGraphic" {
            // The whole image is the front of the torso.
            let piece = [0.0, above, 1.0, own];
            show(Face::Front, piece_on(Face::Front, size, piece, [1.0; 2]));
            continue;
        }
        // Where two parts of a limb meet, each ends in the row of the front they meet at,
        // so no bare line shows between them.
        let front = limb.pieces[5];
        let row = |down: f32| [front[0], front[1] + down, front[2], 1.0];
        for (face, [x, y, wide, high]) in Face::ALL.into_iter().zip(*limb.pieces) {
            let piece = match face {
                Face::Top if at.unwrap_or(0) != 0 => row(above * front[3]),
                Face::Bottom if at.unwrap_or(last) != last => row((above + own) * front[3] - 1.0),
                Face::Top | Face::Bottom => [x, y, wide, high],
                _ => [x, y + above * high, wide, own * high],
            };
            show(face, piece_on(face, size, piece, SHEET));
        }
    }
    shown
}

/// An asset a property names, by its number or as content.
fn asset(model: &DataModel, id: InstanceId, number: &str, content: &str) -> Option<Rc<str>> {
    let read = model.read(id);
    read.content(content).or_else(|| {
        let id = u64::try_from(read.whole(number, 0)).ok()?;
        (id != 0).then(|| reference_to(id).into())
    })
}

/// The mesh a `CharacterMesh` in the character draws a part of a body of six as.
pub(crate) fn body_mesh(model: &DataModel, part: InstanceId) -> Option<Box<Model>> {
    let name = model.name(part).ok()?;
    let at = CLASSIC.iter().position(|classic| **classic == *name)?;
    let number = LIMBS[at].number;
    let character = wearer(model, part)?;
    let meshes = model.children(character).ok()?.into_iter();
    let mut meshes = meshes.filter(|id| model.is_a(*id, "CharacterMesh") == Ok(true));
    let mesh = meshes.find(|id| model.read(*id).item("BodyPart", 0) == number)?;
    let over = asset(model, mesh, "OverlayTextureId", "OverlayTextureContent");
    let image = over.or_else(|| asset(model, mesh, "BaseTextureId", "BaseTextureContent"));
    Some(Box::new(Model {
        mesh: asset(model, mesh, "MeshId", "MeshContent")?,
        fit: Fit::Times,
        pose: Vec::new(),
        face: Vec::new(),
        double_sided: false,
        shade: Shade::default(),
        fidelity: Fidelity::default(),
        skin: image.map(|image| painted(image, Color::WHITE)),
    }))
}
