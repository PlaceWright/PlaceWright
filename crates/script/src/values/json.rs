//! Script values as JSON text and back: what `HttpService` gives, and how the store
//! services keep and send a value.
//!
//! A table whose length is not zero is an array, and any other table with something in
//! it an object. An infinity, what is not a number and a buffer are objects marked as
//! such, which is how they come back.

use std::fmt::Write;

use mlua::{Lua, Table, Value as LuaValue};

use crate::runtime::call::number_of;
use crate::values::script_type_name;

/// How deep the tables of a stored value may nest, as Roblox's stores have it.
const MOST_KEPT_DEPTH: usize = 400;

/// How deep tables may nest for `JSONEncode`, where each level costs stack.
const MOST_DEPTH: usize = 256;

/// The largest whole number a double holds exactly.
const EXACT: f64 = 9_007_199_254_740_992.0;

/// Why a value has no JSON.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// A value of this type cannot be kept.
    Type(String),
    /// Any other reason, in words.
    Why(String),
}

struct Encoder {
    text: String,
    /// Refuses what would be lost, where the other way it is `null` or left out.
    strict: bool,
    /// The tables around the one being written, by address.
    within: Vec<usize>,
}

/// Encodes a value for `JSONEncode`: what JSON has no way to say is `null`.
pub(crate) fn encode(value: &LuaValue) -> Result<String, Refused> {
    encode_with(value, false)
}

/// Encodes a value to be kept or sent. One that would lose something is refused.
pub(crate) fn encode_strict(value: &LuaValue) -> Result<String, Refused> {
    encode_with(value, true)
}

fn encode_with(value: &LuaValue, strict: bool) -> Result<String, Refused> {
    let mut encoder = Encoder {
        text: String::new(),
        strict,
        within: Vec::new(),
    };
    encoder.value(value)?;
    Ok(encoder.text)
}

fn why<T>(words: &str) -> Result<T, Refused> {
    Err(Refused::Why(words.to_owned()))
}

/// A number as JSON writes it: whole up to 21 digits, and with an exponent past that.
fn number_text(n: f64) -> String {
    let size = n.abs();
    if n == 0.0 && n.is_sign_negative() {
        return "-0".to_owned();
    }
    if size == 0.0 || (1e-6..1e21).contains(&size) {
        return n.to_string();
    }
    let text = format!("{n:e}");
    match text.split_once('e') {
        Some((digits, exponent)) if !exponent.starts_with('-') => format!("{digits}e+{exponent}"),
        _ => text,
    }
}

/// A whole number a table is keyed by.
fn whole(key: &LuaValue) -> Option<f64> {
    match key {
        LuaValue::Integer(n) => Some(*n as f64),
        LuaValue::Number(n) if n.fract() == 0.0 && n.abs() < EXACT => Some(*n),
        _ => None,
    }
}

