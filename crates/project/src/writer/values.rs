//! Property values as JSON: what [`crate::values`] reads, the other way round.
//!
//! Every value is read back before it is used, so none is written that would be another
//! when it is read. One that has no form in JSON, such as a number that is not one, gives
//! none, and its instance goes in a binary file.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use placewright_classdata::names::{data_type, database};
use placewright_classdata::{convert, script_name};
use placewright_core::ClassDb;
use rbx_reflection::DataType;
use rbx_types::{Attributes, Color3, ContentType, Ref, Variant, VariantType};

use crate::json::{parse, Json, Node};
use crate::values;

/// The value in the one form each kind is written in, whichever a file had it in: a colour
/// as numbers and not bytes, and the text of attributes as text.
pub(crate) fn plain(class: &str, name: &str, value: &Variant) -> Variant {
    match value {
        Variant::Color3uint8(color) if is_kind(class, name, VariantType::Color3) => {
            Color3::from(*color).into()
        }
        Variant::Attributes(attributes) => {
            let attributes = attributes
                .iter()
                .map(|(name, value)| (name.clone(), plain_attribute(value)));
            attributes.collect::<Attributes>().into()
        }
        other => other.clone(),
    }
}

pub(crate) fn plain_attribute(value: &Variant) -> Variant {
    match value {
        Variant::BinaryString(bytes) => match std::str::from_utf8(bytes.as_ref()) {
            Ok(text) => text.into(),
            Err(_) => value.clone(),
        },
        other => other.clone(),
    }
}

fn is_kind(class: &str, name: &str, kind: VariantType) -> bool {
    matches!(data_type(class, name), Some(DataType::Value(found)) if *found == kind)
}

/// The properties that files store and Rojo 7.7.0 does not know, as `Class.Property` with the
/// class that has it, and the items of enums it does not know, as `Enum.Name.Item`. One
/// whose type is not stated would stop Rojo from building the project.
const NEWER: &str = include_str!("newer.txt");

fn is_listed(line: &str) -> bool {
    static LINES: OnceLock<HashSet<&str>> = OnceLock::new();
    let lines = LINES.get_or_init(|| NEWER.lines().collect());
    lines.contains(line)
}

/// Whether Rojo does not know the type of a property.
fn is_newer(class: &str, name: &str) -> bool {
    let mut at = database().classes.get(class);
    while let Some(here) = at {
        if here.properties.contains_key(name) {
            return is_listed(&format!("{}.{name}", here.name));
        }
        at = here
            .superclass
            .and_then(|name| database().classes.get(name));
    }
    false
}

/// The value of a property. `typed` states its type even where that is not needed.
pub(crate) fn property(class: &str, name: &str, value: &Variant, typed: bool) -> Option<Node> {
    let value = plain(class, name, value);
    let same = |node: &Node| match values::property(class, name, node) {
        Ok(read) => plain(class, name, &read) == value,
        Err(_) => false,
    };
    let short = data_type(class, name).filter(|_| !typed && !is_newer(class, name));
    let short = short.and_then(|kind| implicit(kind, &value)).filter(same);
    short.or_else(|| explicit(&value).filter(same))
}

/// The value of an attribute.
pub(crate) fn attribute(name: &str, value: &Variant) -> Option<Node> {
    let value = plain_attribute(value);
    let node = match &value {
        Variant::Bool(is) => Node::new(Json::Bool(*is)),
        Variant::String(text) => string(text),
        Variant::Float64(number) => serialized(serde_json::to_string(number))?,
        other => explicit(other)?,
    };
    let read = values::attribute(name, &node).ok()?;
    (read == value).then_some(node)
}

/// Each attribute by its name, or none where one has no form in JSON.
pub(crate) fn attributes(value: &Variant) -> Option<Vec<(String, Node)>> {
    let Variant::Attributes(attributes) = value else {
        return None;
    };
    let each = attributes.iter();
    each.map(|(name, value)| Some((name.clone(), attribute(name, value)?)))
        .collect()
}

fn string(text: &str) -> Node {
    Node::new(Json::String(text.to_owned()))
}

/// What `serde` writes, with every number in its shortest form.
fn serialized(text: serde_json::Result<String>) -> Option<Node> {
    let mut node = parse(&text.ok()?).ok()??;
    shorten(&mut node);
    Some(node)
}

/// Takes `.0` off whole numbers.
fn shorten(node: &mut Node) {
    match &mut node.value {
        Json::Number(text) => {
            if let Some(whole) = text.strip_suffix(".0") {
                *text = whole.to_owned();
            }
        }
        Json::Array(items) => items.iter_mut().for_each(shorten),
        Json::Object(fields) => fields.iter_mut().for_each(|(_, of)| shorten(of)),
        _ => {}
    }
}

