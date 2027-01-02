//! The joined tree as JSON: the text of one version with only what the join changed in it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::shape::{Got, Shape};
use super::version::{is_same, Group, Key, Kind, Val, ROOT};
use super::{Merge, Side};
use crate::json::{parse, Json, Node};
use crate::reader::ID;
use crate::writer::changes::rank;
use crate::writer::edit::{self, indent, Edit};
use crate::writer::print::{print, quoted, Out, Style};
use crate::writer::values::property;
use crate::Problem;

const MARK: &str = "\u{feff}";

/// What is to be in an object or a list, in order.
enum Entry {
    /// The field or item of this number, where it is.
    Kept(usize),
    /// One that is not there yet, with its name.
    New(String),
}

/// The text that is written over, and the changes to it.
struct Writer<'m> {
    merge: &'m Merge,
    shape: Shape,
    /// Whose text comes first.
    order: [Side; 4],
    styles: [Style; 3],
}

impl Merge {
    pub(super) fn json(&self, unanswered: Side) -> Result<Vec<u8>, Problem> {
        let base = self.base(unanswered);
        let writer = Writer {
            merge: self,
            shape: self.shape(unanswered),
            order: [base, Side::Ours, Side::Theirs, Side::Common],
            styles: self.versions.each_ref().map(|it| Style::of(&it.text)),
        };
        let version = &self.versions[base as usize];
        let has_top = !version.items[ROOT].children.is_empty();
        let text = match writer.shape.children[ROOT].first() {
            None if has_top => String::new(),
            None => version.text.clone(),
            Some(top) => {
                let (side, item) = writer.from(*top);
                if side == base {
                    let mut edits = Vec::new();
                    writer.object(*top, side, item, &mut edits);
                    edit::apply(&version.text, edits)
                } else {
                    let style = &writer.styles[side as usize];
                    format!("{}{}", writer.whole(*top, "", style), style.line_end)
                }
            }
        };
        match parse(&text) {
            Ok(_) => {}
            Err((line, what)) => {
                return Err(self.unreadable(&format!("line {line} would have {what}")))
            }
        }
        let mark = if version.has_mark { MARK } else { "" };
        Ok(format!("{mark}{text}").into_bytes())
    }
}

