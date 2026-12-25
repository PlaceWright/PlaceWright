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

/// A face of the family the core interface is written in.
pub fn face(weight: u16) -> Value {
    Value::Font(Font {
        family: "rbxasset://fonts/families/BuilderSans.json".into(),
        weight,
        style: FontStyle::Normal,
    })
}
