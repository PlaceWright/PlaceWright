//! A line of the log: made safe to show when it is made, and written as one line of a file.
//!
//! In a file its parts have a tab between them: the time, the level, who wrote it, the
//! script, and the text, in which a tab, a line break and a backslash are `\t`, `\n` and
//! `\\`.

/// The longest text kept, in bytes.
const LONGEST: usize = 8 * 1024;
/// The longest name of a machine or a script, in characters.
const LONGEST_NAME: usize = 100;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    #[default]
    Info,
    Warning,
    Error,
}

impl Level {
    const ALL: [Level; 3] = [Level::Info, Level::Warning, Level::Error];

    pub fn word(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }

    pub fn named(word: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|level| level.word() == word)
    }
}

/// Who wrote a line.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Writer {
    Coordinator,
    /// What the admin did in the panel.
    Admin,
    /// The agent on a machine, by the machine's name.
    Machine(String),
    /// A game server, or a script in it, by the server's number.
    Server(u64),
}

impl Writer {
    /// As it is written in a file and in an address.
    pub fn word(&self) -> String {
        match self {
            Writer::Coordinator => "coordinator".to_owned(),
            Writer::Admin => "admin".to_owned(),
            Writer::Machine(name) => format!("machine {name}"),
            Writer::Server(number) => format!("server {number}"),
        }
    }

    pub fn named(word: &str) -> Option<Writer> {
        Some(match word.split_once(' ') {
            None if word == "coordinator" => Writer::Coordinator,
            None if word == "admin" => Writer::Admin,
            Some(("machine", name)) => Writer::Machine(name.to_owned()),
            Some(("server", number)) => Writer::Server(number.parse().ok()?),
            _ => return None,
        })
    }
}

/// One thing that was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// When, in milliseconds since 1970.
    pub ms: i64,
    pub level: Level,
    pub writer: Writer,
    /// The script that wrote it, whose name is empty where that is not known. None for what
    /// no script wrote.
    pub script: Option<String>,
    /// It may span several lines.
    pub text: String,
}

impl Line {
    /// Makes a line of whatever was written: of `text` and the names, which may be a
    /// player's, goes all that a terminal would obey, and of an address in them its
    /// password.
    pub fn new(ms: i64, level: Level, writer: Writer, script: Option<&str>, text: &str) -> Line {
        Line {
            ms,
            level,
            writer: match writer {
                Writer::Machine(named) => Writer::Machine(name(&named)),
                other => other,
            },
            script: script.map(script_name),
            text: cut(without_passwords(&clean(text)).trim_end()),
        }
    }

    /// The line of a file.
    pub(super) fn encode(&self) -> String {
        let script = match self.script.as_deref() {
            None => "-".to_owned(),
            Some("") => "script".to_owned(),
            Some(name) => format!("script {name}"),
        };
        let mut line = format!(
            "{}\t{}\t{}\t{script}\t",
            time_text(self.ms),
            self.level.word(),
            self.writer.word()
        );
        for c in self.text.chars() {
            match c {
                '\\' => line.push_str("\\\\"),
                '\n' => line.push_str("\\n"),
                '\t' => line.push_str("\\t"),
                c => line.push(c),
            }
        }
        line.push('\n');
        line
    }

    /// Reads [`encode`](Self::encode)'s line, without its line break.
    pub(super) fn decode(line: &str) -> Option<Line> {
        let mut parts = line.splitn(5, '\t');
        let ms = read_time(parts.next()?)?;
        let level = Level::named(parts.next()?)?;
        let writer = Writer::named(parts.next()?)?;
        let script = match parts.next()? {
            "-" => None,
            "script" => Some(String::new()),
            named => Some(named.strip_prefix("script ")?.to_owned()),
        };
        let mut text = String::new();
        let mut rest = parts.next()?.chars();
        while let Some(c) = rest.next() {
            text.push(match c {
                '\\' => match rest.next()? {
                    'n' => '\n',
                    't' => '\t',
                    other => other,
                },
                c => c,
            });
        }
        Some(Line {
            ms,
            level,
            writer,
            script,
            text,
        })
    }

    /// The bytes it takes, or near it.
    pub(super) fn size(&self) -> usize {
        self.text.len() + self.script.as_ref().map_or(0, String::len) + 48
    }
}

