//! Which numbers can be an asset's id. Every id the packager takes passes through
//! [`check`]: those written out in a reference, those the scan of the scripts works out,
//! and those the developer adds by hand.

use std::fmt;

/// The largest id taken: 15 digits. The public API holds an asset's id in 64 bits, but a
/// script holds it as a Luau number, which is exact only to 2^53, about 9.0e15. Since
/// 2024 a new asset's id is no longer the next in order and has 14 digits or more, where
/// the ones before had 11 (Roblox's announcement of August 2024). A number of 16 digits
/// or more is so far beyond those that it is more likely something else.
pub const LARGEST: u64 = 999_999_999_999_999;

/// The smallest id that is only possible, one no asset prefix is joined to: 7 digits.
/// An index, a price, a size or a count is most often shorter. Ids under a million are
/// of the first assets made, which a game names by a whole reference if at all; one
/// joined to a prefix may be as small as 1.
pub const LEAST_POSSIBLE: u64 = 1_000_000;

/// How sure it is that a number is meant as an asset's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sure {
    /// It is in a reference, joined to a prefix, given to a call that loads an asset, or
    /// added by hand.
    Meant,
    /// It is a number that may be one.
    Possible,
}

/// Why a number is not taken as an asset's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    NotDigits,
    Negative,
    /// It has a fraction, an exponent, or is written in hexadecimal or binary.
    NotWhole,
    Zero,
    TooSmall,
    TooLarge,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refusal::NotDigits => "is not a number",
            Refusal::Negative => "is below 0, and an asset id is not",
            Refusal::NotWhole => "is not a whole number written in digits alone",
            Refusal::Zero => "is never an asset id",
            Refusal::TooSmall => "is too small to be taken as an asset id",
            Refusal::TooLarge => "is out of range: an asset id has at most 15 digits",
        })
    }
}

/// The id a text gives, or why it gives none. Space round it is let pass, and nothing
/// else but digits is.
pub fn check(text: &str, sure: Sure) -> Result<u64, Refusal> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(match text.strip_prefix('-') {
            Some(rest) if looks_like_number(rest) => Refusal::Negative,
            None if looks_like_number(text) => not_whole(text),
            _ => Refusal::NotDigits,
        });
    }
    match text.parse() {
        Ok(0) => Err(Refusal::Zero),
        Ok(id) if id > LARGEST => Err(Refusal::TooLarge),
        Ok(id) if id < LEAST_POSSIBLE && sure == Sure::Possible => Err(Refusal::TooSmall),
        Ok(id) => Ok(id),
        Err(_) => Err(Refusal::TooLarge),
    }
}

/// Why a number that is not digits alone is refused: `1e20` for its size.
fn not_whole(text: &str) -> Refusal {
    match text.parse::<f64>() {
        Ok(value) if value > LARGEST as f64 => Refusal::TooLarge,
        _ => Refusal::NotWhole,
    }
}

/// Whether a text is a number of any sort, as `-5`, `1.5`, `1e20`, `0xff` or `inf`, and
/// not words.
pub fn looks_like_number(text: &str) -> bool {
    let text = text.trim();
    let bare = text.strip_prefix(['-', '+']).unwrap_or(text);
    let based = bare
        .strip_prefix("0x")
        .or_else(|| bare.strip_prefix("0X"))
        .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        || bare
            .strip_prefix("0b")
            .is_some_and(|bits| !bits.is_empty() && bits.bytes().all(|b| b"01".contains(&b)));
    based || bare.parse::<f64>().is_ok()
}

/// A number as Luau source writes it, `_` between its digits taken out.
pub fn without_marks(text: &str) -> String {
    text.replace('_', "")
}

/// The most ids one range typed by hand may stand for.
pub const LONGEST_RANGE: u64 = 1000;

/// Reads ids typed or pasted by hand: numbers, references and an asset's page or URL,
/// apart by anything, and `100-120` for each from the first to the last. Gives the ids in
/// their order, each once, and what was not taken, with why.
pub fn read_list(text: &str) -> (Vec<u64>, Vec<String>) {
    let mut ids = Vec::new();
    let mut refused = Vec::new();
    let apart = |c: char| c.is_whitespace() || ",;|\"'`<>{}()[]".contains(c);
    for part in text.split(apart) {
        if !part.contains(|c: char| c.is_alphanumeric()) {
            // Punctuation, as the `=` of a table copied from a script.
            continue;
        }
        match read_part(part) {
            Ok(range) => ids.extend(range),
            Err(why) => refused.push(why),
        }
    }
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(*id));
    (ids, refused)
}