impl Writer<'_> {
    /// The version whose text an instance is written from, and its number there.
    fn from(&self, node: usize) -> (Side, usize) {
        let of = &self.merge.nodes[node].of;
        let mut all = self.order.into_iter();
        let found = all.find_map(|side| Some((side, of[side as usize]?)));
        found.expect("one version has it")
    }

    /// An instance as text of its own, set in by `to`, in the style of another text.
    fn whole(&self, node: usize, to: &str, style: &Style) -> String {
        let (side, item) = self.from(node);
        let version = &self.merge.versions[side as usize];
        let spot = version.items[item].spot.as_ref();
        let span = spot.expect("an item of a JSON file").object.span.clone();
        let mut edits = Vec::new();
        self.object(node, side, item, &mut edits);
        for (range, _) in &mut edits {
            *range = range.start - span.start..range.end - span.start;
        }
        let text = edit::apply(&version.text[span.clone()], edits);
        let (from, own) = (
            indent(&version.text, span.start),
            &self.styles[side as usize],
        );
        let mut made = String::with_capacity(text.len());
        // No text in quotes has a line end in it.
        for (at, line) in text.lines().enumerate() {
            if at == 0 {
                made.push_str(line);
                continue;
            }
            made.push_str(style.line_end);
            let mut rest = line.strip_prefix(from).unwrap_or(line.trim_start());
            if !rest.is_empty() {
                made.push_str(to);
            }
            if own.unit != style.unit {
                while let Some(less) = rest.strip_prefix(own.unit.as_str()) {
                    made.push_str(&style.unit);
                    rest = less;
                }
            }
            made.push_str(rest);
        }
        made
    }

    /// What the joined file states, as JSON. A value that is as it is in `side` gives its
    /// own node there.
    fn value(&self, node: usize, key: &Key) -> Option<Node> {
        let text = |text: &str| Node::new(Json::String(text.to_owned()));
        if let Some(given) = self.shape.given.get(&node) {
            if *key == self.id_key(node) {
                return Some(text(given));
            }
        }
        match self.merge.get(node, key, self.shape.unanswered)? {
            Got::Of(side, Val::Link(to, _)) => {
                let to = self.merge.of[side as usize][*to];
                let id = self.merge.link_text(key, to, &self.shape);
                id.as_deref().map(text)
            }
            Got::Of(_, Val::Text(value)) => Some(value.clone()),
            Got::Made(Val::Value(value)) => {
                let Key::Property(name) = key else {
                    return None;
                };
                let class = self.merge.class_of(node, &self.shape);
                property(&class, name, value, false)
            }
            _ => None,
        }
    }

    /// The key by which an instance is given an id.
    fn id_key(&self, node: usize) -> Key {
        match self.merge.id_field(node) {
            Some(field) => Key::Field(field.to_owned()),
            None => Key::Attribute(ID.to_owned()),
        }
    }

    /// The keys that may be another than in the version an instance is written from.
    fn keys(&self, node: usize) -> BTreeSet<Key> {
        let of = &self.merge.nodes[node];
        if of.of[1].is_some() && of.of[2].is_some() && self.order[0] == Side::Ours {
            let mut keys: BTreeSet<Key> = of.picks.keys().cloned().collect();
            let links = self.merge.links(node, self.shape.unanswered);
            keys.extend(links.into_iter().map(|(key, ..)| key));
            if self.shape.given.contains_key(&node) {
                keys.insert(self.id_key(node));
            }
            return keys;
        }
        let mut keys = self.merge.all_keys(node);
        if self.shape.given.contains_key(&node) {
            keys.insert(self.id_key(node));
        }
        keys
    }

    /// Changes the object of an instance, and those in it, to what the joined file has.
    fn object(&self, node: usize, side: Side, item: usize, edits: &mut Vec<Edit>) {
        let version = &self.merge.versions[side as usize];
        let item = &version.items[item];
        let (text, style) = (version.text.as_str(), &self.styles[side as usize]);
        let spot = item.spot.as_ref().expect("an item of a JSON file");
        let is_project = version.kind == Kind::Project;

        // What is another than it is there: by name, and none for what is to be taken out.
        let mut own: BTreeMap<String, Option<Node>> = BTreeMap::new();
        let mut properties = own.clone();
        let mut attributes = own.clone();
        for key in self.keys(node) {
            let (was, now) = (item.values.get(&key), self.value(node, &key));
            let is_as_was = match (was, &now) {
                (None, None) => true,
                (Some(Val::Link(_, was)), Some(now)) => {
                    was.as_ref().and_then(Node::text) == now.text()
                }
                (Some(was), Some(now)) => {
                    let class = item.class.as_str();
                    let now = Val::Text(now.clone());
                    is_same(&key, (class, was), (class, &now))
                }
                _ => false,
            };
            if is_as_was {
                continue;
            }
            match key {
                Key::Name if is_project => {}
                Key::Name => drop(own.insert("name".to_owned(), now)),
                Key::Class if is_project => drop(own.insert("$className".to_owned(), now)),
                Key::Class => drop(own.insert("className".to_owned(), now)),
                Key::Field(name) => drop(own.insert(name, now)),
                Key::Property(name) => drop(properties.insert(name, now)),
                Key::Attribute(name) => drop(attributes.insert(name, now)),
            }
        }

        let parts = &spot.object.parts;
        let inner = inner(text, &spot.object, style);
        let mut entries: Vec<(String, Entry)> = Vec::new();
        for (at, part) in parts.iter().enumerate() {
            let name = version.field(&part.name).to_owned();
            entries.push((name, Entry::Kept(at)));
        }
        let dollar = if is_project { "$" } else { "" };
        let last = |name: &str| parts.iter().rposition(|it| version.field(&it.name) == name);
        let mut new: Vec<(String, String)> = Vec::new();
        for (name, now) in own {
            match (last(&name), now) {
                (Some(at), Some(now)) => {
                    let part = &parts[at];
                    replace(text, part.span.clone(), &now, style, edits);
                }
                (_, None) => entries.retain(|(field, _)| *field != name),
                (None, Some(now)) => {
                    let value = printed(&Out::Value(now), &inner, style);
                    new.push((name, value));
                }
            }
        }
        for (name, group, changed) in [
            ("properties", &spot.properties, properties),
            ("attributes", &spot.attributes, attributes),
        ] {
            if changed.is_empty() {
                continue;
            }
            let called = |field: &str| match name {
                "properties" => crate::views::called(&item.class, field).to_owned(),
                _ => field.to_owned(),
            };
            let Some(group) = group else {
                let fields = changed.into_iter();
                let fields = fields.filter_map(|(name, now)| Some((name, Out::Value(now?))));
                let fields: Vec<(String, Out)> = fields.collect();
                if !fields.is_empty() {
                    let value = printed(&Out::Fields(fields), &inner, style);
                    new.push((format!("{dollar}{name}"), value));
                }
                continue;
            };
            let within = self::inner(text, group, style);
            let parts = group.parts.iter().enumerate();
            let mut fields: Vec<(String, Entry)> = parts
                .map(|(at, part)| (part.name.clone(), Entry::Kept(at)))
                .collect();
            for (name, now) in changed {
                let is_it = |field: &str| field == name || called(field) == name;
                let Some(now) = now else {
                    fields.retain(|(field, _)| !is_it(field));
                    continue;
                };
                let mut there = group.parts.iter().rev();
                if let Some(part) = there.find(|part| is_it(&part.name)) {
                    replace(text, part.span.clone(), &now, style, edits);
                    continue;
                }
                let value = printed(&Out::Value(now), &within, style);
                let later = fields.iter().position(|(field, _)| *field > name);
                let text = format!("{}: {value}", quoted(&name));
                fields.insert(later.unwrap_or(fields.len()), (name, Entry::New(text)));
            }
            if fields.is_empty() {
                let field = version.field(&group.name);
                entries.retain(|(name, _)| name != field);
            } else {
                relist(text, group, fields, style, edits);
            }
        }
        for (name, value) in new {
            // A field nobody knows goes before the children.
            let own = rank(&name).or(rank("attributes"));
            let is_later = |field: &str| match rank(field) {
                Some(rank) if field.starts_with('$') == is_project => Some(rank) > own,
                _ => is_project && !field.starts_with('$') && name.starts_with('$'),
            };
            let later = entries.iter().position(|(field, _)| is_later(field));
            let text = format!("{}: {value}", quoted(&name));
            entries.insert(later.unwrap_or(entries.len()), (name, Entry::New(text)));
        }

        let children = &self.shape.children[node];
        if is_project {
            self.nodes(node, side, &inner, &mut entries, edits);
        } else if let Some(list) = &spot.children {
            let within = self::inner(text, list, style);
            let kept = self.kept(children, side, &item.children);
            let items = children.iter().zip(&kept).map(|(child, kept)| match kept {
                Some(at) => {
                    self.object(*child, side, item.children[*at], edits);
                    (String::new(), Entry::Kept(*at))
                }
                None => {
                    let text = self.whole(*child, &within, style);
                    (String::new(), Entry::New(text))
                }
            });
            let items: Vec<(String, Entry)> = items.collect();
            if items.is_empty() && !list.parts.is_empty() {
                let field = version.field(&list.name);
                entries.retain(|(name, _)| name != field);
            } else {
                relist(text, list, items, style, edits);
            }
        } else if !children.is_empty() {
            let within = format!("{inner}{}", style.unit);
            let each = children.iter().map(|child| {
                let child = self.whole(*child, &within, style);
                format!("{}{within}{child}", style.line_end)
            });
            let each: Vec<String> = each.collect();
            let list = each.join(",");
            let text = format!("\"children\": [{list}{}{inner}]", style.line_end);
            entries.push(("children".to_owned(), Entry::New(text)));
        }
        relist(text, &spot.object, entries, style, edits);
    }

    /// The children of a node of a project file, which are fields beside its own.
    fn nodes(
        &self,
        node: usize,
        side: Side,
        inner: &str,
        entries: &mut Vec<(String, Entry)>,
        edits: &mut Vec<Edit>,
    ) {
        let version = &self.merge.versions[side as usize];
        let style = &self.styles[side as usize];
        let children = &self.shape.children[node];
        // By name, as one name is one node here.
        let mut is_kept: BTreeSet<&str> = BTreeSet::new();
        let mut new = Vec::new();
        for child in children {
            let (from, item) = self.from(*child);
            let name = version_name(self.merge, from, item);
            let is_there = entries.iter().any(|(field, _)| field == name);
            if from == side && is_there {
                self.object(*child, side, item, edits);
                is_kept.insert(name);
            } else {
                new.push((name, self.whole(*child, inner, style)));
            }
        }
        let was = self.merge.nodes[node].of[side as usize];
        let was = was.map(|item| &version.items[item].children);
        let was: BTreeSet<&str> = was
            .into_iter()
            .flatten()
            .map(|child| version.items[*child].name.as_str())
            .collect();
        entries.retain(|(name, _)| !was.contains(name.as_str()) || is_kept.contains(name.as_str()));
        for (name, text) in new {
            let later = entries
                .iter()
                .position(|(field, _)| !field.starts_with('$') && field.as_str() > name);
            let text = format!("{}: {text}", quoted(name));
            let entry = (name.to_owned(), Entry::New(text));
            entries.insert(later.unwrap_or(entries.len()), entry);
        }
    }

    /// Which children stay where they are in a list, by their numbers there: the most that
    /// are in the right order. The others are written in their place.
    fn kept(&self, children: &[usize], side: Side, items: &[usize]) -> Vec<Option<usize>> {
        let places: BTreeMap<usize, usize> = items
            .iter()
            .enumerate()
            .map(|(at, item)| (*item, at))
            .collect();
        let at = children.iter().map(|child| {
            let (from, item) = self.from(*child);
            (from == side).then(|| places.get(&item).copied()).flatten()
        });
        let at: Vec<Option<usize>> = at.collect();
        // The longest run of rising numbers: the last child of the best of each length, and
        // what came before each.
        let mut best: Vec<usize> = Vec::new();
        let mut before: Vec<Option<usize>> = vec![None; at.len()];
        for (index, place) in at.iter().enumerate() {
            let Some(place) = place else { continue };
            let length = best.partition_point(|last| at[*last] < Some(*place));
            before[index] = length.checked_sub(1).map(|length| best[length]);
            if length == best.len() {
                best.push(index);
            } else {
                best[length] = index;
            }
        }
        let mut kept = vec![None; at.len()];
        let mut next = best.last().copied();
        while let Some(index) = next {
            kept[index] = at[index];
            next = before[index];
        }
        kept
    }
}

