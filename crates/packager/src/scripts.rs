//! Finds the assets a script names, by reading its source as Luau's words: strings,
//! numbers, names and signs, with comments left out. Nothing is run.
//!
//! - A reference written out in a string, as `"rbxassetid://123"`, is sure.
//! - A plain number is only taken where the words round it say it is an asset: given
//!   to a call that loads one (`LoadAsset(123)`, `require(123)`), or set to a property
//!   that holds one (`SoundId = 123`). It is marked possible. Any other number is not
//!   an asset, however long.
//! - A reference whose id is put together as the script runs, as `"rbxassetid://" .. id`,
//!   cannot be read; where it is made is said.

use crate::references::{self, AssetKind};

/// An asset a script names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The line it is on, from 1.
    pub line: usize,
    /// The reference as written, or `rbxassetid://` and the number.
    pub reference: String,
    /// What it is, when the words round it say.
    pub kind: Option<AssetKind>,
    /// Whether it is only a number that may be an asset's id.
    pub possible: bool,
}

/// What a script's source names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub found: Vec<Found>,
    /// The lines where a reference's id is put together as the script runs.
    pub made: Vec<usize>,
}

/// The calls that load an asset by a plain id, with what they load. `require` is one
/// only when it is not a method, and the others only when they are.
const LOADERS: [(&str, Option<AssetKind>); 5] = [
    ("LoadAsset", Some(AssetKind::Model)),
    ("LoadAssetAsync", Some(AssetKind::Model)),
    ("require", Some(AssetKind::Module)),
    ("fromAssetId", None),
    ("fromId", Some(AssetKind::Font)),
];

/// The fewest digits of a plain number set to a property that is taken as an id: a
/// shorter one is more likely an index into a list of the script's own.
const LEAST_DIGITS: usize = 5;

#[derive(Clone, Debug, PartialEq)]
enum Word<'s> {
    Name(&'s str),
    /// What a string holds, escapes left as they are: none is used in a reference.
    Text(&'s str),
    /// A whole decimal number, its underscores taken out.
    Number(String),
    /// Any other number.
    OtherNumber,
    Sign(u8),
    /// `..`
    Join,
}

type Words<'s> = [(Word<'s>, usize)];

/// The assets a script's source names.
pub fn scan(source: &str) -> Scan {
    let words = words(source);
    let mut scan = Scan::default();
    for (at, (word, line)) in words.iter().enumerate() {
        match word {
            Word::Text(text) => scan_text(text, *line, &words, at, &mut scan),
            Word::Number(digits) => {
                if let Some(kind) = number_kind(&words, at, digits) {
                    push_id(digits, *line, kind, true, &mut scan);
                }
            }
            _ => {}
        }
    }
    scan
}

fn push_id(digits: &str, line: usize, kind: Option<AssetKind>, possible: bool, scan: &mut Scan) {
    if let Some(id) = digits.parse().ok().filter(|&id: &u64| id > 0) {
        scan.found.push(Found {
            line,
            reference: references::reference_to(id),
            kind,
            possible,
        });
    }
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The references a string holds: one, or several as in a list kept as text. A string
/// that is a number alone is taken as a number is.
fn scan_text(text: &str, line: usize, words: &Words<'_>, at: usize, scan: &mut Scan) {
    if all_digits(text) {
        if let Some(kind) = number_kind(words, at, text) {
            push_id(text, line, kind, true, scan);
        }
        return;
    }
    let mut from = 0;
    while let Some(start) = next_start(text, from) {
        let rest = &text[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || "\"'`<>{}()[],;|\\".contains(c))
            .unwrap_or(rest.len());
        let reference = &rest[..end];
        from = start + end.max(1);
        let line = line + text[..start].matches('\n').count();
        if !references::is_reference(reference) {
            continue;
        }
        let lower = reference.to_ascii_lowercase();
        if !(lower.ends_with("rbxassetid://") || lower.ends_with("id=")) {
            // A scheme with nothing after it names nothing.
            if !lower.ends_with("://") {
                scan.found.push(Found {
                    line,
                    reference: reference.to_owned(),
                    kind: kind_before(words, at),
                    possible: false,
                });
            }
            continue;
        }
        // The id is not in the string: it may be a number joined to its end.
        let ends_text = start + end == text.len();
        let joined = match (words.get(at + 1), words.get(at + 2)) {
            (Some((Word::Join, _)), Some((next, _))) if ends_text => match next {
                Word::Number(digits) => Some(digits.as_str()),
                Word::Text(digits) if all_digits(digits) => Some(*digits),
                _ => None,
            },
            _ => None,
        };
        match joined {
            Some(digits) => push_id(digits, line, kind_before(words, at), false, scan),
            None => scan.made.push(line),
        }
    }
}

/// Where the next reference in a text may start: at `rbx` or `http`.
fn next_start(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    (from..bytes.len()).find(|&at| {
        let starts = |word: &[u8]| {
            bytes
                .get(at..at + word.len())
                .is_some_and(|run| run.eq_ignore_ascii_case(word))
        };
        (at == 0 || !bytes[at - 1].is_ascii_alphanumeric()) && (starts(b"rbx") || starts(b"http"))
    })
}

/// What the word at `at` is, from the property it is set to or the call it is given to.
fn kind_before(words: &Words<'_>, at: usize) -> Option<AssetKind> {
    if let Some(property) = property_before(words, at) {
        return references::kind_of(None, property);
    }
    loader_before(words, at).flatten()
}

fn back<'w, 's>(words: &'w Words<'s>, at: usize, by: usize) -> Option<&'w Word<'s>> {
    Some(&words[at.checked_sub(by)?].0)
}

/// The property or field the word at `at` is set to: `name =` or `["name"] =`.
fn property_before<'s>(words: &Words<'s>, at: usize) -> Option<&'s str> {
    if back(words, at, 1)? != &Word::Sign(b'=') {
        return None;
    }
    match back(words, at, 2)? {
        Word::Name(name) => Some(name),
        Word::Sign(b']') => match back(words, at, 3)? {
            Word::Text(name) => Some(name),
            _ => None,
        },
        _ => None,
    }
}

