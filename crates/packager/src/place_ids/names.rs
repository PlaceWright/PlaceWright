//! How alike two names are, for setting the name beside an id against a place's.

use crate::scripts::words_of;

/// The words that say something is a place or its id, and not which place.
const PLAIN: [&str; 30] = [
    "place",
    "placeid",
    "id",
    "the",
    "to",
    "of",
    "a",
    "game",
    "teleport",
    "teleporter",
    "service",
    "config",
    "setting",
    "data",
    "table",
    "list",
    "module",
    "info",
    "constant",
    "name",
    "universe",
    "target",
    "destination",
    "dest",
    "number",
    "value",
    "my",
    "new",
    "world",
    "map",
];

/// The words of a name that say which place it is, each lower case, numbers among them,
/// in their order.
pub(super) fn words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    // The digits part a name as spaces do: `Dungeon2Boss`.
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        let is_digit = first.is_ascii_digit();
        let end = rest
            .find(|c: char| c.is_ascii_digit() != is_digit)
            .unwrap_or(rest.len());
        let (part, more) = rest.split_at(end);
        if is_digit {
            words.push(part.trim_start_matches('0').to_owned());
        } else {
            words.extend(words_of(part));
        }
        rest = more;
    }
    words.retain(|word| {
        let is_number = word.bytes().all(|b| b.is_ascii_digit());
        (is_number || word.chars().count() > 1) && !PLAIN.contains(&word.as_str())
    });
    words
}

/// The words of each file's name, without those that every one of them has.
pub(super) fn words_of_files(files: &[&str]) -> Vec<Vec<String>> {
    let all: Vec<Vec<String>> = files.iter().map(|file| words(file)).collect();
    let shared = |word: &String| all.len() > 1 && all.iter().all(|words| words.contains(word));
    all.iter()
        .map(|words| words.iter().filter(|w| !shared(w)).cloned().collect())
        .collect()
}

/// They have the same words.
pub(super) const SAME: u8 = 3;
/// One has all the words of the other.
pub(super) const WITHIN: u8 = 2;
/// They have a word in common.
pub(super) const ALIKE: u8 = 1;

/// How alike two names are by their words; 0 is not at all.
pub(super) fn alike(a: &[String], b: &[String]) -> u8 {
    let number = |word: &&String| word.bytes().all(|byte| byte.is_ascii_digit());
    let has_number = |words: &[String]| words.iter().any(|word| number(&word));
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let shares_number = a.iter().filter(number).any(|word| b.contains(word));
    if has_number(a) && has_number(b) && !shares_number {
        // `Dungeon1` and `Dungeon2` are two places.
        return 0;
    }
    let within = |a: &[String], b: &[String]| a.iter().all(|word| b.contains(word));
    let shares_word = a.iter().any(|word| !number(&word) && b.contains(word));
    match (within(a, b), within(b, a)) {
        (true, true) => SAME,
        _ if a.concat() == b.concat() => SAME,
        (true, _) | (_, true) if shares_word => WITHIN,
        _ if shares_word => ALIKE,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_alike_by_the_words_that_tell_places_apart() {
        for (a, b, expected) in [
            ("LOBBY_PLACE_ID", "Lobby", SAME),
            ("BossRoom", "boss room", SAME),
            ("Bossroom", "Boss Room", SAME),
            ("Dungeon", "The Dungeon v2", WITHIN),
            ("DungeonOne", "Dungeon Two", ALIKE),
            ("Dungeon1", "Dungeon2", 0),
            ("Dungeon1", "Dungeon 01", SAME),
            ("PLACE_1", "Place1", SAME),
            ("Arena1", "Lobby 1", 0),
            ("PlaceId", "Place", 0),
            ("Lobby", "Arena", 0),
        ] {
            assert_eq!(alike(&words(a), &words(b)), expected, "{a} and {b}");
        }
    }

    #[test]
    fn what_every_file_is_called_tells_none_apart() {
        let files = words_of_files(&["Sky Quest Lobby", "Sky Quest Arena"]);
        assert_eq!(files, [["lobby"], ["arena"]]);
    }
}
