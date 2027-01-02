//! JSON with comments and trailing commas, as project, model and meta files are written.
//! Every value knows its line, for the errors, and a number keeps its text.

use std::ops::Range;

/// A value, and where it is in the text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Node {
    /// The line it starts on, counted from 1.
    pub line: usize,
    /// Where it is in the text, in bytes, a byte order mark not counted.
    pub span: Range<usize>,
    /// Where the name of the field it is the value of starts, or it itself for any other.
    pub from: usize,
    pub value: Json,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    /// The number as it is written.
    Number(String),
    String(String),
    Array(Vec<Node>),
    /// The fields in the file's order. One name may be there twice.
    Object(Vec<(String, Node)>),
}

impl Node {
    /// A value that is in no text yet.
    pub fn new(value: Json) -> Node {
        Node {
            line: 0,
            span: 0..0,
            from: 0,
            value,
        }
    }

    /// What the value is, for a message.
    pub fn kind(&self) -> &'static str {
        match &self.value {
            Json::Null => "null",
            Json::Bool(_) => "true or false",
            Json::Number(_) => "a number",
            Json::String(_) => "text",
            Json::Array(_) => "a list",
            Json::Object(_) => "an object",
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.value {
            Json::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match &self.value {
            Json::Number(text) => text.parse().ok(),
            _ => None,
        }
    }

    /// The numbers of a list of `N` of them.
    pub fn numbers<const N: usize>(&self) -> Option<[f64; N]> {
        let Json::Array(items) = &self.value else {
            return None;
        };
        let numbers: Option<Vec<f64>> = items.iter().map(Node::number).collect();
        numbers?.try_into().ok()
    }

    /// The same value for `serde`.
    pub fn plain(&self) -> serde_json::Value {
        match &self.value {
            Json::Null => serde_json::Value::Null,
            Json::Bool(is) => (*is).into(),
            Json::Number(text) => serde_json::from_str(text).unwrap_or_default(),
            Json::String(text) => text.as_str().into(),
            Json::Array(items) => items.iter().map(Node::plain).collect(),
            Json::Object(fields) => {
                let fields = fields.iter().map(|(name, of)| (name.clone(), of.plain()));
                serde_json::Value::Object(fields.collect())
            }
        }
    }
}

/// What is wrong with the text, and on which line.
pub(crate) type Fault = (usize, String);

/// How deep lists and objects may lie in each other. More is taken for a mistake, since
/// each level takes room on the stack.
const DEEPEST: usize = 256;

/// Reads the one value in a text, or none where there is nothing in it.
pub(crate) fn parse(text: &str) -> Result<Option<Node>, Fault> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = Parser {
        text,
        at: 0,
        line: 1,
        depth: 0,
    };
    parser.skip()?;
    if parser.peek().is_none() {
        return Ok(None);
    }
    let value = parser.value()?;
    parser.skip()?;
    match parser.peek() {
        None => Ok(Some(value)),
        Some(found) => Err(parser.fault(format!("`{found}` after the end of the value"))),
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    line: usize,
    depth: usize,
}

impl Parser<'_> {
    fn fault(&self, what: impl Into<String>) -> Fault {
        (self.line, what.into())
    }

    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.at += next.len_utf8();
        if next == '\n' {
            self.line += 1;
        }
        Some(next)
    }

    fn eat(&mut self, wanted: char) -> bool {
        let there = self.peek() == Some(wanted);
        if there {
            self.next();
        }
        there
    }

    /// Passes over space and comments.
    fn skip(&mut self) -> Result<(), Fault> {
        loop {
            if self.rest().starts_with("//") {
                while self.peek().is_some_and(|next| next != '\n') {
                    self.next();
                }
            } else if self.rest().starts_with("/*") {
                let opened = self.line;
                self.at += 2;
                while !self.rest().starts_with("*/") {
                    if self.next().is_none() {
                        return Err((opened, "a comment that is not closed".to_owned()));
                    }
                }
                self.at += 2;
            } else if self.peek().is_some_and(char::is_whitespace) {
                self.next();
            } else {
                return Ok(());
            }
        }
    }

    fn value(&mut self) -> Result<Node, Fault> {
        let (line, from) = (self.line, self.at);
        let value = match self.peek() {
            None => return Err(self.fault("the file ends where a value should be")),
            Some('{') => self.within(Self::object)?,
            Some('[') => self.within(Self::array)?,
            Some('"') => Json::String(self.string()?),
            Some('-' | '0'..='9') => self.number()?,
            Some(_) => self.word()?,
        };
        Ok(Node {
            line,
            span: from..self.at,
            from,
            value,
        })
    }

    fn within(&mut self, read: fn(&mut Self) -> Result<Json, Fault>) -> Result<Json, Fault> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(self.fault(format!(
                "more than {DEEPEST} lists and objects in each other"
            )));
        }
        self.next();
        let read = read(self);
        self.depth -= 1;
        read
    }

    /// Passes over the comma after an item. False where the closing bracket was there.
    fn another(&mut self, close: char) -> Result<bool, Fault> {
        self.skip()?;
        if self.eat(close) {
            return Ok(false);
        }
        if !self.eat(',') {
            return Err(match self.peek() {
                Some(found) => self.fault(format!("`{found}` where `,` or `{close}` should be")),
                None => self.fault(format!("the file ends before the `{close}`")),
            });
        }
        self.skip()?;
        Ok(!self.eat(close))
    }

    fn array(&mut self) -> Result<Json, Fault> {
        let mut items = Vec::new();
        self.skip()?;
        let mut more = !self.eat(']');
        while more {
            items.push(self.value()?);
            more = self.another(']')?;
        }
        Ok(Json::Array(items))
    }

    fn object(&mut self) -> Result<Json, Fault> {
        let mut fields = Vec::new();
        self.skip()?;
        let mut more = !self.eat('}');
        while more {
            if self.peek() != Some('"') {
                return Err(self.fault("a field whose name is not in double quotes"));
            }
            let from = self.at;
            let name = self.string()?;
            self.skip()?;
            if !self.eat(':') {
                return Err(self.fault(format!("no `:` after \"{name}\"")));
            }
            self.skip()?;
            let value = self.value()?;
            fields.push((name, Node { from, ..value }));
            more = self.another('}')?;
        }
        Ok(Json::Object(fields))
    }

    fn string(&mut self) -> Result<String, Fault> {
        self.next();
        let mut text = String::new();
        loop {
            match self.peek() {
                None | Some('\n') => return Err(self.fault("text whose `\"` is not closed")),
                Some('"') => {
                    self.next();
                    return Ok(text);
                }
                Some('\\') => {
                    self.next();
                    text.push(self.escape()?);
                }
                Some(plain) => {
                    self.next();
                    text.push(plain);
                }
            }
        }
    }

    fn escape(&mut self) -> Result<char, Fault> {
        Ok(match self.next() {
            Some(same @ ('"' | '\\' | '/')) => same,
            Some('b') => '\u{8}',
            Some('f') => '\u{c}',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('u') => {
                let mut units = vec![self.unit()?];
                // A character past the first 65,536 is written as two.
                if (0xd800..0xdc00).contains(&units[0]) && self.rest().starts_with("\\u") {
                    self.at += 2;
                    units.push(self.unit()?);
                }
                let text = String::from_utf16(&units).unwrap_or_default();
                let mut read = text.chars();
                match (read.next(), read.next()) {
                    (Some(one), None) => one,
                    _ => return Err(self.fault("a `\\u` that is half of a character")),
                }
            }
            _ => return Err(self.fault("a `\\` before something it cannot be before")),
        })
    }

    fn unit(&mut self) -> Result<u16, Fault> {
        let digits = self.rest().get(..4).unwrap_or_default();
        let hex = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        match u16::from_str_radix(digits, 16) {
            Ok(unit) if hex => {
                self.at += 4;
                Ok(unit)
            }
            _ => Err(self.fault("a `\\u` without four hexadecimal digits")),
        }
    }

    /// The letters, digits and signs from here on.
    fn run(&mut self) -> String {
        let in_word = |c: char| c.is_alphanumeric() || "+-._".contains(c);
        let rest = self.rest();
        let end = rest.find(|c| !in_word(c)).unwrap_or(rest.len());
        let word = rest[..end].to_owned();
        self.at += end;
        word
    }

    fn number(&mut self) -> Result<Json, Fault> {
        let text = self.run();
        match serde_json::from_str::<serde_json::Number>(&text) {
            Ok(_) => Ok(Json::Number(text)),
            Err(_) => Err(self.fault(format!("`{text}`, which is not a number JSON can hold"))),
        }
    }

    fn word(&mut self) -> Result<Json, Fault> {
        let word = self.run();
        match word.as_str() {
            "null" => Ok(Json::Null),
            "true" => Ok(Json::Bool(true)),
            "false" => Ok(Json::Bool(false)),
            "" => {
                let found = self.peek().unwrap_or(' ');
                Err(self.fault(format!("`{found}` where a value should be")))
            }
            _ => Err(self.fault(format!("`{word}`, which is not a value; text needs quotes"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        parse(text).unwrap().unwrap().plain().to_string()
    }

    #[test]
    fn comments_and_trailing_commas_are_passed_over() {
        let text = "\u{feff}// one\n{ /* two\n */ \"a\": [1, 2.5e1,], \"b\": {}, }\n// end";
        assert_eq!(plain(text), r#"{"a":[1,25.0],"b":{}}"#);
        assert_eq!(parse(" // nothing\n"), Ok(None));
    }

    #[test]
    fn text_is_unescaped() {
        let text = parse(r#""\"\\\/\b\f\n\r\t\u00e9\ud83d\ude00é""#);
        let text = text.unwrap().unwrap();
        assert_eq!(text.text(), Some("\"\\/\u{8}\u{c}\n\r\té😀é"));
    }

    #[test]
    fn values_know_their_lines() {
        let Json::Object(fields) = parse("{\n\"a\": 1,\n\n\"b\":\n2}").unwrap().unwrap().value
        else {
            panic!("not an object");
        };
        let lines: Vec<usize> = fields.iter().map(|(_, value)| value.line).collect();
        assert_eq!(lines, [2, 5]);
    }

    #[test]
    fn a_fault_is_told_with_its_line() {
        for (text, line) in [
            ("{\n\"a\" 1}", 2),
            ("{\n\"a\": 1\n\"b\": 2}", 3),
            ("[1,\n,2]", 2),
            ("[1\n", 2),
            ("{a: 1}", 1),
            ("\"a\n\"", 1),
            ("\n/* open", 2),
            ("01", 1),
            ("0x10", 1),
            ("1e999", 1),
            ("\"\\ud800\"", 1),
            ("\"\\u+123\"", 1),
            ("\"\\u12é\"", 1),
            ("nope", 1),
            ("1 2", 1),
            ("{\"a\":", 1),
        ] {
            let fault = parse(text).expect_err(text);
            assert_eq!(fault.0, line, "{text}: {}", fault.1);
        }
        assert!(parse(&"[".repeat(100_000)).is_err());
    }
}
