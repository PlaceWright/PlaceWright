//! The errors of a game's scripts in its server's log. A client can have a script fail as
//! often as it calls a remote, so each line of a script has so many of them a minute
//! written, and the rest counted.

use std::time::Instant;

use placewright_server::quiet::{Few, LeftOut};

/// How many errors of one line of a script are written in a minute. **Proposed:** far more
/// than anybody reads of one fault, and few enough that they hide no other.
const MOST_OF_A_LINE: u32 = 100;

/// The most of one error that is written, in bytes. **Proposed:** as much as the kept log
/// holds of a message.
const LONGEST: usize = 16 * 1024;

/// The most of where an error was that it is known by: a script's path is as long as the
/// game's names make it.
const LONGEST_PLACE: usize = 200;

pub struct ScriptErrors {
    began: Instant,
    lines: Few<String>,
}

impl Default for ScriptErrors {
    fn default() -> Self {
        ScriptErrors {
            began: Instant::now(),
            lines: Few::new(MOST_OF_A_LINE),
        }
    }
}

impl ScriptErrors {
    /// What is written of an error, if it is.
    pub fn may<'a>(&mut self, text: &'a str) -> Option<&'a str> {
        let now = self.began.elapsed().as_secs_f64();
        let place = place_of(text).to_owned();
        let may = self.lines.may(place, now);
        may.then(|| cut(text, LONGEST))
    }

    /// Says how many were left out, every now and then.
    pub fn tell(&mut self) {
        self.tell_at(self.began.elapsed().as_secs_f64());
    }

    fn tell_at(&mut self, now: f64) {
        for LeftOut { of, lines } in self.lines.left_out(now) {
            let at = match of.as_deref() {
                None | Some("") => "elsewhere",
                Some(place) => place,
            };
            eprintln!("warning: {lines} more errors of scripts at {at} were left out here");
        }
    }
}

impl Drop for ScriptErrors {
    fn drop(&mut self) {
        self.tell_at(f64::INFINITY);
    }
}

/// The start of `text`, of so many bytes at most.
fn cut(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

/// The `Path.Of.Script:12` an error begins with, or nothing if it does not.
fn place_of(text: &str) -> &str {
    let first = cut(text, LONGEST_PLACE).lines().next().unwrap_or("");
    // A name may hold a colon: the line's number is between two of them.
    let mut from = 0;
    while let Some(colon) = first[from..].find(':') {
        let number = from + colon + 1;
        let digits = first[number..].bytes().take_while(u8::is_ascii_digit);
        let end = number + digits.count();
        if end > number && first[end..].starts_with(':') {
            return &first[..end];
        }
        from = number;
    }
    ""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_told_apart_by_where_they_were() {
        let of = |text| place_of(text);
        assert_eq!(
            of("Workspace.Shop:12: no such item 7:8: x"),
            "Workspace.Shop:12"
        );
        assert_eq!(of("A:b:3: what\nstack traceback:"), "A:b:3");
        assert_eq!(of("no place"), "");
        assert_eq!(of("first\nA:1: second"), "");
    }

    #[test]
    fn a_fault_that_goes_on_hides_no_other() {
        let mut errors = ScriptErrors::default();
        let written = (0..10_000)
            .filter(|n| errors.may(&format!("A:1: no item {n}")).is_some())
            .count();
        assert_eq!(written, 100);
        assert_eq!(errors.may("A:2: another"), Some("A:2: another"));
        let long = "é".repeat(LONGEST);
        assert_eq!(errors.may(&long).unwrap().len(), LONGEST);
    }
}
