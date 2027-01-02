//! The texts of a game's source, found and changed where they are: for what goes by a name
//! that may be written anywhere, as the path of an asset.

use std::ops::Range;
use std::path::Path;

use rbx_dom_weak::{ustr, WeakDom};
use rbx_types::{ContentId, ContentType, Ref, Variant};

use crate::{json, writer, Problem};

/// Where a text of a tree is.
#[derive(Clone, Copy)]
pub struct TextAt<'d> {
    dom: &'d WeakDom,
    id: Ref,
    /// The property, or the attribute, it is in.
    pub property: &'d str,
    /// Whether it is the source of a script.
    pub is_source: bool,
}

impl TextAt<'_> {
    /// The instance's own name after those it is in, as `Workspace.Floor.Decal`.
    pub fn full_name(&self) -> String {
        let mut names = Vec::new();
        let mut next = self.dom.get_by_ref(self.id);
        while let Some(instance) = next {
            next = self.dom.get_by_ref(instance.parent());
            // The top of a tree is not named, nor is the place.
            if next.is_some() && instance.class.as_str() != "DataModel" {
                names.push(instance.name.as_str());
            }
        }
        names.reverse();
        names.join(".")
    }
}

/// Shows each text in the properties and the attributes of a tree that may name something:
/// content, fonts, strings and the sources of scripts. What `turn` gives takes its place.
/// Returns how many did.
pub fn each_text(
    dom: &mut WeakDom,
    turn: &mut dyn FnMut(TextAt<'_>, &str) -> Option<String>,
) -> usize {
    let mut changes: Vec<(Ref, String, Variant)> = Vec::new();
    for instance in dom.descendants() {
        let class = instance.class.as_str();
        let is_script = matches!(class, "Script" | "LocalScript" | "ModuleScript");
        let mut properties: Vec<_> = instance.properties.iter().collect();
        properties.sort_by_key(|(name, _)| name.as_str());
        for (name, value) in properties {
            let mut turn = |property: &str, text: &str| {
                let at = TextAt {
                    dom,
                    id: instance.referent(),
                    property,
                    is_source: is_script && property == "Source",
                };
                turn(at, text)
            };
            if let Some(turned) = turned(value, name.as_str(), &mut turn) {
                changes.push((instance.referent(), name.as_str().to_owned(), turned));
            }
        }
    }
    let count = changes.len();
    for (id, name, value) in changes {
        if let Some(instance) = dom.get_by_ref_mut(id) {
            instance.properties.insert(ustr(&name), value);
        }
    }
    count
}

/// A value with its texts turned, if any is.
fn turned(
    value: &Variant,
    name: &str,
    turn: &mut dyn FnMut(&str, &str) -> Option<String>,
) -> Option<Variant> {
    Some(match value {
        Variant::String(text) => Variant::String(turn(name, text)?),
        Variant::ContentId(id) => Variant::ContentId(ContentId::from(turn(name, id.as_str())?)),
        Variant::Content(content) => match content.value() {
            ContentType::Uri(uri) => {
                Variant::Content(rbx_types::Content::from_uri(turn(name, uri)?))
            }
            _ => return None,
        },
        Variant::Font(font) => {
            let mut font = font.clone();
            let family = turn(name, &font.family);
            let face = font
                .cached_face_id
                .as_deref()
                .and_then(|face| turn(name, face));
            if family.is_none() && face.is_none() {
                return None;
            }
            font.family = family.unwrap_or(font.family);
            font.cached_face_id = face.or(font.cached_face_id);
            Variant::Font(font)
        }
        Variant::Attributes(attributes) => {
            let mut made = attributes.clone();
            let mut any = false;
            for (key, value) in attributes.iter() {
                // An attribute holds no source, whatever it is called.
                let mut turn = |_: &str, text: &str| turn(&format!("{name}.{key}"), text);
                if let Some(value) = turned(value, key, &mut turn) {
                    made.insert(key.clone(), value);
                    any = true;
                }
            }
            if !any {
                return None;
            }
            Variant::Attributes(made)
        }
        _ => return None,
    })
}

/// A text in a JSON file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonText {
    /// Where it is, its quotes with it, in bytes of the file.
    pub range: Range<usize>,
    /// Its line, from 1.
    pub line: usize,
    pub text: String,
}

/// Every text that is a value in a JSON file, which may have comments and trailing commas,
/// in the file's order. An error is the line and what is wrong there.
pub fn json_texts(text: &str) -> Result<Vec<JsonText>, (usize, String)> {
    fn list(node: json::Node, mark: usize, found: &mut Vec<JsonText>) {
        match node.value {
            json::Json::String(text) => found.push(JsonText {
                range: node.span.start + mark..node.span.end + mark,
                line: node.line,
                text,
            }),
            json::Json::Array(items) => items.into_iter().for_each(|it| list(it, mark, found)),
            json::Json::Object(fields) => {
                fields.into_iter().for_each(|(_, it)| list(it, mark, found));
            }
            _ => {}
        }
    }
    let mark = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let mut found = Vec::new();
    if let Some(node) = json::parse(text)? {
        list(node, mark, &mut found);
    }
    Ok(found)
}

/// Puts the bytes in the place of what a file holds, whole or not at all.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), Problem> {
    writer::disk::replace(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::InstanceBuilder;
    use rbx_types::{Attributes, Content, Font};

    #[test]
    fn every_text_of_a_tree_is_shown_and_may_be_turned() {
        let attributes = Attributes::new()
            .with("Picture", Variant::String("a".to_owned()))
            .with("Size", Variant::Float64(1.0));
        let image = InstanceBuilder::new("ImageLabel")
            .with_name("Image")
            .with_property("Image", ContentId::from("a"))
            .with_property("ImageContent", Content::from_uri("a"))
            .with_property("FontFace", Font::regular("a"))
            .with_property("Attributes", attributes);
        let script = InstanceBuilder::new("ModuleScript")
            .with_name("Main")
            .with_property("Source", "a")
            .with_child(image);
        let mut dom = WeakDom::new(InstanceBuilder::new("DataModel").with_child(script));
        let mut seen = Vec::new();
        let turned = each_text(&mut dom, &mut |at, text| {
            seen.push((at.full_name(), at.property.to_owned(), at.is_source));
            (text == "a").then(|| "b".to_owned())
        });
        assert_eq!(turned, 5);
        seen.sort();
        let image = |property: &str| ("Main.Image".to_owned(), property.to_owned(), false);
        assert_eq!(
            seen,
            [
                ("Main".to_owned(), "Source".to_owned(), true),
                image("Attributes.Picture"),
                image("FontFace"),
                image("Image"),
                image("ImageContent"),
            ]
        );
        assert_eq!(
            each_text(&mut dom, &mut |_, text| (text == "a").then(String::new)),
            0
        );
    }

    #[test]
    fn the_texts_of_a_json_file_are_where_they_are_said_to_be() {
        let text = "\u{feff}{ // one\n \"a\": [\"b\\u0041\", 1],\n \"c\": {\"d\": \"e\"},}";
        let found = json_texts(text).unwrap();
        let told: Vec<_> = found
            .iter()
            .map(|it| (&text[it.range.clone()], it.line, it.text.as_str()))
            .collect();
        assert_eq!(told, [("\"b\\u0041\"", 2, "bA"), ("\"e\"", 3, "e")]);
        assert!(json_texts("{").is_err());
        assert!(json_texts("").unwrap().is_empty());
    }
}
