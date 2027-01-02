//! What is asked, in words.

use std::fmt;

use placewright_terrain::join::SlotChoice;
use placewright_terrain::Slot;
use rbx_types::Variant;

use super::version::{variant, Key, Val, ROOT};
use super::{Merge, Question, Side, Stated, What, SIDES};
use crate::reader::TARGET;
use crate::writer::print::on_one_line;
use crate::writer::values::attribute;

/// Longer values are cut.
const LONGEST: usize = 80;

/// What a question about one key is about. `stored` is the property that several are views
/// of, where they are asked about together.
pub(super) fn what(key: Option<&Key>, stored: Option<&str>) -> What {
    match key {
        Some(Key::Property(name)) => What::Property(stored.unwrap_or(name).to_owned()),
        Some(Key::Attribute(name)) => match name.strip_prefix(TARGET) {
            Some(property) => What::Property(property.to_owned()),
            None => What::Attribute(name.clone()),
        },
        Some(Key::Field(name)) => What::Field(name.clone()),
        Some(Key::Name) => What::Name,
        Some(Key::Class) | None => What::Class,
    }
}

impl Merge {
    /// What an instance is called on its own, by the first version that has it.
    pub(super) fn short_name(&self, node: usize) -> String {
        let of = [Side::Ours, Side::Theirs, Side::Common].into_iter();
        let mut items = of.filter_map(|side| {
            let item = self.nodes[node].of[side as usize]?;
            Some(&self.versions[side as usize].items[item])
        });
        items.next().map(|it| it.name.clone()).unwrap_or_default()
    }

    /// The names from the top of the file to an instance, with dots between.
    pub(super) fn path_of(&self, node: usize) -> String {
        let of = [Side::Ours, Side::Theirs, Side::Common].into_iter();
        let mut sides = of.filter(|side| self.nodes[node].of[*side as usize].is_some());
        let Some(side) = sides.next() else {
            return String::new();
        };
        let items = &self.versions[side as usize].items;
        let mut names = Vec::new();
        let mut at = self.nodes[node].of[side as usize].unwrap_or(ROOT);
        while at != ROOT {
            names.push(items[at].name.as_str());
            at = items[at].parent;
        }
        names.reverse();
        // The object of a project file, and the field its tree is in.
        let skip = match names.as_slice() {
            [_, "tree", _, ..] if self.versions[0].kind == super::Kind::Project => 2,
            _ => 0,
        };
        names[skip..].join(".")
    }

    /// What a version has of what is asked about together.
    pub(super) fn stated(&self, node: usize, side: Side, keys: &[Key]) -> Stated {
        let class = self.class_in(node, side).unwrap_or_default();
        let one = |key: &Key| match self.val(node, side, key) {
            None => Stated::Nothing,
            Some(Val::Link(to, _)) => Stated::Words(self.path_of(self.of[side as usize][*to])),
            Some(val) => match (variant(key, class, val), val) {
                (Some(value), _) => Stated::Value(value),
                (None, Val::Text(node)) => Stated::Words(on_one_line(node)),
                _ => Stated::Nothing,
            },
        };
        if let [key] = keys {
            return one(key);
        }
        let named = |key: &Key| match key {
            Key::Name => "Name".to_owned(),
            Key::Class => "ClassName".to_owned(),
            Key::Field(name) | Key::Property(name) | Key::Attribute(name) => name.clone(),
        };
        let each = keys.iter().filter_map(|key| match one(key) {
            Stated::Nothing => None,
            value => Some(format!("{} {}", named(key), stated(&value))),
        });
        match each.collect::<Vec<_>>() {
            none if none.is_empty() => Stated::Nothing,
            some => Stated::Words(some.join(", ")),
        }
    }
}

pub(super) fn slot(choice: &SlotChoice) -> String {
    match &choice.slot {
        Slot::Unset => "nothing".to_owned(),
        Slot::Freed => "freed".to_owned(),
        Slot::Set(look) => {
            let name = match look.variant.as_str() {
                "" => look.base.name().to_owned(),
                variant => format!("{variant} on {}", look.base.name()),
            };
            let [r, g, b] = choice.color.unwrap_or(look.color);
            format!("{name} in the colour {r}, {g}, {b}")
        }
    }
}

