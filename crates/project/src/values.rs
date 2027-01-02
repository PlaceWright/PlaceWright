//! Property values in project, model and meta files: implicit, whose type is the
//! property's, and explicit, as `{"Vector3": [1, 2, 3]}`.

use placewright_classdata::names::{data_type, database};
use rbx_reflection::DataType;
use rbx_types::{
    Attributes, CFrame, Color3, Content, ContentId, Enum, Font, MaterialColors, Matrix3, Tags,
    Variant, VariantType, Vector2, Vector3,
};

use crate::json::{Json, Node};

/// What is wrong with a value, and what to do.
pub(crate) type Wrong = (String, String);

/// The value of a property of a class.
pub(crate) fn property(class: &str, name: &str, node: &Node) -> Result<Variant, Wrong> {
    let of = format!("{class}.{name}");
    let explicit = explicit(node);
    if let Some(Ok(value)) = explicit {
        return check(&of, value);
    }
    let Some(kind) = data_type(class, name) else {
        if let Some(Err(why)) = explicit {
            return Err(malformed(&of, &why));
        }
        return Err((
            format!("{of} is not a property that is known"),
            "Correct its name, or state its type, as in {\"Float32\": 1}".to_owned(),
        ));
    };
    if let Some(value) = implicit(kind, node) {
        return Ok(value);
    }
    if let Some(Err(why)) = explicit {
        return Err(malformed(&of, &why));
    }
    Err(unfit(class, name, kind, node))
}

/// The value of an attribute.
pub(crate) fn attribute(name: &str, node: &Node) -> Result<Variant, Wrong> {
    let of = format!("the attribute \"{name}\"");
    match &node.value {
        Json::Bool(is) => return Ok((*is).into()),
        Json::String(text) => return Ok(text.clone().into()),
        Json::Number(_) => return Ok(node.number().unwrap_or_default().into()),
        _ => {}
    }
    match explicit(node) {
        Some(Ok(Variant::Enum(_))) => Err((
            format!("{of} is an enum item whose enum is not said"),
            "Write it as {\"EnumItem\": {\"type\": \"Material\", \"value\": 256}}".to_owned(),
        )),
        Some(Ok(value)) => Ok(value),
        Some(Err(why)) => Err(malformed(&of, &why)),
        None => Err((
            format!("the type of {of} cannot be told from {}", node.kind()),
            "State it, as in {\"Vector3\": [1, 2, 3]}".to_owned(),
        )),
    }
}

fn malformed(of: &str, why: &str) -> Wrong {
    (
        format!("the value of {of} does not fit the type it states: {why}"),
        "Write it as Rojo's page on properties does, or leave the type out".to_owned(),
    )
}

/// The value where the node states its type, or why it is not one of that type. None
/// where it states none.
fn explicit(node: &Node) -> Option<Result<Variant, String>> {
    let Json::Object(fields) = &node.value else {
        return None;
    };
    let [(name, _)] = fields.as_slice() else {
        return None;
    };
    serde_json::from_value::<VariantType>(name.as_str().into()).ok()?;
    Some(serde_json::from_value(node.plain()).map_err(|why| why.to_string()))
}

fn check(of: &str, value: Variant) -> Result<Variant, Wrong> {
    let Variant::Attributes(attributes) = &value else {
        return Ok(value);
    };
    if attributes
        .iter()
        .any(|(_, of)| matches!(of, Variant::Enum(_)))
    {
        return Err((
            format!("{of} has an enum item whose enum is not said"),
            "Write it as {\"EnumItem\": {\"type\": \"Material\", \"value\": 256}}".to_owned(),
        ));
    }
    Ok(value)
}

