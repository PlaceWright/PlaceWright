//! Reading the two text formats: lines of words, `#` comments, numbers.

use std::fmt;
use std::iter::Peekable;
use std::str::SplitWhitespace;

/// A rig or clip file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// The line the problem is on, counted from 1. Zero if it is about the whole file.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ParseError {}

pub(crate) fn error<T>(line: usize, message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        line,
        message: message.into(),
    })
}

/// The words of one line.
pub(crate) struct Words<'a> {
    pub(crate) line: usize,
    words: Peekable<SplitWhitespace<'a>>,
}

impl<'a> Words<'a> {
    /// The next word, or an error naming what was expected.
    pub(crate) fn word(&mut self, what: &str) -> Result<&'a str, ParseError> {
        match self.words.next() {
            Some(word) => Ok(word),
            None => error(self.line, format!("{what} expected")),
        }
    }

    /// The next word as the name of an instance: an underscore stands for a space.
    pub(crate) fn name(&mut self, what: &str) -> Result<String, ParseError> {
        Ok(self.word(what)?.replace('_', " "))
    }

    /// The next word without taking it.
    pub(crate) fn peek(&mut self) -> Option<&'a str> {
        self.words.peek().copied()
    }

    pub(crate) fn number(&mut self, what: &str) -> Result<f64, ParseError> {
        let word = self.word(what)?;
        match word.parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(number),
            _ => error(self.line, format!("{what} expected, not `{word}`")),
        }
    }

    pub(crate) fn vector(&mut self, what: &str) -> Result<[f64; 3], ParseError> {
        Ok([self.number(what)?, self.number(what)?, self.number(what)?])
    }

    pub(crate) fn boolean(&mut self, what: &str) -> Result<bool, ParseError> {
        match self.word(what)? {
            "true" => Ok(true),
            "false" => Ok(false),
            word => error(self.line, format!("true or false expected, not `{word}`")),
        }
    }

    /// Fails if the line has more words.
    pub(crate) fn end(&mut self) -> Result<(), ParseError> {
        match self.words.next() {
            Some(word) => error(self.line, format!("unexpected `{word}`")),
            None => Ok(()),
        }
    }
}

/// The lines of a file that say something: comments and blank lines are left out.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = Words<'_>> {
    text.lines().enumerate().filter_map(|(index, line)| {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace().peekable();
        words.peek()?;
        Some(Words {
            line: index + 1,
            words,
        })
    })
}

/// Takes the first line, which names the format and its version.
pub(crate) fn header<'a>(
    lines: &mut impl Iterator<Item = Words<'a>>,
    format: &str,
) -> Result<(), ParseError> {
    let Some(mut first) = lines.next() else {
        return error(0, format!("the file is empty; `{format} 1` expected"));
    };
    let (name, version) = (first.word("the format")?, first.word("the version")?);
    if name != format || version != "1" {
        return error(first.line, format!("`{format} 1` expected"));
    }
    first.end()
}
