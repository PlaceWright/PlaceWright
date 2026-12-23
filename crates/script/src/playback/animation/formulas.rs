//! The expressions of an animation graph: short Luau formulas over its parameters.
//!
//! A formula sees the parameters by their names, `math`, and the constructors of the
//! values it may make, and nothing else of the game. A formula of more than one line
//! may end, or end a branch, in a bare expression, which is its value.

use std::collections::BTreeMap;

use mlua::chunk::ChunkMode;
use mlua::{Function, Lua, Table, Value as LuaValue};
use placewright_core::Value;

use crate::runtime::call::error_message;
use crate::runtime::Shared;
use crate::values::from_lua;

/// The libraries a formula may call.
const LIBRARIES: [&str; 5] = ["math", "Vector2", "Vector3", "Color3", "CFrame"];
/// What `math` has that a formula may not call.
const NOT_IN_MATH: [&str; 3] = ["frexp", "noise", "randomseed"];
/// The words of statements a formula may not have: with none of them it always ends.
const REFUSED: [&str; 4] = ["for", "function", "repeat", "while"];
/// The words a line of a formula begins with when it is not a bare expression.
const STATEMENTS: [&str; 6] = ["else", "elseif", "end", "if", "local", "return"];

/// The formulas of one track's graph.
pub(super) struct Formulas {
    names: Table,
    functions: Vec<Option<Function>>,
    /// Whether one of them may give another value though no parameter changed.
    pub(super) changing: bool,
}

/// The words of a formula, without what its strings hold.
fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut quote = None;
    let mut from = None;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        let part = quote.is_none() && (c.is_alphanumeric() || c == '_');
        match (part, from) {
            (true, None) => from = Some(at),
            (false, Some(start)) => {
                words.push(&text[start..at]);
                from = None;
            }
            _ => {}
        }
        match quote {
            Some(_) if escaped => escaped = false,
            Some(_) if c == '\\' => escaped = true,
            Some(open) if c == open => quote = None,
            None if matches!(c, '"' | '\'' | '`') => quote = Some(c),
            _ => {}
        }
    }
    words.extend(from.map(|start| &text[start..]));
    words
}

/// The formula with `return` before each line that is a bare expression.
fn with_returns(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let first = words(line).first().copied().unwrap_or("return");
        if !STATEMENTS.contains(&first) {
            out.push_str("return ");
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn compile(lua: &Lua, text: &str, names: &Table) -> mlua::Result<Function> {
    if let Some(word) = words(text).iter().find(|word| REFUSED.contains(word)) {
        let refused = format!("an expression cannot have `{word}`");
        return Err(mlua::Error::RuntimeError(refused));
    }
    let load = |text: String| {
        let chunk = lua.load(text).set_mode(ChunkMode::Text);
        let chunk = chunk.set_name("=expression");
        chunk.set_environment(names.clone()).into_function()
    };
    load(format!("return {text}\n"))
        .or_else(|_| load(text.to_owned()))
        .or_else(|_| load(with_returns(text)))
        // As it is written is how its error reads best.
        .or_else(|_| load(format!("return {text}\n")))
}

impl Formulas {
    /// Compiles a graph's expressions. Also gives what is wrong with those that do not
    /// compile, whose value is nil.
    pub(super) fn new(lua: &Lua, texts: &[String]) -> mlua::Result<(Formulas, Vec<String>)> {
        let names = lua.create_table()?;
        for name in LIBRARIES {
            let mut library: LuaValue = lua.globals().get(name)?;
            if let ("math", LuaValue::Table(math)) = (name, &library) {
                let allowed = lua.create_table()?;
                for pair in math.pairs::<String, LuaValue>() {
                    let (name, function) = pair?;
                    if !NOT_IN_MATH.contains(&name.as_str()) {
                        allowed.raw_set(name, function)?;
                    }
                }
                library = LuaValue::Table(allowed);
            }
            names.raw_set(name, library)?;
        }
        let mut wrong = Vec::new();
        let mut functions = Vec::new();
        for text in texts {
            functions.push(match compile(lua, text, &names) {
                Ok(function) => Some(function),
                Err(error) => {
                    wrong.push(problem(text, &error));
                    None
                }
            });
        }
        let formulas = Formulas {
            names,
            functions,
            changing: texts.iter().any(|text| words(text).contains(&"random")),
        };
        Ok((formulas, wrong))
    }

    /// The value of each, with the parameters as they are. One that fails is nil from
    /// then on; what went wrong is added to `wrong`.
    pub(super) fn run(
        &mut self,
        lua: &Lua,
        shared: &Shared,
        texts: &[String],
        parameters: &BTreeMap<String, Value>,
        wrong: &mut Vec<String>,
    ) -> mlua::Result<Vec<Value>> {
        let named = parameters.iter();
        for (name, value) in named.filter(|(name, _)| !LIBRARIES.contains(&name.as_str())) {
            self.names
                .raw_set(name.as_str(), shared.to_lua(lua, value)?)?;
        }
        let mut values = Vec::new();
        for (function, text) in self.functions.iter_mut().zip(texts) {
            let value = function.as_ref().map(|function| {
                let value = function.call::<LuaValue>(())?;
                from_lua(&value).map_err(|_| {
                    let kind = value.type_name();
                    mlua::Error::RuntimeError(format!("a graph cannot use a {kind}"))
                })
            });
            values.push(match value {
                Some(Ok(value)) => value,
                Some(Err(error)) => {
                    wrong.push(problem(text, &error));
                    *function = None;
                    Value::Nil
                }
                None => Value::Nil,
            });
        }
        Ok(values)
    }
}

fn problem(text: &str, error: &mlua::Error) -> String {
    let error = error_message(error);
    format!("the expression `{text}` of an animation graph: {error}")
}