impl Encoder {
    fn value(&mut self, value: &LuaValue) -> Result<(), Refused> {
        match value {
            LuaValue::Nil => self.text.push_str("null"),
            LuaValue::Boolean(true) => self.text.push_str("true"),
            LuaValue::Boolean(false) => self.text.push_str("false"),
            LuaValue::Integer(n) => self.text.push_str(&number_text(*n as f64)),
            LuaValue::Number(n) if n.is_finite() => self.text.push_str(&number_text(*n)),
            LuaValue::Number(n) => {
                let name = match n {
                    n if n.is_nan() => "nan",
                    n if *n > 0.0 => "inf",
                    _ => "-inf",
                };
                let _ = write!(self.text, r#"{{"m":null,"t":"numeric","v":"{name}"}}"#);
            }
            LuaValue::String(text) => self.string(text)?,
            LuaValue::Buffer(buffer) => {
                self.text.push_str(r#"{"m":null,"t":"buffer","base64":""#);
                self.text.push_str(&to_base64(&buffer.to_vec()));
                self.text.push_str("\"}");
            }
            LuaValue::Table(table) => self.table(table)?,
            other if self.strict => return Err(Refused::Type(script_type_name(other))),
            _ => self.text.push_str("null"),
        }
        Ok(())
    }

    fn string(&mut self, text: &mlua::LuaString) -> Result<(), Refused> {
        let Ok(text) = text.to_str() else {
            return match self.strict {
                true => why("a string must be valid UTF-8"),
                false => why("Can't convert to JSON"),
            };
        };
        self.quoted(&text);
        Ok(())
    }

    fn quoted(&mut self, text: &str) {
        self.text.push('"');
        for c in text.chars() {
            match c {
                '"' => self.text.push_str("\\\""),
                '\\' => self.text.push_str("\\\\"),
                '\n' => self.text.push_str("\\n"),
                '\r' => self.text.push_str("\\r"),
                '\t' => self.text.push_str("\\t"),
                '\u{8}' => self.text.push_str("\\b"),
                '\u{c}' => self.text.push_str("\\f"),
                c if c < ' ' => {
                    let _ = write!(self.text, "\\u{:04x}", u32::from(c));
                }
                c => self.text.push(c),
            }
        }
        self.text.push('"');
    }

    fn table(&mut self, table: &Table) -> Result<(), Refused> {
        let address = table.to_pointer() as usize;
        if self.within.contains(&address) {
            return why("tables cannot be cyclic");
        }
        let most = match self.strict {
            true => MOST_KEPT_DEPTH,
            false => MOST_DEPTH,
        };
        if self.within.len() >= most {
            return match self.strict {
                true => why("a value exceeds the maximum allowed nesting depth of 400"),
                false => why("Max lua stack size reached"),
            };
        }
        self.within.push(address);
        let length = table.raw_len();
        let done = match length {
            0 => self.object(table),
            length => self.array(table, length),
        };
        self.within.pop();
        done
    }

    fn array(&mut self, table: &Table, length: usize) -> Result<(), Refused> {
        if self.strict {
            let mut extra = false;
            let looked = table.for_each(|key: LuaValue, _: LuaValue| {
                extra |= !whole(&key).is_some_and(|n| n >= 1.0 && n <= length as f64);
                Ok(())
            });
            if extra || looked.is_err() {
                return why("a table is either an array from 1 with no gaps, or keyed by strings");
            }
        }
        self.text.push('[');
        for at in 1..=length {
            if at > 1 {
                self.text.push(',');
            }
            let item: LuaValue = table.raw_get(at).unwrap_or(LuaValue::Nil);
            self.value(&item)?;
        }
        self.text.push(']');
        Ok(())
    }

    fn object(&mut self, table: &Table) -> Result<(), Refused> {
        let mut pairs: Vec<(LuaValue, LuaValue)> = Vec::new();
        let looked = table.for_each(|key: LuaValue, value: LuaValue| {
            pairs.push((key, value));
            Ok(())
        });
        if let Err(error) = looked {
            return Err(Refused::Why(error.to_string()));
        }
        if pairs.is_empty() {
            self.text.push_str("[]");
            return Ok(());
        }
        self.text.push('{');
        for (at, (key, value)) in pairs.iter().enumerate() {
            if at > 0 {
                self.text.push(',');
            }
            match key {
                LuaValue::String(name) => self.string(name)?,
                LuaValue::Integer(_) | LuaValue::Number(_) => {
                    let n = match whole(key) {
                        Some(n) => n,
                        None if self.strict => return why("a table's key must be a whole number"),
                        None => number_of(key).unwrap_or(0.0).trunc(),
                    };
                    self.quoted(&number_text(n));
                }
                _ if self.strict => {
                    let kind = script_type_name(key);
                    return Err(Refused::Why(format!("a table cannot be keyed by {kind}")));
                }
                _ => return why("Invalid table key type used"),
            }
            self.text.push(':');
            self.value(value)?;
        }
        self.text.push('}');
        Ok(())
    }
}

/// Reads JSON text as a script value. `None` if it is not JSON; an error only if
/// memory runs out.
pub(crate) fn decode(lua: &Lua, text: &[u8]) -> mlua::Result<Option<LuaValue>> {
    let mut reader = Reader {
        lua,
        text,
        at: 0,
        depth: 0,
    };
    let value = match reader.value() {
        Ok(value) => value,
        Err(Unread::NotJson) => return Ok(None),
        Err(Unread::Failed(error)) => return Err(error),
    };
    reader.space();
    Ok((reader.at == text.len()).then_some(value))
}

enum Unread {
    NotJson,
    Failed(mlua::Error),
}

impl From<mlua::Error> for Unread {
    fn from(error: mlua::Error) -> Self {
        Unread::Failed(error)
    }
}

struct Reader<'a> {
    lua: &'a Lua,
    text: &'a [u8],
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while matches!(self.text.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    /// Takes a byte if it is next, after any space.
    fn takes(&mut self, byte: u8) -> bool {
        self.space();
        let is = self.text.get(self.at) == Some(&byte);
        self.at += usize::from(is);
        is
    }

    fn word(&mut self, word: &str, value: LuaValue) -> Result<LuaValue, Unread> {
        if !self.text[self.at..].starts_with(word.as_bytes()) {
            return Err(Unread::NotJson);
        }
        self.at += word.len();
        Ok(value)
    }

    fn value(&mut self) -> Result<LuaValue, Unread> {
        self.space();
        match self.text.get(self.at) {
            Some(b'n') => self.word("null", LuaValue::Nil),
            Some(b't') => self.word("true", LuaValue::Boolean(true)),
            Some(b'f') => self.word("false", LuaValue::Boolean(false)),
            Some(b'"') => {
                let text = self.string()?;
                Ok(LuaValue::String(self.lua.create_string(text)?))
            }
            Some(b'[') => self.nested(Self::array),
            Some(b'{') => self.nested(Self::object),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(Unread::NotJson),
        }
    }

    fn nested(
        &mut self,
        read: fn(&mut Self) -> Result<LuaValue, Unread>,
    ) -> Result<LuaValue, Unread> {
        if self.depth >= MOST_KEPT_DEPTH {
            return Err(Unread::NotJson);
        }
        self.at += 1;
        self.depth += 1;
        let value = read(self);
        self.depth -= 1;
        value
    }

    fn array(&mut self) -> Result<LuaValue, Unread> {
        let table = self.lua.create_table()?;
        if self.takes(b']') {
            return Ok(LuaValue::Table(table));
        }
        let mut at = 1;
        loop {
            let item = self.value()?;
            table.raw_set(at, item)?;
            at += 1;
            if self.takes(b']') {
                return Ok(LuaValue::Table(table));
            }
            if !self.takes(b',') {
                return Err(Unread::NotJson);
            }
        }
    }

    fn object(&mut self) -> Result<LuaValue, Unread> {
        let table = self.lua.create_table()?;
        if self.takes(b'}') {
            return Ok(LuaValue::Table(table));
        }
        let mut members = 0;
        loop {
            self.space();
            if self.text.get(self.at) != Some(&b'"') {
                return Err(Unread::NotJson);
            }
            let name = self.string()?;
            if !self.takes(b':') {
                return Err(Unread::NotJson);
            }
            let value = self.value()?;
            table.raw_set(self.lua.create_string(name)?, value)?;
            members += 1;
            if self.takes(b'}') {
                break;
            }
            if !self.takes(b',') {
                return Err(Unread::NotJson);
            }
        }
        // A value JSON has no way to say has three members, one of them null.
        Ok(match (members, marked(self.lua, &table)?) {
            (3, Some(value)) => value,
            _ => LuaValue::Table(table),
        })
    }

    fn number(&mut self) -> Result<LuaValue, Unread> {
        let start = self.at;
        let digits = |reader: &mut Self| {
            let from = reader.at;
            while matches!(reader.text.get(reader.at), Some(b'0'..=b'9')) {
                reader.at += 1;
            }
            reader.at - from
        };
        if self.text.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        let zero = self.text.get(self.at) == Some(&b'0');
        let count = digits(self);
        if count == 0 || (zero && count > 1) {
            return Err(Unread::NotJson);
        }
        if self.text.get(self.at) == Some(&b'.') {
            self.at += 1;
            if digits(self) == 0 {
                return Err(Unread::NotJson);
            }
        }
        if matches!(self.text.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.text.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if digits(self) == 0 {
                return Err(Unread::NotJson);
            }
        }
        std::str::from_utf8(&self.text[start..self.at])
            .ok()
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map(LuaValue::Number)
            .ok_or(Unread::NotJson)
    }

    fn string(&mut self) -> Result<Vec<u8>, Unread> {
        self.at += 1;
        let mut text = Vec::new();
        loop {
            let Some(&byte) = self.text.get(self.at) else {
                return Err(Unread::NotJson);
            };
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => self.escape(&mut text)?,
                byte if byte < b' ' => return Err(Unread::NotJson),
                byte => text.push(byte),
            }
        }
        match std::str::from_utf8(&text) {
            Ok(_) => Ok(text),
            Err(_) => Err(Unread::NotJson),
        }
    }

    fn escape(&mut self, text: &mut Vec<u8>) -> Result<(), Unread> {
        let byte = self.text.get(self.at).copied();
        self.at += 1;
        text.push(match byte {
            Some(byte @ (b'"' | b'\\' | b'/')) => byte,
            Some(b'b') => 8,
            Some(b'f') => 12,
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'u') => {
                let c = self.unicode()?;
                let mut bytes = [0; 4];
                text.extend_from_slice(c.encode_utf8(&mut bytes).as_bytes());
                return Ok(());
            }
            _ => return Err(Unread::NotJson),
        });
        Ok(())
    }

