//! What a script's values are in words, and what is inside them.

use mlua::{Function, Lua, Table, Value};
use placewright_core::{DataModel, InstanceId};
use placewright_script::debugged::instance_of;
use serde_json::{json, Value as Json};

use crate::look::Look;

/// How much of a text is told by itself and inside another value, in characters.
const LONGEST: usize = 2000;
const LONGEST_INSIDE: usize = 60;

/// How many entries of a table are told in its line, and how many when it is opened.
const IN_A_LINE: usize = 5;
const MOST_INSIDE: usize = 1000;

/// Something that can be opened.
pub enum Inside {
    /// Names, each with its value.
    Names(Vec<(String, Value)>),
    Table(Table),
    Instance(InstanceId),
    Children(InstanceId),
}

/// The values that were told of while a script is stopped, by the numbers they were given.
#[derive(Default)]
pub struct Told(Vec<Inside>);

/// What values are told by.
pub struct Teller<'a> {
    pub model: &'a DataModel,
    /// Luau's `typeof`, with the types of the host.
    pub type_of: Option<&'a Function>,
}

fn look(model: &DataModel) -> Look<'_> {
    Look {
        model,
        net: &|_| None,
        named: &|_| None,
    }
}

fn plain(name: String, value: String, inside: usize) -> Json {
    json!({ "name": name, "value": value, "type": "", "inside": inside })
}

impl Told {
    /// Keeps it. Gives its number, which is never 0.
    pub fn keep(&mut self, inside: Inside) -> usize {
        self.0.push(inside);
        self.0.len()
    }

    fn named(&mut self, name: String, value: &Value, teller: &Teller) -> Json {
        let inside = match value {
            Value::Table(table) if !is_empty(table) => Some(Inside::Table(table.clone())),
            Value::UserData(data) => instance_of(data).map(Inside::Instance),
            _ => None,
        };
        let inside = inside.map_or(0, |inside| self.keep(inside));
        json!({
            "name": name,
            "value": teller.words(value, LONGEST, true),
            "type": teller.type_of(value),
            "inside": inside,
        })
    }

    /// One value, for who asked for it.
    pub fn value(&mut self, value: &Value, teller: &Teller) -> Json {
        self.named(String::new(), value, teller)
    }

    /// What is in the one of this number.
    pub fn inside(&mut self, number: usize, teller: &Teller) -> Vec<Json> {
        let model = teller.model;
        let asked = number.checked_sub(1).and_then(|at| self.0.get(at));
        let values: Vec<(String, Value)> = match asked {
            None => Vec::new(),
            Some(Inside::Names(names)) => names.clone(),
            Some(Inside::Table(table)) => entries(table)
                .take(MOST_INSIDE)
                .map(|(key, value)| (teller.key(&key), value))
                .collect(),
            Some(Inside::Instance(id)) => {
                let id = *id;
                let Some(about) = look(model).about(id) else {
                    return Vec::new();
                };
                let own = about.properties.into_iter();
                let mut all: Vec<Json> = own.map(|it| plain(it.name, it.words, 0)).collect();
                let count = model.children(id).map_or(0, |children| children.len());
                if count > 0 {
                    let children = self.keep(Inside::Children(id));
                    all.insert(0, plain("Children".to_owned(), count.to_string(), children));
                }
                return all;
            }
            Some(Inside::Children(id)) => {
                let children = model.children(*id).unwrap_or_default();
                let children: Vec<InstanceId> =
                    children.iter().copied().take(MOST_INSIDE).collect();
                let mut all = Vec::new();
                for id in children {
                    let name = model.name(id).map_or(String::new(), |it| it.to_string());
                    let class = model.class_name(id);
                    let class = class.map_or(String::new(), |it| it.to_string());
                    let inside = self.keep(Inside::Instance(id));
                    all.push(plain(name, class, inside));
                }
                return all;
            }
        };
        let mut all = Vec::new();
        for (name, value) in values {
            all.push(self.named(name, &value, teller));
        }
        all
    }
}

