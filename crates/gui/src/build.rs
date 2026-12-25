//! Making interfaces of real instances, for the parts of the engine that show some of
//! their own: the prompts of the world and the chat.

use placewright_core::value::{Font, FontStyle, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};

/// Makes an instance of a class with a name and properties, in another. A property the
/// class does not have is left out.
pub fn put(
    model: &mut DataModel,
    parent: Option<InstanceId>,
    class: &str,
    name: &str,
    properties: &[(&str, Value)],
) -> Option<InstanceId> {
    let made = model.create_unchecked(class).ok()?;
    let _ = model.set(made, "Name", Value::string(name));
    dress(model, made, properties);
    let _ = model.set_parent(made, parent);
    Some(made)
}

/// Sets each property that is not what is given already.
pub fn dress(model: &mut DataModel, id: InstanceId, properties: &[(&str, Value)]) {
    for (property, value) in properties {
        if model.get(id, property).as_ref() != Ok(value) {
            let _ = model.set(id, property, value.clone());
        }
    }
}

/// A `UDim2` from its two scales and its two offsets.
pub fn place(scale: [f32; 2], offset: [f32; 2]) -> Value {
    Value::UDim2(UDim2 {
        x: UDim {
            scale: scale[0],
            offset: offset[0].round() as i32,
        },
        y: UDim {
            scale: scale[1],
            offset: offset[1].round() as i32,
        },
    })
}

/// So many pixels.
pub fn pixels(offset: f32) -> Value {
    Value::UDim(UDim {
        scale: 0.0,
        offset: offset.round() as i32,
    })
}

/// A colour of three numbers up to 255.
pub fn colour(rgb: [u8; 3]) -> Value {
    Value::Color3(rgb.map(|n| f32::from(n) / 255.0))
}

/// Rounds the corners of an object by so many pixels, with a `UICorner` in it.
pub fn round(model: &mut DataModel, of: InstanceId, radius: f32) -> Option<InstanceId> {
    let corner = [("CornerRadius", pixels(radius))];
    put(model, Some(of), "UICorner", "Corner", &corner)
}

/// The colours the core interface is made of, for [`colour`]. The default scripts in
/// `assets/scripts` write the same ones out.
pub mod palette {
    /// What lies in the top bar and what stands in the world: its buttons, the prompts.
    pub const DARK: [u8; 3] = [18, 18, 21];
    /// The ground of the chat.
    pub const GROUND: [u8; 3] = [25, 27, 29];
    /// A panel over the game.
    pub const PANEL: [u8; 3] = [31, 32, 37];
    /// A button, or another part, of a panel.
    pub const PART: [u8; 3] = [57, 59, 66];
    /// Words and marks that stand out.
    pub const LIGHT: [u8; 3] = [247, 247, 248];
    /// Words that do not.
    pub const QUIET: [u8; 3] = [188, 190, 200];
    /// Words that say what may be written, or what a prompt is of.
    pub const FAINT: [u8; 3] = [178, 178, 178];
}

/// A face of the family the core interface is written in.
pub fn face(weight: u16) -> Value {
    Value::Font(Font {
        family: "rbxasset://fonts/families/BuilderSans.json".into(),
        weight,
        style: FontStyle::Normal,
    })
}