/// With its type, as `{"Vector3": [1, 2, 3]}`.
fn explicit(value: &Variant) -> Option<Node> {
    if matches!(value, Variant::Ref(_)) {
        return None;
    }
    serialized(serde_json::to_string(value))
}

/// Without its type, which is the property's.
fn implicit(kind: &DataType<'_>, value: &Variant) -> Option<Node> {
    let named = match (kind, value) {
        (DataType::Enum(named), Variant::Enum(item)) => Some((*named, item.to_u32())),
        _ => None,
    };
    if let Some((named, number)) = named {
        let items = &database().enums.get(named)?.items;
        let names = items.iter().filter(|(_, item)| **item == number);
        let name = names.map(|(name, _)| *name).min()?;
        return (!is_listed(&format!("Enum.{named}.{name}"))).then(|| string(name));
    }
    match value {
        Variant::Content(content) => match content.value() {
            ContentType::Uri(uri) => Some(string(uri)),
            _ => None,
        },
        Variant::CFrame(frame) => {
            let (at, turn) = (frame.position, frame.orientation);
            let rows = [at, turn.x, turn.y, turn.z];
            let numbers = rows.map(|row| [row.x, row.y, row.z]).concat();
            serialized(serde_json::to_string(&numbers))
        }
        Variant::Bool(_)
        | Variant::Float32(_)
        | Variant::Float64(_)
        | Variant::Int32(_)
        | Variant::Int64(_)
        | Variant::String(_)
        | Variant::ContentId(_)
        | Variant::Tags(_)
        | Variant::Vector2(_)
        | Variant::Vector3(_)
        | Variant::Color3(_)
        | Variant::Font(_)
        | Variant::MaterialColors(_) => {
            let Json::Object(mut fields) = explicit(value)?.value else {
                return None;
            };
            fields.pop().map(|(_, node)| node)
        }
        _ => None,
    }
}

/// What each class has where nothing states a property.
pub(crate) struct Defaults<'a> {
    classes: &'a ClassDb,
    known: HashMap<String, HashMap<&'static str, Variant>>,
}

impl<'a> Defaults<'a> {
    pub fn new(classes: &'a ClassDb) -> Defaults<'a> {
        Defaults {
            classes,
            known: HashMap::new(),
        }
    }

    pub fn of(&mut self, class: &str, name: &str) -> Option<&Variant> {
        if !self.known.contains_key(class) {
            self.known.insert(class.to_owned(), stated(class));
        }
        self.known.get(class)?.get(name)
    }

    /// Whether the property is the same when nothing states it: in Studio, by the
    /// reflection database, and here, by the class data, which has a few of its own.
    pub fn has(&mut self, class: &str, name: &str, value: &Variant) -> bool {
        let value = plain(class, name, value);
        if self.of(class, name) != Some(&value) {
            return false;
        }
        let Some(ours) = self.classes.default(class, name) else {
            return true;
        };
        let kind = self.classes.property(class, name);
        let kind = kind.map(|property| &property.value_type);
        let value = convert(&value, kind, &|_: Ref| None);
        // Values the core keeps whole are not compared by what is in them.
        matches!(value, placewright_core::Value::Other(_)) || value == *ours
    }
}

/// The defaults of a class by their names for scripts.
fn stated(class: &str) -> HashMap<&'static str, Variant> {
    let mut all = HashMap::new();
    let mut at = database().classes.get(class);
    while let Some(here) = at {
        for (stored, value) in &here.default_properties {
            let name = script_name(class, stored).unwrap_or(stored);
            all.entry(name).or_insert_with(|| plain(class, name, value));
        }
        at = here
            .superclass
            .and_then(|name| database().classes.get(name));
    }
    all
}

/// Whether it is an empty list of tags, an empty map of attributes or an empty text of
/// bookkeeping, which is the same as none.
pub(crate) fn is_nothing(name: &str, value: &Variant) -> bool {
    match value {
        Variant::Tags(tags) => tags.is_empty(),
        Variant::Attributes(attributes) => attributes.is_empty(),
        Variant::BinaryString(bytes) if ["Tags", "Attributes", OVERRIDES].contains(&name) => {
            let bytes: &[u8] = bytes.as_ref();
            bytes.is_empty()
        }
        Variant::SharedString(shared) if name == "Tags" => shared.data().is_empty(),
        _ => false,
    }
}

const OVERRIDES: &str = "SerializedOverrides";
