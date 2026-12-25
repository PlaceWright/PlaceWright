//! The hair, faces and clothes that are ours and that a player may choose in any game.
//! The images and meshes are made in `placewright-scene` (`pictures/wardrobe.rs`).
//!
//! Each has an asset id below zero, which no asset of a game's has, so a
//! `HumanoidDescription` names one as it does any other.

use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

/// What a piece is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Hair,
    Face,
    Shirt,
    Pants,
}

/// One piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub id: i64,
    pub name: &'static str,
    pub sort: Sort,
    /// The content name of its image, or of its mesh if it is hair.
    pub content: &'static str,
    /// The colour of hair.
    pub color: [u8; 3],
}

const NONE: [u8; 3] = [255; 3];
const BROWN: [u8; 3] = [92, 60, 40];
const BLACK: [u8; 3] = [38, 34, 36];
const BLOND: [u8; 3] = [222, 184, 104];
const RED: [u8; 3] = [168, 78, 42];

macro_rules! pieces {
    ($($id:literal $name:literal $sort:ident $content:literal $color:ident;)*) => {
        [$(Piece {
            id: -$id,
            name: $name,
            sort: Sort::$sort,
            content: concat!("placewright://avatar/", $content),
            color: $color,
        },)*]
    };
}

/// Every piece, in the order a player is offered them. An id once given stays that
/// piece's: the looks that players keep name it.
pub const PIECES: [Piece; 29] = pieces![
    101 "Short, brown" Hair "hair/short" BROWN;
    102 "Short, black" Hair "hair/short" BLACK;
    103 "Short, blond" Hair "hair/short" BLOND;
    104 "Short, red" Hair "hair/short" RED;
    111 "Long, brown" Hair "hair/long" BROWN;
    112 "Long, black" Hair "hair/long" BLACK;
    113 "Long, blond" Hair "hair/long" BLOND;
    114 "Long, red" Hair "hair/long" RED;
    121 "Curly, brown" Hair "hair/curly" BROWN;
    122 "Curly, black" Hair "hair/curly" BLACK;
    123 "Curly, blond" Hair "hair/curly" BLOND;
    124 "Curly, red" Hair "hair/curly" RED;
    131 "Bun, brown" Hair "hair/bun" BROWN;
    132 "Bun, black" Hair "hair/bun" BLACK;
    133 "Bun, blond" Hair "hair/bun" BLOND;
    134 "Bun, red" Hair "hair/bun" RED;
    201 "Smile" Face "face" NONE;
    202 "Wink" Face "faces/wink" NONE;
    203 "Calm" Face "faces/calm" NONE;
    204 "Grin" Face "faces/grin" NONE;
    205 "Shades" Face "faces/shades" NONE;
    301 "Striped" Shirt "clothes/shirt-striped" NONE;
    302 "Hoodie" Shirt "clothes/shirt-hoodie" NONE;
    303 "Checked" Shirt "clothes/shirt-checked" NONE;
    304 "Plain" Shirt "clothes/shirt-plain" NONE;
    401 "Navy" Pants "clothes/pants-navy" NONE;
    402 "Jeans" Pants "clothes/pants-jeans" NONE;
    403 "Shorts" Pants "clothes/pants-shorts" NONE;
    404 "Joggers" Pants "clothes/pants-joggers" NONE;
];

/// Each mesh of hair: its size and where its middle is, seen from that of the head, in
/// studs. A test of `placewright-assets` holds the meshes to it.
pub const HAIR: [(&str, [f32; 3], [f32; 3]); 4] = [
    (
        "placewright://avatar/hair/short",
        [1.35, 0.846, 1.35],
        [0.0, 0.258, -0.009],
    ),
    (
        "placewright://avatar/hair/long",
        [1.4, 1.671, 1.402],
        [0.0, -0.155, 0.0],
    ),
    (
        "placewright://avatar/hair/curly",
        [1.579, 1.021, 1.579],
        [0.0, 0.17, 0.0],
    ),
    (
        "placewright://avatar/hair/bun",
        [1.356, 1.241, 1.358],
        [0.0, 0.421, 0.0],
    ),
];

/// Half the height of the default rig's head, whose middle the hair is made round.
const CROWN: f32 = 0.591;

pub fn piece(id: i64) -> Option<&'static Piece> {
    PIECES.iter().find(|piece| piece.id == id)
}

/// Makes the model that a piece's id stands for, out of the tree, as a game's own models
/// are held.
pub(crate) fn build(model: &mut DataModel, piece: &Piece) -> Result<InstanceId, Error> {
    let holder = model.create("Model")?;
    let image = Value::Content(Some(piece.content.into()));
    let class = match piece.sort {
        Sort::Hair => "Accessory",
        Sort::Face => "Decal",
        Sort::Shirt => "Shirt",
        Sort::Pants => "Pants",
    };
    let made = model.create(class)?;
    model.set(made, "Name", Value::string(piece.name))?;
    match piece.sort {
        Sort::Hair => hair(model, made, piece)?,
        Sort::Face => model.set(made, "TextureContent", image)?,
        // The property is text in one of the two kinds of class data and content in the
        // other.
        Sort::Shirt => super::dress::set_image(model, made, "ShirtTemplate", piece.content)?,
        Sort::Pants => super::dress::set_image(model, made, "PantsTemplate", piece.content)?,
    }
    model.set_parent(made, Some(holder))?;
    Ok(holder)
}

fn hair(model: &mut DataModel, accessory: InstanceId, piece: &Piece) -> Result<(), Error> {
    let bounds = HAIR
        .iter()
        .find(|(content, _, _)| *content == piece.content);
    let (size, middle) = bounds.map_or(([1.0; 3], [0.0; 3]), |(_, size, middle)| (*size, *middle));
    if let Some(kind) = model.class_db().enum_item("AccessoryType", "Hair") {
        let kind = Value::enum_item("AccessoryType", kind.value);
        model.set(accessory, "AccessoryType", kind)?;
    }
    let handle = model.create("MeshPart")?;
    let color = piece.color.map(|n| f32::from(n) / 255.0);
    for (name, value) in [
        ("Name", Value::string(placewright_core::players::HANDLE)),
        ("Size", Value::Vector3(size)),
        ("Color", Value::Color3(color)),
        ("CanCollide", Value::Bool(false)),
        ("CanQuery", Value::Bool(false)),
        ("CanTouch", Value::Bool(false)),
    ] {
        model.set(handle, name, value)?;
    }
    if let Some(smooth) = model.class_db().enum_item("Material", "SmoothPlastic") {
        let smooth = Value::enum_item("Material", smooth.value);
        model.set(handle, "Material", smooth)?;
    }
    let mesh = Value::Content(Some(piece.content.into()));
    model.set_unchecked(handle, "MeshContent", mesh)?;
    let at = model.create("Attachment")?;
    model.set(at, "Name", Value::string("HairAttachment"))?;
    // The top of the head, seen from the middle of the mesh.
    let [x, y, z] = middle;
    let top = CFrame::from_position([-x, CROWN - y, -z]);
    model.set(at, "CFrame", Value::CFrame(top))?;
    model.set_parent(at, Some(handle))?;
    model.set_parent(handle, Some(accessory))
}
