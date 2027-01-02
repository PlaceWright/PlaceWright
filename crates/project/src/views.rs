//! Properties that are views of another, as `Position` is of `CFrame`, in instances that are
//! not in our tree yet.
//!
//! A file holds one of a link's properties, and mostly the one the value is stored in. A
//! project may state any of them.

use std::collections::BTreeSet;

use placewright_classdata::names::{data_type, is_saved};
use placewright_classdata::{convert, other_variant, script_name};
use placewright_core::value::{FontStyle, UDim};
use placewright_core::{ClassDb, PropertyLink, Value};
use rbx_dom_weak::{Instance, UstrMap};
use rbx_reflection::DataType;
use rbx_types::{CFrame, Color3, Content, Enum, Font, FontWeight, Matrix3, Ref, Variant};
use rbx_types::{VariantType, Vector3};

/// What a property is called by scripts; a file may have an older name for it.
pub(crate) fn called<'a>(class: &str, name: &'a str) -> &'a str {
    script_name(class, name).unwrap_or(name)
}

type Properties = UstrMap<Variant>;

/// The value of the property `name` of `class` as a file has it, for the types that the
/// properties with views are of.
fn held(class: &str, name: &str, value: &Value) -> Option<Variant> {
    let vector = |v: [f32; 3]| Vector3::new(v[0], v[1], v[2]);
    let kind = match data_type(class, name) {
        Some(DataType::Value(kind)) => Some(*kind),
        _ => None,
    };
    Some(match value {
        Value::Bool(on) => (*on).into(),
        Value::Int(number) if kind == Some(VariantType::Int32) => {
            i32::try_from(*number).ok()?.into()
        }
        Value::Int(number) => (*number).into(),
        Value::Number(number) if kind == Some(VariantType::Float64) => (*number).into(),
        Value::Number(number) => (*number as f32).into(),
        Value::String(text) => text.to_string().into(),
        Value::Vector3(v) => vector(*v).into(),
        Value::CFrame(frame) => {
            let [x, y, z] = frame.rotation.map(vector);
            CFrame::new(vector(frame.position), Matrix3::new(x, y, z)).into()
        }
        Value::Color3([r, g, b]) => Color3::new(*r, *g, *b).into(),
        Value::Enum(item) => Enum::from_u32(item.value).into(),
        Value::UDim(UDim { scale, offset }) => rbx_types::UDim::new(*scale, *offset).into(),
        Value::Content(None) => Content::none().into(),
        Value::Content(Some(uri)) => Content::from(uri.to_string()).into(),
        Value::Font(font) => Font::new(
            &font.family,
            FontWeight::from_u16(font.weight)?,
            match font.style {
                FontStyle::Normal => rbx_types::FontStyle::Normal,
                FontStyle::Italic => rbx_types::FontStyle::Italic,
            },
        )
        .into(),
        Value::Other(other) => other_variant(other)?.clone(),
        _ => return None,
    })
}

/// The value of a link's stored property, as the loader makes it of what is stated: the
/// stored property itself, or else the views in order, each set over what was there.
fn stored(
    classes: &ClassDb,
    class: &str,
    link: &PropertyLink,
    stated: &Properties,
    before: Value,
) -> Value {
    let value = |name: &str, value: &Variant| {
        let kind = classes.property(class, name).map(|it| &it.value_type);
        convert(value, kind, &|_: Ref| None)
    };
    let mut stated: Vec<(&str, &Variant)> = stated.iter().map(|(k, v)| (k.as_str(), v)).collect();
    stated.sort_unstable_by_key(|(name, _)| *name);
    let mut now = before;
    for (name, variant) in &stated {
        let name = called(class, name);
        if let Some(view) = link.view(name) {
            let to = value(name, variant);
            if (view.get)(&now) != to {
                now = (view.set)(&now, to).unwrap_or(now);
            }
        }
    }
    let own = stated
        .iter()
        .rev()
        .find(|(name, _)| called(class, name) == &*link.stored);
    own.map_or(now, |(name, variant)| value(called(class, name), variant))
}

