//! Data as the text of a Luau module that returns it: what a `.json` or a `.toml` file
//! becomes. It is laid out as Rojo lays it out.

use std::collections::BTreeMap;
use std::fmt::Write;

use toml_edit::{Item, Table, Value};

use crate::json::{Json, Node};

pub(crate) enum Luau {
    Nil,
    Bool(bool),
    Number(f64),
    String(String),
    List(Vec<Luau>),
    Table(BTreeMap<String, Luau>),
}

/// Words that cannot be a field's name without quotes.
const KEYWORDS: [&str; 21] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

impl Luau {
    /// The module's text.
    pub fn module(&self) -> String {
        let mut out = "return ".to_owned();
        self.write(0, &mut out);
        out
    }

    fn write(&self, depth: usize, out: &mut String) {
        match self {
            Luau::Nil => out.push_str("nil"),
            Luau::Bool(is) => out.push_str(if *is { "true" } else { "false" }),
            Luau::Number(number) if number.is_nan() => out.push_str("0/0"),
            Luau::Number(number) if number.is_infinite() => {
                out.push_str(if *number > 0.0 {
                    "math.huge"
                } else {
                    "-math.huge"
                });
            }
            Luau::Number(number) => {
                let _ = write!(out, "{number}");
            }
            Luau::String(text) => write_string(text, out),
            Luau::List(items) => {
                out.push('{');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    item.write(depth, out);
                }
                out.push('}');
            }
            Luau::Table(fields) => {
                out.push_str("{\n");
                for (name, value) in fields {
                    out.push_str(&"\t".repeat(depth + 1));
                    if is_name(name) {
                        out.push_str(name);
                    } else {
                        out.push('[');
                        write_string(name, out);
                        out.push(']');
                    }
                    out.push_str(" = ");
                    value.write(depth + 1, out);
                    out.push_str(",\n");
                }
                out.push_str(&"\t".repeat(depth));
                out.push('}');
            }
        }
    }
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&text)
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            plain => out.push(plain),
        }
    }
    out.push('"');
}

impl From<&Node> for Luau {
    fn from(node: &Node) -> Luau {
        match &node.value {
            Json::Null => Luau::Nil,
            Json::Bool(is) => Luau::Bool(*is),
            Json::Number(_) => Luau::Number(node.number().unwrap_or_default()),
            Json::String(text) => Luau::String(text.clone()),
            Json::Array(items) => Luau::List(items.iter().map(Luau::from).collect()),
            Json::Object(fields) => Luau::Table(
                fields
                    .iter()
                    .map(|(name, value)| (name.clone(), value.into()))
                    .collect(),
            ),
        }
    }
}

impl From<&Table> for Luau {
    fn from(table: &Table) -> Luau {
        let fields = table.iter();
        Luau::Table(
            fields
                .map(|(k, item)| (k.to_owned(), item.into()))
                .collect(),
        )
    }
}

impl From<&Item> for Luau {
    fn from(item: &Item) -> Luau {
        match item {
            Item::None => Luau::Nil,
            Item::Value(value) => value.into(),
            Item::Table(table) => table.into(),
            Item::ArrayOfTables(tables) => Luau::List(tables.iter().map(Luau::from).collect()),
        }
    }
}

impl From<&Value> for Luau {
    fn from(value: &Value) -> Luau {
        match value {
            Value::String(text) => Luau::String(text.value().clone()),
            Value::Integer(number) => Luau::Number(*number.value() as f64),
            Value::Float(number) => Luau::Number(*number.value()),
            Value::Boolean(is) => Luau::Bool(*is.value()),
            // Luau has no dates to write one as.
            Value::Datetime(date) => Luau::String(date.value().to_string()),
            Value::Array(items) => Luau::List(items.iter().map(Luau::from).collect()),
            Value::InlineTable(table) => Luau::Table(
                table
                    .iter()
                    .map(|(name, value)| (name.to_owned(), value.into()))
                    .collect(),
            ),
        }
    }
}