/// The value as one of the property's type, where the node can be one without saying so.
fn implicit(kind: &DataType<'_>, node: &Node) -> Option<Variant> {
    let text = || node.text().map(str::to_owned);
    let f = |number: f64| number as f32;
    let kind = match kind {
        DataType::Enum(named) => {
            let item = database().enums.get(named)?.items.get(node.text()?)?;
            return Some(Enum::from_u32(*item).into());
        }
        DataType::Value(kind) => kind,
        _ => return None,
    };
    Some(match kind {
        VariantType::Bool => match &node.value {
            Json::Bool(is) => (*is).into(),
            _ => return None,
        },
        VariantType::Float32 => f(node.number()?).into(),
        VariantType::Float64 => node.number()?.into(),
        // A fraction is cut off, and a number too large becomes the largest.
        VariantType::Int32 => (node.number()? as i32).into(),
        VariantType::Int64 => (node.number()? as i64).into(),
        VariantType::String => text()?.into(),
        VariantType::ContentId => ContentId::from(text()?).into(),
        VariantType::Content => Content::from(text()?).into(),
        VariantType::Tags => {
            let Json::Array(items) = &node.value else {
                return None;
            };
            let tags: Option<Vec<String>> = items
                .iter()
                .map(|tag| tag.text().map(str::to_owned))
                .collect();
            Tags::from(tags?).into()
        }
        VariantType::Vector2 => {
            let [x, y] = node.numbers()?;
            Vector2::new(f(x), f(y)).into()
        }
        VariantType::Vector3 => {
            let [x, y, z] = node.numbers()?;
            Vector3::new(f(x), f(y), f(z)).into()
        }
        VariantType::Color3 => {
            let [r, g, b] = node.numbers()?;
            Color3::new(f(r), f(g), f(b)).into()
        }
        VariantType::CFrame => {
            let n: [f64; 12] = node.numbers()?;
            let row = |at: usize| Vector3::new(f(n[at]), f(n[at + 1]), f(n[at + 2]));
            CFrame::new(row(0), Matrix3::new(row(3), row(6), row(9))).into()
        }
        VariantType::Attributes => serde_json::from_value::<Attributes>(node.plain())
            .ok()?
            .into(),
        VariantType::Font => serde_json::from_value::<Font>(node.plain()).ok()?.into(),
        VariantType::MaterialColors => serde_json::from_value::<MaterialColors>(node.plain())
            .ok()?
            .into(),
        _ => return None,
    })
}

/// Why a value is not one the property can have.
fn unfit(class: &str, name: &str, kind: &DataType<'_>, node: &Node) -> Wrong {
    let of = format!("{class}.{name}");
    let found = match node.text() {
        Some(text) => format!("\"{text}\""),
        None => node.kind().to_owned(),
    };
    let kind = match kind {
        DataType::Enum(named) => {
            let items = database().enums.get(named).map(|of| &of.items);
            let mut items: Vec<&str> = items.into_iter().flatten().map(|(name, _)| *name).collect();
            items.sort_unstable();
            let more = if items.len() > 12 { " and others" } else { "" };
            items.truncate(12);
            return (
                format!("{of} is an item of {named}, and {found} is not one"),
                format!("Give the name of an item: {}{more}", items.join(", ")),
            );
        }
        DataType::Value(kind) => *kind,
        _ => return (format!("{of} cannot be set"), "Leave it out".to_owned()),
    };
    if kind == VariantType::Ref {
        return (
            format!("{of} is a reference, which cannot be stated as a property"),
            format!(
                "Give the instance it refers to an `id`, and this one the attribute \
                 \"Rojo_Target_{name}\" with that id"
            ),
        );
    }
    let fix = match kind {
        VariantType::Bool => "Give true or false".to_owned(),
        VariantType::Float32 | VariantType::Float64 => "Give a number".to_owned(),
        VariantType::Int32 | VariantType::Int64 => "Give a whole number".to_owned(),
        VariantType::String | VariantType::ContentId | VariantType::Content => {
            "Give text in quotes".to_owned()
        }
        VariantType::Tags => "Give a list of names".to_owned(),
        VariantType::Vector2 => "Give a list of 2 numbers".to_owned(),
        VariantType::Vector3 | VariantType::Color3 => "Give a list of 3 numbers".to_owned(),
        VariantType::CFrame => "Give a list of 12 numbers".to_owned(),
        VariantType::Attributes => {
            "Give an object whose values state their types, as in {\"Speed\": {\"Float64\": 1}}"
                .to_owned()
        }
        VariantType::Font => "Give its `family`, `weight` and `style`".to_owned(),
        VariantType::MaterialColors => {
            "Give the names of materials, each with 3 numbers from 0 to 255".to_owned()
        }
        other => format!("State its type with it, as in {{\"{other:?}\": ...}}"),
    };
    (format!("{of} is a {kind:?}, and {found} is not one"), fix)
}