/// The one of a link's properties that files hold, with its value. None if it is of a type
/// no such property is known to have.
fn in_file(class: &str, link: &PropertyLink, value: &Value) -> Option<(String, Variant)> {
    if !is_saved(class, &link.stored) {
        if let Some(view) = link.views.iter().find(|view| is_saved(class, &view.name)) {
            let value = held(class, &view.name, &(view.get)(value))?;
            return Some((view.name.to_string(), value));
        }
    }
    Some((link.stored.to_string(), held(class, &link.stored, value)?))
}

/// The links that the properties of these names take part in, each once.
fn links<'a>(
    classes: &'a ClassDb,
    class: &str,
    names: impl Iterator<Item = &'a str>,
) -> Vec<&'a PropertyLink> {
    let mut seen = BTreeSet::new();
    names
        .filter_map(|name| classes.link(class, name))
        .filter(|link| seen.insert(link.stored.clone()))
        .collect()
}

fn is_of(link: &PropertyLink, name: &str) -> bool {
    *link.stored == *name || link.view(name).is_some()
}

/// Sets what `ours` states over what `theirs` does, whole: an attribute or a tag that only
/// theirs has is gone. What ours states of a view, as `Position`, leaves the rest of what it
/// is a view of. What ours sets along with what it states, as `TextScaled` does
/// `TextWrapped`, it sets over theirs too.
pub(crate) fn set_over(theirs: &mut Instance, mut ours: Properties, classes: &ClassDb) {
    let class = theirs.class;
    let called = |name: &str| called(&class, name).to_owned();
    for name in ours.keys().map(|name| called(name)).collect::<Vec<_>>() {
        // One that stands for several is each of those that ours does not state itself.
        if let Some(spread) = classes.spread(&class, &name) {
            if let Some(value) = ours.remove(&name.as_str().into()) {
                for one in &spread.over {
                    ours.entry((&**one).into()).or_insert_with(|| value.clone());
                }
            }
        }
    }
    let names: Vec<String> = ours.keys().map(|name| called(name)).collect();
    let mut made = Vec::new();
    for link in links(classes, &class, names.iter().map(String::as_str)) {
        let default = classes.default(&class, &link.stored);
        let default = default.cloned().unwrap_or(Value::Nil);
        let before = stored(classes, &class, link, &theirs.properties, default);
        let now = stored(classes, &class, link, &ours, before);
        for pull in link.pulls.iter().filter(|pull| pull.when == now) {
            if !names.iter().any(|name| **name == *pull.name) {
                made.extend(
                    held(&class, &pull.name, &pull.to).map(|to| (pull.name.to_string(), to)),
                );
            }
        }
        if let Some(of) = in_file(&class, link, &now) {
            ours.retain(|name, _| !is_of(link, &called(name)));
            theirs
                .properties
                .retain(|name, _| !is_of(link, &called(name)));
            made.push(of);
        }
    }
    theirs
        .properties
        .retain(|name, _| !names.contains(&called(name)));
    theirs.properties.extend(ours);
    let made = made.into_iter();
    theirs
        .properties
        .extend(made.map(|(name, value)| (name.as_str().into(), value)));
}

/// States each value that is stated by a property files do not hold by the one they do.
pub(crate) fn hold(instance: &mut Instance, classes: &ClassDb) {
    let class = instance.class;
    let names: Vec<String> = instance
        .properties
        .keys()
        .map(|name| called(&class, name).to_owned())
        .filter(|name| !is_saved(&class, name))
        .collect();
    for link in links(classes, &class, names.iter().map(String::as_str)) {
        let default = classes.default(&class, &link.stored);
        let default = default.cloned().unwrap_or(Value::Nil);
        let now = stored(classes, &class, link, &instance.properties, default);
        if let Some((name, value)) = in_file(&class, link, &now) {
            instance
                .properties
                .retain(|name, _| !is_of(link, called(&class, name)));
            instance.properties.insert(name.as_str().into(), value);
        }
    }
}