fn version_name(merge: &Merge, side: Side, item: usize) -> &str {
    &merge.versions[side as usize].items[item].name
}

fn printed(out: &Out, indent: &str, style: &Style) -> String {
    let mut text = String::new();
    print(out, indent, style, &mut text);
    text
}

/// What the fields or items of a group are set in by.
fn inner(text: &str, group: &Group, style: &Style) -> String {
    match group.parts.first() {
        Some(first) => indent(text, first.from).to_owned(),
        None => format!("{}{}", indent(text, group.span.start), style.unit),
    }
}

/// Puts a value in the place of the one at `span`, and leaves what is the same in them.
fn replace(text: &str, span: Range<usize>, new: &Node, style: &Style, edits: &mut Vec<Edit>) {
    if let Ok(Some(mut old)) = parse(&text[span.clone()]) {
        shift(&mut old, span.start);
        edit::replace(text, &old, new, style, edits);
    }
}

fn shift(node: &mut Node, by: usize) {
    node.span = node.span.start + by..node.span.end + by;
    node.from += by;
    match &mut node.value {
        Json::Array(items) => items.iter_mut().for_each(|item| shift(item, by)),
        Json::Object(fields) => fields.iter_mut().for_each(|(_, node)| shift(node, by)),
        _ => {}
    }
}