    /// The four digits after `\u`.
    fn unit(&mut self) -> Result<u32, Unread> {
        let digits = self.text.get(self.at..self.at + 4);
        self.at += 4;
        digits
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .ok_or(Unread::NotJson)
    }

    fn unicode(&mut self) -> Result<char, Unread> {
        let first = self.unit()?;
        let code = match first {
            0xD800..=0xDBFF => {
                if self.text.get(self.at..self.at + 2) != Some(b"\\u") {
                    return Err(Unread::NotJson);
                }
                self.at += 2;
                let second = self.unit()?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return Err(Unread::NotJson);
                }
                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
            }
            code => code,
        };
        char::from_u32(code).ok_or(Unread::NotJson)
    }
}

/// The value an object of the kind [`encode`] marks stands for.
fn marked(lua: &Lua, table: &Table) -> mlua::Result<Option<LuaValue>> {
    let text = |name: &str| -> mlua::Result<Option<String>> {
        Ok(match table.raw_get::<LuaValue>(name)? {
            LuaValue::String(text) => Some(text.to_string_lossy()),
            _ => None,
        })
    };
    Ok(match text("t")?.as_deref() {
        Some("buffer") => match text("base64")?.and_then(|text| from_base64(&text)) {
            Some(bytes) => Some(LuaValue::Buffer(lua.create_buffer(bytes)?)),
            None => None,
        },
        Some("numeric") => text("v")?.and_then(|name| {
            Some(LuaValue::Number(match name.as_str() {
                "inf" => f64::INFINITY,
                "-inf" => f64::NEG_INFINITY,
                "nan" => f64::NAN,
                _ => return None,
            }))
        }),
        _ => None,
    })
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn to_base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut group = 0;
        for at in 0..3 {
            group = group << 8 | u32::from(chunk.get(at).copied().unwrap_or(0));
        }
        for at in 0..4 {
            text.push(match at <= chunk.len() {
                true => char::from(BASE64[(group >> (18 - 6 * at)) as usize & 63]),
                false => '=',
            });
        }
    }
    text
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=').as_bytes();
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.chunks(4) {
        let mut group = 0;
        for at in 0..4 {
            let digit = match chunk.get(at) {
                Some(c) => BASE64.iter().position(|digit| digit == c)? as u32,
                None => 0,
            };
            group = group << 6 | digit;
        }
        let whole = group.to_be_bytes();
        bytes.extend_from_slice(whole.get(1..chunk.len())?);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(lua: &Lua, source: &str, strict: bool) -> Result<String, Refused> {
        let value: LuaValue = lua.load(source).eval().unwrap();
        encode_with(&value, strict)
    }

    #[test]
    fn tables_are_written_as_roblox_writes_them() {
        let lua = Lua::new();
        for (source, text) in [
            ("{}", "[]"),
            ("{1, 2, x = 3}", "[1,2]"),
            ("{1, nil, 3}", "[1,null,3]"),
            ("{[10] = 1}", r#"{"10":1}"#),
            ("{[1.5] = 1}", r#"{"1":1}"#),
            ("{a = {b = {1}}}", r#"{"a":{"b":[1]}}"#),
            ("{print}", "[null]"),
            ("-0", "-0"),
            ("0", "0"),
            ("1e20", "100000000000000000000"),
            ("1e21", "1e+21"),
            ("1e-7", "1e-7"),
            ("0.1", "0.1"),
            ("2^53", "9007199254740992"),
            ("1/0", r#"{"m":null,"t":"numeric","v":"inf"}"#),
            ("'a/\"\\\\\\1\\n'", r#""a/\"\\\u0001\n""#),
            (
                "buffer.fromstring('hello')",
                r#"{"m":null,"t":"buffer","base64":"aGVsbG8="}"#,
            ),
        ] {
            assert_eq!(encoded(&lua, source, false).unwrap(), text, "{source}");
        }
        for (source, why) in [
            ("{[true] = 1}", "Invalid table key type used"),
            ("'\\255'", "Can't convert to JSON"),
            (
                "(function() local t = {} t.t = t return t end)()",
                "tables cannot be cyclic",
            ),
            (
                "(function() local t = {} for _ = 1, 300 do t = {t} end return t end)()",
                "Max lua stack size reached",
            ),
        ] {
            let refused = Refused::Why(why.to_owned());
            assert_eq!(encoded(&lua, source, false), Err(refused), "{source}");
        }
    }

    #[test]
    fn a_kept_value_loses_nothing() {
        let lua = Lua::new();
        for source in ["{1, 2, x = 3}", "{1, [9] = 1}", "{[true] = 1}", "'\\255'"] {
            let refused = encoded(&lua, source, true);
            assert!(matches!(refused, Err(Refused::Why(_))), "{source}");
        }
        assert_eq!(
            encoded(&lua, "{print}", true),
            Err(Refused::Type("function".to_owned()))
        );
        let deep = "(function() local t = {} for _ = 1, 399 do t = {t} end return t end)()";
        let text = encoded(&lua, deep, true).unwrap();
        assert!(decode(&lua, text.as_bytes()).unwrap().is_some());
        for source in ["1/0", "-1/0"] {
            let text = encoded(&lua, source, true).unwrap();
            let back = decode(&lua, text.as_bytes()).unwrap().unwrap();
            assert_eq!(back, lua.load(source).eval::<LuaValue>().unwrap());
        }
    }

    #[test]
    fn base64_goes_both_ways() {
        for (plain, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v")] {
            assert_eq!(to_base64(plain.as_bytes()), text);
            assert_eq!(from_base64(text).unwrap(), plain.as_bytes());
        }
        assert_eq!(from_base64("a*=="), None);
    }

    #[test]
    fn text_that_is_not_json_does_not_read() {
        let lua = Lua::new();
        for text in [
            "",
            " ",
            "nul",
            "NaN",
            "1e999",
            "01",
            "1.",
            ".5",
            "+1",
            "[1,]",
            "{\"a\":1,}",
            "{a:1}",
            "[1",
            "\"\n\"",
            "\"\\x\"",
            "\"\\ud800\"",
            "1 2",
            "'a'",
        ] {
            assert_eq!(decode(&lua, text.as_bytes()).unwrap(), None, "{text}");
        }
        let read = |text: &str| decode(&lua, text.as_bytes()).unwrap().unwrap();
        assert_eq!(read(" -1.5e2 "), LuaValue::Number(-150.0));
        assert_eq!(read("null"), LuaValue::Nil);
        let check: mlua::Function = lua
            .load(
                "local t = ... \
                 return t.a == 2 and t.b == nil and t.c[2].d == true \
                 and t.e == '\\u{1F600}/'",
            )
            .into_function()
            .unwrap();
        let table = read(r#"{"a":1,"a":2,"b":null,"c":[null,{"d":true}],"e":"\ud83d\ude00\/"}"#);
        assert!(check.call::<bool>(table).unwrap());
    }
}