/// What the call the word at `at` is the first argument of loads, if it loads an asset
/// by id: `LoadAsset(` with the word next.
fn loader_before(words: &Words<'_>, at: usize) -> Option<Option<AssetKind>> {
    if back(words, at, 1)? != &Word::Sign(b'(') {
        return None;
    }
    let Word::Name(name) = back(words, at, 2)? else {
        return None;
    };
    let method = matches!(back(words, at, 3), Some(Word::Sign(b'.' | b':')));
    let (_, kind) = LOADERS.iter().find(|(loader, _)| loader == name)?;
    (method != (*name == "require")).then_some(*kind)
}

/// Whether a plain number at `at` may be an asset's id, and of what kind.
fn number_kind(words: &Words<'_>, at: usize, digits: &str) -> Option<Option<AssetKind>> {
    // The number must be the whole value: `SoundId = 12345 + n` is not an id.
    let whole = match words.get(at + 1).map(|(word, _)| word) {
        None | Some(Word::Name(_)) => true,
        Some(Word::Sign(sign)) => b",;)}".contains(sign),
        _ => false,
    };
    if !whole {
        return None;
    }
    if let Some(kind) = loader_before(words, at) {
        return Some(kind);
    }
    let kind = references::kind_of(None, property_before(words, at)?)?;
    (digits.len() >= LEAST_DIGITS).then_some(Some(kind))
}

/// Splits a source into its words, each with its line.
fn words(source: &str) -> Vec<(Word<'_>, usize)> {
    let bytes = source.as_bytes();
    let mut words = Vec::new();
    let mut at = 0;
    let mut line = 1;
    while at < bytes.len() {
        let start = at;
        let first = bytes[at];
        let next = bytes.get(at + 1).copied();
        let word = match first {
            b'-' if next == Some(b'-') => {
                at = match long_bracket(bytes, at + 2) {
                    Some((_, _, end)) => end,
                    None => end_of_line(bytes, at),
                };
                None
            }
            b'"' | b'\'' | b'`' => {
                at += 1;
                // An interpolated string may run over lines; the others end with theirs.
                while at < bytes.len()
                    && bytes[at] != first
                    && (bytes[at] != b'\n' || first == b'`')
                {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                let end = at.min(bytes.len());
                at = end + 1;
                source.get(start + 1..end).map(Word::Text)
            }
            b'0'..=b'9' => {
                while at < bytes.len()
                    && (bytes[at].is_ascii_alphanumeric()
                        || bytes[at] == b'_'
                        || (bytes[at] == b'.' && bytes.get(at + 1) != Some(&b'.')))
                {
                    at += 1;
                }
                let digits = source[start..at].replace('_', "");
                Some(if all_digits(&digits) {
                    Word::Number(digits)
                } else {
                    Word::OtherNumber
                })
            }
            b'.' if next == Some(b'.') => {
                at += 2;
                Some(Word::Join)
            }
            b'=' | b'~' | b'<' | b'>' if next == Some(b'=') => {
                // A comparison, which sets nothing.
                at += 2;
                Some(Word::Sign(b'~'))
            }
            _ if first.is_ascii_alphabetic() || first == b'_' => {
                while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                    at += 1;
                }
                Some(Word::Name(&source[start..at]))
            }
            _ => match long_bracket(bytes, at) {
                Some((from, to, end)) => {
                    at = end;
                    source.get(from..to).map(Word::Text)
                }
                None => {
                    at += 1;
                    (!first.is_ascii_whitespace()).then_some(Word::Sign(first))
                }
            },
        };
        if let Some(word) = word {
            words.push((word, line));
        }
        at = at.min(bytes.len());
        line += bytes[start..at].iter().filter(|&&b| b == b'\n').count();
    }
    words
}