/// What is in a table, as it is there: no metamethod is called.
fn entries(table: &Table) -> impl Iterator<Item = (Value, Value)> + '_ {
    table.pairs::<Value, Value>().map_while(Result::ok)
}

fn is_empty(table: &Table) -> bool {
    entries(table).next().is_none()
}

fn short(text: &str, longest: usize) -> String {
    match text.char_indices().nth(longest) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

impl Teller<'_> {
    fn key(&self, key: &Value) -> String {
        match key {
            Value::String(text) => text.to_string_lossy(),
            other => format!("[{}]", self.words(other, LONGEST_INSIDE, false)),
        }
    }

    fn type_of(&self, value: &Value) -> String {
        if let Value::UserData(data) = value {
            let class = instance_of(data).and_then(|id| self.model.class_name(id).ok());
            if let Some(class) = class {
                return class.to_string();
            }
            let named = self.type_of.and_then(|of| of.call::<String>(value).ok());
            return named.unwrap_or_else(|| "userdata".to_owned());
        }
        match value {
            // As scripts have them: one kind of number, and no other vector.
            Value::Integer(_) => "number",
            Value::Vector(_) => "Vector3",
            other => other.type_name(),
        }
        .to_owned()
    }

    /// A value in a line. `opens` is whether a table says what is in it.
    fn words(&self, value: &Value, longest: usize, opens: bool) -> String {
        match value {
            Value::String(text) => {
                let text = short(&text.to_string_lossy(), longest);
                serde_json::to_string(&text).unwrap_or(text)
            }
            Value::Table(table) if is_empty(table) => "{}".to_owned(),
            Value::Table(_) if !opens => "{…}".to_owned(),
            Value::Table(table) => {
                let mut said = Vec::new();
                let count = table.raw_len();
                for (at, (key, value)) in entries(table).enumerate() {
                    if at == IN_A_LINE {
                        said.push("…".to_owned());
                        break;
                    }
                    let value = self.words(&value, LONGEST_INSIDE, false);
                    said.push(match at < count {
                        true => value,
                        false => format!("{} = {value}", self.key(&key)),
                    });
                }
                format!("{{{}}}", said.join(", "))
            }
            Value::Function(function) => match function.info().name {
                Some(name) => format!("function {name}"),
                None => "function".to_owned(),
            },
            Value::Thread(_) => "thread".to_owned(),
            Value::UserData(data) => match instance_of(data) {
                Some(id) if self.model.contains(id) => {
                    short(&look(self.model).path(id).join("."), longest)
                }
                Some(_) => "a destroyed instance".to_owned(),
                None => short(
                    &value.to_string().unwrap_or_else(|_| "userdata".to_owned()),
                    longest,
                ),
            },
            other => short(&other.to_string().unwrap_or_default(), longest),
        }
    }
}

/// Makes a function of a piece of Luau in which these names mean these values, and the rest
/// what it does in `env`.
pub fn expression(
    lua: &Lua,
    text: &str,
    names: Vec<(String, Value)>,
    env: Option<Table>,
) -> mlua::Result<Function> {
    let here = lua.create_table()?;
    let meta = lua.create_table()?;
    let read = lua.create_function(move |_, (_, key): (Value, Value)| {
        if let Value::String(key) = &key {
            let key = key.to_string_lossy();
            // The later one hides the one before.
            if let Some((_, value)) = names.iter().rev().find(|(name, _)| *name == key) {
                return Ok(value.clone());
            }
        }
        env.as_ref().map_or(Ok(Value::Nil), |env| env.get(key))
    })?;
    meta.raw_set("__index", read)?;
    here.set_metatable(Some(meta))?;
    let of = |text: String| {
        let chunk = lua.load(text).set_name("=expression");
        chunk.set_environment(here.clone()).into_function()
    };
    // What is no expression is done.
    of(format!("return {text}")).or_else(|why| of(text.to_owned()).map_err(|_| why))
}
