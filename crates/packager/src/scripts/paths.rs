//! The paths of assets in a script's source, each with where it is, and putting others in
//! their place. Only a string that is a path and nothing else is changed: what a script
//! puts together as it runs is told of and left.

use std::ops::Range;

use crate::asset_refs::references;
use crate::scripts::luau::{self, Word};
use crate::scripts::unescaped;

/// How a path is written in a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A string that is the path and nothing else.
    Whole,
    /// A piece the script puts together with others.
    Piece,
    /// A word of a longer text.
    Within,
}

/// A path in a script's source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// Where it is, without the quotes round it.
    pub range: Range<usize>,
    /// Its line, from 1.
    pub line: usize,
    /// What it says, as the script has it when it runs.
    pub reference: String,
    pub form: Form,
}

/// Every `asset://` in the strings of a source, in its order. Comments are not looked in.
pub fn in_source(source: &str) -> Vec<Written> {
    let mut found = Vec::new();
    // The name of the scheme is in a source that has any, in whatever case.
    if !source.to_ascii_lowercase().contains("asset://") {
        return found;
    }
    let words = luau::words(source);
    let joins = |at: Option<usize>| {
        let word = at.and_then(|at| words.get(at));
        matches!(word, Some((Word::Sign(".." | "..="), _)))
    };
    // How deep in interpolated strings a word is, where each text is a piece.
    let mut inside = 0usize;
    for (at, (word, line)) in words.iter().enumerate() {
        let text = match word {
            Word::Text(text) => *text,
            Word::Sign(luau::TICK) => {
                inside += 1;
                continue;
            }
            Word::Sign(luau::TICK_END) => {
                inside = inside.saturating_sub(1);
                continue;
            }
            _ => continue,
        };
        let start = text.as_ptr() as usize - source.as_ptr() as usize;
        let in_hole = inside > 0 && !is_quoted(source, start);
        let whole = text.trim();
        if references::is_by_path(whole) && whole.matches("://").count() == 1 {
            let from = start + (text.len() - text.trim_start().len());
            let reference = unescaped(whole).into_owned();
            let marked = |(at, _)| {
                let rest: &str = &reference[at..];
                references::format_mark(rest).is_some()
            };
            let piece = in_hole
                || joins(at.checked_sub(1))
                || joins(Some(at + 1))
                || reference.ends_with('/')
                || reference.match_indices('%').any(marked);
            found.push(Written {
                range: from..from + whole.len(),
                line: *line,
                form: if piece { Form::Piece } else { Form::Whole },
                reference,
            });
            continue;
        }
        for begins in references::starts(text) {
            let rest = &text[begins..];
            if !references::is_by_path(rest) {
                continue;
            }
            let ends = |c: char| c.is_whitespace() || "\"'`<>{}()[],;|\\".contains(c);
            let word = rest.split(ends).next().unwrap_or_default();
            let from = start + begins;
            found.push(Written {
                range: from..from + word.len(),
                line: line + text[..begins].matches('\n').count(),
                reference: word.to_owned(),
                form: if in_hole { Form::Piece } else { Form::Within },
            });
        }
    }
    found
}

/// Whether the text that starts here is a string of its own, and not a stretch of an
/// interpolated one.
fn is_quoted(source: &str, start: usize) -> bool {
    matches!(source[..start].chars().next_back(), Some('"' | '\'' | '['))
}

/// The source with other texts in the place of some of its [whole](Form::Whole) paths.
/// `None` where one could not be written within the quotes it is in.
pub fn replaced(source: &str, changes: &[(&Written, String)]) -> Option<String> {
    let mut changes: Vec<_> = changes.iter().collect();
    changes.sort_by_key(|(written, _)| written.range.start);
    let mut out = String::with_capacity(source.len());
    let mut from = 0;
    for (written, text) in changes {
        let (before, rest) = (source.get(from..written.range.start)?, written.range.end);
        out.push_str(before);
        // The quote is the last sign before it that is no space.
        let quote = source[..written.range.start]
            .trim_end()
            .chars()
            .next_back()?;
        for letter in text.chars() {
            match (quote, letter) {
                ('[', ']') => return None,
                ('[', _) => {}
                ('`', '{') => out.push('\\'),
                (_, '\\') => out.push('\\'),
                (quote, letter) if quote == letter => out.push('\\'),
                _ => {}
            }
            out.push(letter);
        }
        from = rest;
    }
    out.push_str(source.get(from..)?);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"-- "asset://comment.png"
local a = "asset://a.png" local b = ' ASSET://it\'s.png '
local c = [[asset://c.png]] local d = `asset://d.png`
local folder = "asset://images/"
local e = "asset://e" .. ".png"
local f = `asset://f/{"asset://in hole.png"}.png`
local g = ("asset://%s.png"):format(x)
print("see asset://h.png, or asset://i.png")
"#;

    #[test]
    fn each_path_is_told_by_how_it_is_written() {
        let found = in_source(SOURCE);
        let told: Vec<_> = found
            .iter()
            .map(|it| (it.line, it.reference.as_str(), it.form))
            .collect();
        use Form::{Piece, Whole, Within};
        assert_eq!(
            told,
            [
                (2, "asset://a.png", Whole),
                (2, "ASSET://it's.png", Whole),
                (3, "asset://c.png", Whole),
                (3, "asset://d.png", Whole),
                (4, "asset://images/", Piece),
                (5, "asset://e", Piece),
                (6, "asset://f/", Piece),
                (6, "asset://in hole.png", Whole),
                (7, "asset://%s.png", Piece),
                (8, "asset://h.png", Within),
                (8, "asset://i.png", Within),
            ]
        );
        assert!(in_source("local a = 'rbxasset://a.png'").is_empty());
    }

    #[test]
    fn what_takes_a_paths_place_is_written_for_its_quotes() {
        let found = in_source(SOURCE);
        let whole: Vec<_> = found.iter().filter(|it| it.form == Form::Whole).collect();
        let changes = [
            (whole[0], "asset://x \"y\".png".to_owned()),
            (whole[1], "asset://it's \"y\".png".to_owned()),
            (whole[2], "rbxassetid://1".to_owned()),
            (whole[3], "asset://{d}.png".to_owned()),
        ];
        let made = replaced(SOURCE, &changes).unwrap();
        for part in [
            r#"local a = "asset://x \"y\".png" local b = ' asset://it\'s "y".png '"#,
            r"[[rbxassetid://1]] local d = `asset://\{d}.png`",
            "-- \"asset://comment.png\"\n",
        ] {
            assert!(made.contains(part), "{part}\n{made}");
        }
        assert_eq!(in_source(&made)[0].reference, "asset://x \"y\".png");
        assert!(replaced(SOURCE, &[(whole[2], "asset://[a].png".to_owned())]).is_none());
        assert_eq!(replaced(SOURCE, &[]).unwrap(), SOURCE);
    }
}