pub(super) fn stated(value: &Stated) -> String {
    let text = match value {
        Stated::Nothing => return "not stated".to_owned(),
        Stated::Words(words) if words.is_empty() => return "nothing".to_owned(),
        Stated::Words(words) => words.clone(),
        Stated::Value(value) => worded(value),
    };
    if text.chars().count() <= LONGEST {
        return text;
    }
    let cut: String = text.chars().take(LONGEST).collect();
    format!("{cut}...")
}

fn worded(value: &Variant) -> String {
    match value {
        Variant::Enum(item) => format!("item {}", item.to_u32()),
        Variant::BinaryString(bytes) => {
            format!("{} bytes", AsRef::<[u8]>::as_ref(bytes).len())
        }
        Variant::SharedString(shared) => format!("{} bytes", shared.data().len()),
        Variant::String(text) => format!("\"{}\"", text.replace('\n', " ")),
        Variant::CFrame(frame) => {
            let at = frame.position;
            format!("at {}, {}, {}", at.x, at.y, at.z)
        }
        other => match attribute("", other) {
            Some(node) => match node.value {
                // Without the type that is stated with it.
                crate::json::Json::Object(mut fields) if fields.len() == 1 => {
                    fields.pop().map(|(_, node)| on_one_line(&node))
                }
                _ => Some(on_one_line(&node)),
            }
            .unwrap_or_default(),
            None => format!("{other:?}"),
        },
    }
}

impl fmt::Display for Stated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&stated(self))
    }
}

/// What clashes, in one line: "ours" is the version the command writes over.
impl fmt::Display for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match &self.what {
            What::Comments => {
                return f.write_str("both changed the comments in the file");
            }
            What::Deleted { by } => {
                let (by, other) = match by {
                    Side::Theirs => ("theirs", "ours"),
                    _ => ("ours", "theirs"),
                };
                return write!(
                    f,
                    "{} ({}): {by} deleted it, and {other} changed it, or something in it, or \
                     refers to it",
                    self.path, self.class
                );
            }
            What::Area(area) => {
                let corner = |voxel: [i32; 3], by: i32| voxel.map(|at| (at + by) * 4);
                let ([a, b, c], [x, y, z]) = (corner(area.low(), 0), corner(area.high(), 1));
                return write!(
                    f,
                    "{}: both changed {} voxels of the ground between {a}, {b}, {c} and {x}, \
                     {y}, {z}",
                    self.path,
                    area.count()
                );
            }
            What::Slot(slot) => format!("material slot {slot}"),
            What::Property(name) => name.clone(),
            What::Attribute(name) => format!("the attribute {name}"),
            What::Field(name) => format!("\"{name}\""),
            What::Name => "the name".to_owned(),
            What::Class => "the class, with all that is stated of it,".to_owned(),
            What::Parent => "what it is in".to_owned(),
            What::Order => "the order of its children".to_owned(),
        };
        let is_property = matches!(self.what, What::Property(_));
        let said = |value: &Stated| match value {
            Stated::Nothing if is_property => "at its default".to_owned(),
            value => stated(value),
        };
        let [common, mut ours, mut theirs] = self.values.each_ref().map(said);
        let is_turned =
            ours == theirs && matches!(self.values[1], Stated::Value(Variant::CFrame(_)));
        if is_turned {
            ours.push_str(" turned one way");
            theirs.push_str(" turned another");
        }
        if !self.path.is_empty() {
            write!(f, "{}", self.path)?;
            if !self.class.is_empty() {
                write!(f, " ({})", self.class)?;
            }
            f.write_str(": ")?;
        }
        write!(f, "{what} is {ours} in ours and {theirs} in theirs")?;
        if self.at[SIDES[0] as usize].is_some() {
            write!(f, ", and was {common}")?;
        }
        Ok(())
    }
}
