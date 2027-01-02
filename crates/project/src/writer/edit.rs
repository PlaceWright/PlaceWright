//! Changes to a JSON text that leave the rest of it as it is, letter for letter.

use std::ops::Range;

use super::print::{on_one_line, print, quoted, Out, Style};
use crate::json::{Json, Node};
use crate::source::Step;

/// What is put in the place of a part of the text.
pub(crate) type Edit = (Range<usize>, String);

/// The text with the edits made. None of them overlap.
pub(crate) fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    let mut made = text.to_owned();
    for (range, new) in edits.into_iter().rev() {
        made.replace_range(range, &new);
    }
    made
}

/// The fields of an object, or none of anything else.
pub(crate) fn fields(node: &Node) -> &[(String, Node)] {
    match &node.value {
        Json::Object(fields) => fields,
        _ => &[],
    }
}

/// A field by its name: the last of that name, which is the one that counts.
pub(crate) fn field<'n>(node: &'n Node, name: &str) -> Option<&'n Node> {
    let found = fields(node).iter().rev().find(|(field, _)| field == name);
    found.map(|(_, node)| node)
}

/// The value the steps lead to.
pub(crate) fn at<'n>(node: &'n Node, steps: &[Step]) -> Option<&'n Node> {
    steps.iter().try_fold(node, |node, step| match step {
        Step::Field(name) => field(node, name),
        Step::Item(index) => match &node.value {
            Json::Array(items) => items.get(*index),
            _ => None,
        },
    })
}

/// What a line is set in by.
fn indent(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |before| before + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn printed(out: &Out, indent: &str, style: &Style) -> String {
    let mut text = String::new();
    print(out, indent, style, &mut text);
    text
}

/// Puts a value in the place of another. Where both are of one shape only what differs in
/// them changes, so a list with a line for each number keeps its lines.
pub(crate) fn replace(text: &str, old: &Node, new: &Node, edits: &mut Vec<Edit>) {
    match (&old.value, &new.value) {
        (Json::Number(a), Json::Number(b)) if is_same_number(a, b) => {}
        (Json::Array(a), Json::Array(b)) if a.len() == b.len() => {
            for (old, new) in a.iter().zip(b) {
                replace(text, old, new, edits);
            }
        }
        (Json::Object(a), Json::Object(b))
            if a.len() == b.len() && b.iter().all(|(name, _)| field(old, name).is_some()) =>
        {
            for (name, new) in b {
                if let Some(old) = field(old, name) {
                    replace(text, old, new, edits);
                }
            }
        }
        _ if on_one_line(old) == on_one_line(new) => {}
        _ => {
            let out = Out::Value(new.clone());
            let style = Style::of(text);
            let new = printed(&out, indent(text, old.span.start), &style);
            edits.push((old.span.clone(), new));
        }
    }
}

/// Whether two numbers are one where they are read: many tools write a 32-bit number with
/// the digits of a 64-bit one.
fn is_same_number(a: &str, b: &str) -> bool {
    let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>()) else {
        return a == b;
    };
    a.to_bits() == b.to_bits()
}

/// Puts a field in an object, before the first field that `is_later`, or at its end.
pub(crate) fn insert(
    text: &str,
    object: &Node,
    name: &str,
    out: &Out,
    is_later: impl Fn(&str) -> bool,
) -> Edit {
    let style = Style::of(text);
    let fields = fields(object);
    let start = object.span.start + 1;
    let Some((_, first)) = fields.first() else {
        let outer = indent(text, object.span.start);
        let inner = format!("{outer}{}", style.unit);
        let value = printed(out, &inner, &style);
        let line_end = style.line_end;
        // What is in an empty object is space or a comment, and a comment is kept.
        let rest = &text[start..object.span.end - 1];
        let (range, rest) = match rest.trim() {
            "" => (start..object.span.end - 1, String::new()),
            comment => (
                start..object.span.end - 1,
                format!("{line_end}{inner}{comment}"),
            ),
        };
        let field = format!("{}: {value}", quoted(name));
        return (
            range,
            format!("{rest}{line_end}{inner}{field}{line_end}{outer}"),
        );
    };
    let has_lines = text[start..first.from].contains('\n');
    let inner = indent(text, first.from);
    let between = if has_lines {
        format!("{}{inner}", style.line_end)
    } else {
        " ".to_owned()
    };
    let field = format!("{}: {}", quoted(name), printed(out, inner, &style));
    match fields.iter().position(|(field, _)| is_later(field)) {
        Some(0) => (first.from..first.from, format!("{field},{between}")),
        place => {
            let before = &fields[place.unwrap_or(fields.len()) - 1].1;
            let end = before.span.end;
            (end..end, format!(",{between}{field}"))
        }
    }
}

/// Takes fields out of an object.
pub(crate) fn remove(object: &Node, is_out: impl Fn(&str) -> bool, edits: &mut Vec<Edit>) {
    let fields = fields(object);
    let mut last_kept: Option<&Node> = None;
    let mut index = 0;
    while let Some((name, node)) = fields.get(index) {
        if !is_out(name) {
            last_kept = Some(node);
            index += 1;
            continue;
        }
        let rest = &fields[index..];
        let count = rest.iter().take_while(|(name, _)| is_out(name)).count();
        let range = match (last_kept, fields.get(index + count)) {
            (Some(before), _) => before.span.end..rest[count - 1].1.span.end,
            (None, Some((_, next))) => node.from..next.from,
            (None, None) => object.span.start + 1..object.span.end - 1,
        };
        edits.push((range, String::new()));
        index += count;
    }
}