/// A name of one short line.
fn name(text: &str) -> String {
    one_line(text).chars().take(LONGEST_NAME).collect()
}

/// A script's name, of which the end says more than the beginning.
fn script_name(text: &str) -> String {
    let text = one_line(text);
    let more = text.chars().count().saturating_sub(LONGEST_NAME);
    text.chars().skip(more).collect()
}

fn one_line(text: &str) -> String {
    let text = clean(text).replace(['\n', '\t'], " ");
    text.trim().to_owned()
}

fn cut(text: &str) -> String {
    if text.len() <= LONGEST {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(LONGEST);
    format!("{} … (cut short)", &text[..end])
}

/// Text without what a terminal obeys, which is its sequences and every control character
/// but a line break and a tab, and without what turns the order of the letters round.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        match c {
            '\n' | '\t' => out.push(c),
            '\u{1b}' => {
                let mut after = rest.clone();
                match after.next() {
                    Some('[') => skip_sequence(&mut after),
                    Some(']' | 'P' | 'X' | '^' | '_') => skip_string(&mut after),
                    _ => {}
                }
                rest = after;
            }
            '\u{9b}' => skip_sequence(&mut rest),
            '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => skip_string(&mut rest),
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Passes over a sequence such as a colour's, up to the letter that ends it.
fn skip_sequence(rest: &mut std::str::Chars<'_>) {
    loop {
        let before = rest.clone();
        match rest.next() {
            Some('\u{20}'..='\u{3f}') => {}
            Some('\u{40}'..='\u{7e}') | None => return,
            // No part of one: what follows is text.
            Some(_) => {
                *rest = before;
                return;
            }
        }
    }
}

/// Passes over a string for the terminal, such as its window's title. One that never ends is
/// text, or it would hide all that follows.
fn skip_string(rest: &mut std::str::Chars<'_>) {
    let mut ahead = rest.clone();
    while let Some(c) = ahead.next() {
        match c {
            '\u{7}' | '\u{9c}' => {
                *rest = ahead;
                return;
            }
            '\u{1b}' if ahead.clone().next() == Some('\\') => {
                ahead.next();
                *rest = ahead;
                return;
            }
            '\n' | '\u{1b}' => return,
            _ => {}
        }
    }
}

/// Text with the password of each address such as `postgres://user:password@host` taken out.
/// Nothing of ours writes one; a library's error or a script's may.
fn without_passwords(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("://") {
        out.push_str(before);
        out.push_str("://");
        let ends = |c: char| c.is_whitespace() || "/?#\"'`<>".contains(c);
        let authority = &after[..after.find(ends).unwrap_or(after.len())];
        rest = after;
        let Some(at) = authority.rfind('@') else {
            continue;
        };
        if let Some(colon) = authority[..at].find(':') {
            out.push_str(&authority[..=colon]);
            out.push_str("***");
            rest = &after[at..];
        }
    }
    out.push_str(rest);
    out
}

/// The day that so many days since 1970 is: its year, month and day.
fn date(days: i64) -> (i64, i64, i64) {
    // Counted from March of the year 0, in eras of 400 years, so that a leap day is a year's
    // last.
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

/// The days since 1970 of a date.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let (era, year) = (year.div_euclid(400), year.rem_euclid(400));
    let month = if month > 2 { month - 3 } else { month + 9 };
    let day = (153 * month + 2) / 5 + day - 1;
    era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468
}

/// A day as `2027-01-31`, from the days since 1970.
pub(super) fn day_text(day: i64) -> String {
    let (year, month, day) = date(day);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Reads [`day_text`], and nothing written otherwise.
pub(super) fn read_day(text: &str) -> Option<i64> {
    let mut parts = text.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if !(0..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let found = days(year, month, day);
    (day_text(found) == text).then_some(found)
}

pub(super) fn day_of(ms: i64) -> i64 {
    ms.div_euclid(DAY_MS)
}

/// A time as `2027-01-31T14:02:17.123Z`.
fn time_text(ms: i64) -> String {
    let (day, left) = (day_of(ms), ms.rem_euclid(DAY_MS));
    let (seconds, ms) = (left / 1000, left % 1000);
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!(
        "{}T{hours:02}:{minutes:02}:{:02}.{ms:03}Z",
        day_text(day),
        seconds % 60
    )
}

fn read_time(text: &str) -> Option<i64> {
    let (day, time) = text.strip_suffix('Z')?.split_once('T')?;
    let (time, ms) = time.split_once('.')?;
    let mut parts = time.splitn(3, ':').map(str::parse::<i64>);
    let (hours, minutes, seconds) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    let seconds = (hours * 60 + minutes) * 60 + seconds;
    Some(read_day(day)? * DAY_MS + seconds * 1000 + ms.parse::<i64>().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(text: &str) -> String {
        Line::new(0, Level::Info, Writer::Coordinator, None, text).text
    }

    #[test]
    fn a_line_reads_back_whatever_is_in_it() {
        let text = "<b>\\n\n\tx</b>\u{1f600}\u{2028} \\";
        for (writer, script) in [
            (Writer::Coordinator, None),
            (Writer::Admin, None),
            (Writer::Machine("fra 1".to_owned()), None),
            (Writer::Server(12), Some("")),
            (Writer::Server(12), Some("Workspace.A b")),
        ] {
            let line = Line::new(1_798_761_737_123, Level::Error, writer, script, text);
            let encoded = line.encode();
            assert!(
                encoded.starts_with("2027-01-01T00:02:17.123Z\terror\t"),
                "{encoded}"
            );
            assert_eq!(encoded.matches('\n').count(), 1);
            assert_eq!(Line::decode(encoded.trim_end_matches('\n')), Some(line));
        }
        for wrong in ["", "x", "2027-01-01T00:00:00.000Z\tinfo\tnobody\t-\tx"] {
            assert_eq!(Line::decode(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_name_cannot_make_a_line_of_its_own() {
        let writer = Writer::Machine("a\tb\nc\u{1b}[31m".to_owned());
        let line = Line::new(0, Level::Info, writer, Some("x\n\ty"), "z");
        assert_eq!(line.writer, Writer::Machine("a b c".to_owned()));
        assert_eq!(line.script.as_deref(), Some("x  y"));
        assert_eq!(Line::decode(line.encode().trim_end()), Some(line));
    }

    #[test]
    fn what_a_terminal_obeys_is_taken_out() {
        for (given, left) in [
            ("\u{1b}[31mred\u{1b}[0m", "red"),
            ("\u{9b}2Jgone", "gone"),
            ("\u{1b}]0;title\u{7}after", "after"),
            ("\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{1b}\\", "link"),
            ("\u{1b}]0;never ends", "0;never ends"),
            ("\u{1b}cx", "x"),
            ("a\rb\u{8}\u{0}c\u{7f}", "abc"),
            ("\u{1b}[", ""),
            ("\u{1b}", ""),
            ("abc\u{202e}fed\u{2066}", "abcfed"),
            ("a\n\tb", "a\n\tb"),
            ("\u{1b}[3\u{e9}x", "\u{e9}x"),
        ] {
            assert_eq!(cleaned(given), left, "{given:?}");
        }
    }

    #[test]
    fn a_password_in_an_address_is_not_kept() {
        for (given, left) in [
            (
                "no postgres://game:s3c:r@t@db.example:5/x or redis://:pw@h",
                "no postgres://game:***@db.example:5/x or redis://:***@h",
            ),
            ("http://a.example/b:c@d", "http://a.example/b:c@d"),
            ("http://user@a.example", "http://user@a.example"),
            ("x:// y://", "x:// y://"),
        ] {
            assert_eq!(cleaned(given), left);
        }
    }

    #[test]
    fn a_long_text_is_cut_and_says_so() {
        let text = cleaned(&"\u{e9}".repeat(10_000));
        assert!(text.len() < LONGEST + 40);
        assert!(text.ends_with("\u{e9} … (cut short)"));
    }

    #[test]
    fn dates_are_the_calendars() {
        for (day, text) in [
            (0, "1970-01-01"),
            (-1, "1969-12-31"),
            (11_016, "2000-02-29"),
            (20_820, "2027-01-02"),
            (47_540, "2100-02-28"),
            (47_541, "2100-03-01"),
        ] {
            assert_eq!(day_text(day), text);
            assert_eq!(read_day(text), Some(day));
        }
        for wrong in ["2027-02-29", "2027-1-1", "2027-01", "+027-01-01", "x"] {
            assert_eq!(read_day(wrong), None, "{wrong}");
        }
    }
}
