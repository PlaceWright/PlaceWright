//! JSON as text, laid out so that a change to one thing changes few lines.

use crate::json::{Json, Node};

/// What is to be written.
pub(crate) enum Out {
    Value(Node),
    /// An object with a line for each field, however short it is.
    Fields(Vec<(String, Out)>),
    /// A list with a line for each item.
    Items(Vec<Out>),
}

impl Out {
    pub fn text(text: &str) -> Out {
        Out::Value(Node::new(Json::String(text.to_owned())))
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Out::Value(_) => false,
            Out::Fields(fields) => fields.is_empty(),
            Out::Items(items) => items.is_empty(),
        }
    }
}

/// How a file is laid out.
#[derive(Clone, Debug)]
pub(crate) struct Style {
    /// What each level is set in by.
    pub unit: String,
    pub line_end: &'static str,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            unit: "  ".to_owned(),
            line_end: "\n",
        }
    }
}

impl Style {
    /// The style a text is in.
    pub fn of(text: &str) -> Style {
        let space = |line: &str| {
            let text = line.trim_start_matches([' ', '\t']);
            line[..line.len() - text.len()].to_owned()
        };
        let mut units = text.lines().skip(1).map(space);
        Style {
            unit: units
                .find(|unit| !unit.is_empty())
                .unwrap_or_else(|| "  ".to_owned()),
            line_end: if text.contains("\r\n") { "\r\n" } else { "\n" },
        }
    }
}

/// A value that takes up to this many characters is on one line.
const LONGEST: usize = 100;

/// A whole file.
pub(crate) fn file(out: &Out) -> Vec<u8> {
    let mut text = String::new();
    print(out, "", &Style::default(), &mut text);
    text.push('\n');
    text.into_bytes()
}

/// Writes a value whose line is set in by `indent`.
pub(crate) fn print(out: &Out, indent: &str, style: &Style, text: &mut String) {
    let within = format!("{indent}{}", style.unit);
    match out {
        Out::Value(node) => value(node, indent, style, text),
        Out::Fields(fields) => {
            let each = fields.iter().map(|(name, out)| (Some(name.as_str()), out));
            lines(each, ['{', '}'], indent, style, text, |out, text| {
                print(out, &within, style, text);
            });
        }
        Out::Items(items) => {
            let each = items.iter().map(|out| (None, out));
            lines(each, ['[', ']'], indent, style, text, |out, text| {
                print(out, &within, style, text);
            });
        }
    }
}

fn lines<'a, T: 'a>(
    each: impl Iterator<Item = (Option<&'a str>, &'a T)>,
    [open, close]: [char; 2],
    indent: &str,
    style: &Style,
    text: &mut String,
    print: impl Fn(&T, &mut String),
) {
    text.push(open);
    let mut any = false;
    for (name, out) in each {
        if any {
            text.push(',');
        }
        any = true;
        text.push_str(style.line_end);
        text.push_str(indent);
        text.push_str(&style.unit);
        if let Some(name) = name {
            text.push_str(&quoted(name));
            text.push_str(": ");
        }
        print(out, text);
    }
    if any {
        text.push_str(style.line_end);
        text.push_str(indent);
    }
    text.push(close);
}

fn value(node: &Node, indent: &str, style: &Style, text: &mut String) {
    let short = on_one_line(node);
    if short.len() <= LONGEST || is_numbers(node) {
        text.push_str(&short);
        return;
    }
    let within = format!("{indent}{}", style.unit);
    match &node.value {
        Json::Array(items) => {
            let each = items.iter().map(|item| (None, item));
            lines(each, ['[', ']'], indent, style, text, |item, text| {
                value(item, &within, style, text);
            });
        }
        Json::Object(fields) => {
            let each = fields.iter().map(|(name, of)| (Some(name.as_str()), of));
            lines(each, ['{', '}'], indent, style, text, |of, text| {
                value(of, &within, style, text);
            });
        }
        _ => text.push_str(&short),
    }
}

/// Whether it is a list of numbers, or of such lists, as a place and a rotation are.
fn is_numbers(node: &Node) -> bool {
    let Json::Array(items) = &node.value else {
        return false;
    };
    items
        .iter()
        .all(|item| matches!(item.value, Json::Number(_)))
}

pub(crate) fn on_one_line(node: &Node) -> String {
    let list = |parts: Vec<String>| parts.join(", ");
    match &node.value {
        Json::Null => "null".to_owned(),
        Json::Bool(is) => is.to_string(),
        Json::Number(text) => text.clone(),
        Json::String(text) => quoted(text),
        Json::Array(items) => format!("[{}]", list(items.iter().map(on_one_line).collect())),
        Json::Object(fields) => {
            let fields = fields
                .iter()
                .map(|(name, of)| format!("{}: {}", quoted(name), on_one_line(of)));
            format!("{{{}}}", list(fields.collect()))
        }
    }
}

pub(crate) fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}