fn read_part(part: &str) -> Result<std::ops::RangeInclusive<u64>, String> {
    let one = |text: &str| check(text, Sure::Meant).map_err(|why| format!("{text} {why}"));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if let Some((from, to)) = part.split_once('-') {
        if digits(from) && digits(to) {
            let (from, to) = (one(from)?, one(to)?);
            if to < from {
                return Err(format!("{part} runs backwards"));
            }
            if to - from >= LONGEST_RANGE {
                return Err(format!(
                    "{part} is more than {LONGEST_RANGE} ids: give a shorter range"
                ));
            }
            return Ok(from..=to);
        }
    }
    let id = match crate::asset_refs::references::id_text(part) {
        Some(id) => one(id)?,
        None if part.contains("://") => return Err(format!("{part} names no asset id")),
        None => one(part)?,
    };
    Ok(id..=id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_a_whole_number_within_range() {
        use Refusal::*;
        use Sure::*;
        for (text, sure, expected) in [
            ("1", Meant, Ok(1)),
            (" 1818\n", Meant, Ok(1818)),
            ("0123", Meant, Ok(123)),
            ("0", Meant, Err(Zero)),
            ("000", Possible, Err(Zero)),
            ("999999", Meant, Ok(999_999)),
            ("999999", Possible, Err(TooSmall)),
            ("1000000", Possible, Ok(1_000_000)),
            ("999999999999999", Possible, Ok(LARGEST)),
            ("1000000000000000", Meant, Err(TooLarge)),
            // The first a Luau number cannot hold, and more than 64 bits hold.
            ("9007199254740993", Meant, Err(TooLarge)),
            ("99999999999999999999999", Meant, Err(TooLarge)),
            ("1e20", Meant, Err(TooLarge)),
            ("inf", Meant, Err(TooLarge)),
            ("1e9", Meant, Err(NotWhole)),
            ("123.0", Meant, Err(NotWhole)),
            ("0.5", Possible, Err(NotWhole)),
            ("0xff", Meant, Err(NotWhole)),
            ("0b11", Meant, Err(NotWhole)),
            ("NaN", Meant, Err(NotWhole)),
            ("+5", Meant, Err(NotWhole)),
            ("-5", Meant, Err(Negative)),
            ("-inf", Meant, Err(Negative)),
            ("12 34", Meant, Err(NotDigits)),
            ("1_000", Meant, Err(NotDigits)),
            ("sword", Meant, Err(NotDigits)),
            ("-", Meant, Err(NotDigits)),
            ("", Meant, Err(NotDigits)),
            ("١٢٣", Meant, Err(NotDigits)),
        ] {
            assert_eq!(check(text, sure), expected, "{text}");
        }
        const { assert!(LARGEST < 1 << 53) };
    }

    #[test]
    fn ids_are_read_from_whatever_is_pasted() {
        let text = "101, 102;103\n\trbxassetid://104 'http://www.roblox.com/asset/?id=105'\n\
                    https://create.roblox.com/store/asset/106/A-Name\n\
                    https://www.roblox.com/library/107/Name { Sword = 108, 101 } 110-112";
        let (ids, refused) = read_list(text);
        assert_eq!(ids, [101, 102, 103, 104, 105, 106, 107, 108, 110, 111, 112]);
        assert_eq!(refused, ["Sword is not a number"]);

        let (ids, refused) = read_list(
            "0 -5 1e20 1.5 9-8 1-5000 rbxassetid://1000000000000000 https://example.com/5",
        );
        assert_eq!(ids, [] as [u64; 0]);
        assert_eq!(
            refused,
            [
                "0 is never an asset id",
                "-5 is below 0, and an asset id is not",
                "1e20 is out of range: an asset id has at most 15 digits",
                "1.5 is not a whole number written in digits alone",
                "9-8 runs backwards",
                "1-5000 is more than 1000 ids: give a shorter range",
                "1000000000000000 is out of range: an asset id has at most 15 digits",
                "https://example.com/5 names no asset id",
            ]
        );
    }
}