/// Makes what is in an object or a list what `entries` say. Those that are kept are in the
/// order they are in there.
fn relist(
    text: &str,
    group: &Group,
    entries: Vec<(String, Entry)>,
    style: &Style,
    edits: &mut Vec<Edit>,
) {
    let parts = &group.parts;
    let inner = inner(text, group, style);
    let start = group.span.start + 1;
    let has_lines = match parts.first() {
        Some(first) => text[start..first.from].contains('\n'),
        None => true,
    };
    let between = match has_lines {
        true => format!("{}{inner}", style.line_end),
        false => " ".to_owned(),
    };
    // The new ones between each two that are kept, and before the first and after the last.
    let mut last: Option<usize> = None;
    let mut new: Vec<String> = Vec::new();
    let entries = entries.into_iter().map(|(_, entry)| Some(entry));
    for entry in entries.chain([None]) {
        let next = match entry {
            Some(Entry::New(text)) => {
                new.push(text);
                continue;
            }
            Some(Entry::Kept(at)) => Some(at),
            None => None,
        };
        let from = last.map_or(0, |last| last + 1);
        let to = next.unwrap_or(parts.len());
        let new = std::mem::take(&mut new);
        if from < to || !new.is_empty() {
            let edit = match (last, next) {
                (Some(last), _) => {
                    let start = parts[last].span.end;
                    let end = match to > from {
                        true => parts[to - 1].span.end,
                        false => start,
                    };
                    let new = new.iter().map(|text| format!(",{between}{text}"));
                    (start..end, new.collect::<String>())
                }
                (None, Some(next)) => {
                    let end = parts[next].from;
                    let start = if to > from { parts[from].from } else { end };
                    let new = new.iter().map(|text| format!("{text},{between}"));
                    (start..end, new.collect::<String>())
                }
                (None, None) => {
                    let end = group.span.end - 1;
                    let rest = text[start..end].trim();
                    let comment = match rest {
                        rest if parts.is_empty() && !rest.is_empty() => format!("{between}{rest}"),
                        _ => String::new(),
                    };
                    let all = new.join(&format!(",{between}"));
                    let (open, close) = match (new.is_empty(), has_lines) {
                        (true, _) => (String::new(), String::new()),
                        (_, true) => {
                            let outer = indent(text, group.span.start);
                            (between.clone(), format!("{}{outer}", style.line_end))
                        }
                        (_, false) => (String::new(), String::new()),
                    };
                    (start..end, format!("{comment}{open}{all}{close}"))
                }
            };
            edits.push(edit);
        }
        last = next;
    }
}