fn end_of_line(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |n| from + n)
}

/// A long bracket at `at`, as `[[ ]]` or `[=[ ]=]`: where what it holds starts and ends,
/// and where it ends itself.
fn long_bracket(bytes: &[u8], at: usize) -> Option<(usize, usize, usize)> {
    if bytes.get(at) != Some(&b'[') {
        return None;
    }
    let level = bytes[at + 1..].iter().take_while(|&&b| b == b'=').count();
    if bytes.get(at + 1 + level) != Some(&b'[') {
        return None;
    }
    let from = at + level + 2;
    let mut close = vec![b'='; level + 2];
    close[0] = b']';
    close[level + 1] = b']';
    let to = bytes[from..]
        .windows(close.len())
        .position(|run| run == close)
        .map(|n| from + n);
    Some(match to {
        Some(to) => (from, to, to + close.len()),
        None => (from, bytes.len(), bytes.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(source: &str) -> Vec<(usize, String, Option<AssetKind>, bool)> {
        scan(source)
            .found
            .into_iter()
            .map(|f| (f.line, f.reference, f.kind, f.possible))
            .collect()
    }

    fn id(n: u64) -> String {
        references::reference_to(n)
    }

    #[test]
    fn references_in_strings_are_sure() {
        let source = "local s = Instance.new('Sound')\n\
                      s.SoundId = \"rbxassetid://101\"\n\
                      decal.Texture = 'http://www.roblox.com/asset/?id=102'\n\
                      local t = { [\"AnimationId\"] = `rbxassetid://103`, 'rbxassetid://104' }\n\
                      local list = [[\nrbxassetid://105, rbxassetid://106\n]]\n\
                      icon.Image = \"rbxthumb://type=Asset&id=107&w=150&h=150\"\n\
                      x.MeshId = \"rbxassetid://\" .. 108\n";
        use AssetKind::*;
        let page = "http://www.roblox.com/asset/?id=102".to_owned();
        let thumb = "rbxthumb://type=Asset&id=107&w=150&h=150".to_owned();
        assert_eq!(
            found(source),
            [
                (2, id(101), Some(Sound), false),
                (3, page, Some(Image), false),
                (4, id(103), Some(Animation), false),
                (4, id(104), None, false),
                (6, id(105), None, false),
                (6, id(106), None, false),
                (8, thumb, Some(Image), false),
                (9, id(108), Some(Mesh), false),
            ]
        );
    }

    #[test]
    fn a_number_given_to_a_loader_or_an_asset_property_is_possible() {
        let source = "game:GetService('InsertService'):LoadAsset(201)\n\
                      local m = require(202)\n\
                      sound.SoundId = 1234567\n\
                      local t = { TextureId = \"7654321\"; MeshId = 1_234_568 }\n";
        use AssetKind::*;
        assert_eq!(
            found(source),
            [
                (1, id(201), Some(Model), true),
                (2, id(202), Some(Module), true),
                (3, id(1234567), Some(Sound), true),
                (4, id(7654321), Some(Image), true),
                (4, id(1234568), Some(Mesh), true),
            ]
        );
    }

    #[test]
    fn other_numbers_comments_and_comparisons_are_not_assets() {
        let source = "local userId = 123456789\n\
                      task.wait(1234567)\n\
                      -- sound.SoundId = \"rbxassetid://301\"\n\
                      --[==[ require(302)\n rbxassetid://303 ]==]\n\
                      if sound.SoundId == 1234567 then end\n\
                      row.Image = 3\n\
                      player.UserId = 1234567\n\
                      row.Texture = 1234567 + n\n\
                      row.Texture = 12345.5\n\
                      thing.require(1234567)\n\
                      LoadAsset(1234567)\n\
                      require(script.Parent.Module)\n\
                      print('see roblox.com', 'https://example.com/asset/?id=304', '1234567')\n";
        assert_eq!(found(source), []);
    }

    #[test]
    fn an_id_made_as_the_script_runs_is_said() {
        let source = "a.SoundId = 'rbxassetid://' .. id\n\
                      b.SoundId = `rbxassetid://{id}`\n\
                      c.Texture = 'http://www.roblox.com/asset/?id=' .. id\n";
        let scan = scan(source);
        assert_eq!(scan.found, []);
        assert_eq!(scan.made, [1, 2, 3]);
    }

    #[test]
    fn a_source_cut_short_is_read_as_far_as_it_goes() {
        for source in [
            "x = \"rbxassetid://1",
            "[[ rbxassetid://1",
            "--[[",
            "'\\",
            "[=",
            "é = 'é\\é",
            "",
        ] {
            let _ = scan(source);
        }
    }
}
