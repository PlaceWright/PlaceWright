//! Texts with parameters in them, such as `{1:int} jewels`: how one is read, filled in,
//! and recognised in a text that was filled in already.

/// The longest text, in bytes, and the most pieces that are looked through for what
/// filled the parameters.
const MOST_READ: usize = 4096;
const MOST_PIECES: usize = 200;

/// How a parameter is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// None is named: as it is, and a number as [`Kind::Fixed`].
    Plain,
    Int,
    Fixed,
    Num,
    Hex,
    HexUpper,
    Translate,
    DateTime,
    Iso8601,
    ShortTime,
    ShortDate,
    ShortDateTime,
}

const KINDS: [(&str, Kind); 11] = [
    ("int", Kind::Int),
    ("fixed", Kind::Fixed),
    ("num", Kind::Num),
    ("hex", Kind::Hex),
    ("HEX", Kind::HexUpper),
    ("translate", Kind::Translate),
    ("datetime", Kind::DateTime),
    ("iso8601", Kind::Iso8601),
    ("shorttime", Kind::ShortTime),
    ("shortdate", Kind::ShortDate),
    ("shortdatetime", Kind::ShortDateTime),
];

impl Kind {
    fn name(self) -> &'static str {
        let named = KINDS.iter().find(|(_, kind)| *kind == self);
        named.map_or("", |(name, _)| *name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Parameter { name: String, kind: Kind },
}

/// A text with its parameters found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Pattern(Vec<Piece>);

/// What fills a parameter.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Filling {
    Number(f64),
    /// Anything else, as it is shown.
    Text(String),
    /// What was found in a filled-in text, whose numbers are written as English does.
    Found(String),
}

/// What fills the parameters of a text.
pub(super) enum Given {
    Nothing,
    NotTable,
    List(Vec<Filling>),
    Named(Vec<(String, Filling)>),
}

/// The language a text is filled in for, and what the kinds need besides.
pub(super) struct Way<'a> {
    pub locale: &'a str,
    /// Seconds the machine is ahead of UTC at a moment.
    pub offset: &'a dyn Fn(f64) -> f64,
    /// The translation of a parameter that is to be translated.
    pub translate: &'a dyn Fn(&str) -> Option<String>,
}

impl Pattern {
    pub(super) fn read(text: &str) -> Result<Pattern, String> {
        let mut pieces = Vec::new();
        let mut plain = String::new();
        let mut rest = text.chars().peekable();
        while let Some(c) = rest.next() {
            match c {
                '{' | '}' if rest.peek() == Some(&c) => {
                    rest.next();
                    plain.push(c);
                }
                '{' => {
                    let mut token = String::new();
                    loop {
                        match rest.next() {
                            Some('}') => break,
                            Some(c) => token.push(c),
                            None => {
                                return Err(
                                    "Incomplete parameter token at end of string.".to_owned()
                                )
                            }
                        }
                    }
                    if !plain.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut plain)));
                    }
                    let (name, kind) = match token.split_once(':') {
                        None => (token.as_str(), Kind::Plain),
                        Some((name, wanted)) => {
                            let known = KINDS.iter().find(|(kind, _)| *kind == wanted);
                            let Some((_, kind)) = known else {
                                return Err(format!("Unknown format specifier \"{wanted}\""));
                            };
                            (name, *kind)
                        }
                    };
                    let name = name.to_owned();
                    pieces.push(Piece::Parameter { name, kind });
                }
                c => plain.push(c),
            }
        }
        if !plain.is_empty() {
            pieces.push(Piece::Text(plain));
        }
        Ok(Pattern(pieces))
    }

    /// The whole text, if it has no parameters.
    pub(super) fn plain(&self) -> Option<&str> {
        match self.0.as_slice() {
            [] => Some(""),
            [Piece::Text(text)] => Some(text),
            _ => None,
        }
    }

    pub(super) fn fill(&self, given: &Given, way: &Way) -> Result<String, String> {
        let mut out = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Parameter { name, kind } => {
                    out.push_str(&written(find(given, name)?, *kind, way)?);
                }
            }
        }
        Ok(out)
    }

    /// What fills the parameters of this text in `text`, or `None` if it is another.
    pub(super) fn matches(&self, text: &str) -> Option<Given> {
        // Past this, looking takes longer than any label is worth.
        if text.len() > MOST_READ || self.0.len() > MOST_PIECES {
            return None;
        }
        let mut found = Vec::new();
        let mut failed = std::collections::HashSet::new();
        self.follows(0, text, 0, &mut found, &mut failed)
            .then_some(Given::Named(found))
    }

    /// Whether the pieces from `piece` on are what `text` is from `at` on. Each
    /// parameter takes as much as it may.
    fn follows(
        &self,
        piece: usize,
        text: &str,
        at: usize,
        found: &mut Vec<(String, Filling)>,
        failed: &mut std::collections::HashSet<(usize, usize)>,
    ) -> bool {
        let rest = text.get(at..).unwrap_or("");
        let Some(next) = self.0.get(piece) else {
            return rest.is_empty();
        };
        if failed.contains(&(piece, at)) {
            return false;
        }
        let is = match next {
            Piece::Text(own) => {
                rest.starts_with(own.as_str())
                    && self.follows(piece + 1, text, at + own.len(), found, failed)
            }
            Piece::Parameter { name, kind } => {
                let ends = rest.char_indices().map(|(end, _)| end);
                let ends: Vec<usize> = ends.chain([rest.len()]).collect();
                ends.into_iter().rev().any(|end| {
                    let part = &rest[..end];
                    if !may_be(part, *kind) {
                        return false;
                    }
                    let held = found.len();
                    found.push((name.clone(), Filling::Found(part.to_owned())));
                    let is = self.follows(piece + 1, text, at + end, found, failed);
                    if !is {
                        found.truncate(held);
                    }
                    is
                })
            }
        };
        if !is {
            failed.insert((piece, at));
        }
        is
    }
}

fn find<'a>(given: &'a Given, name: &str) -> Result<&'a Filling, String> {
    let index = name.parse::<usize>().ok();
    match given {
        Given::Nothing => Err("Found parameter token, but had no parameters".to_owned()),
        Given::NotTable => Err("Found parameter token but parameters was not a table".to_owned()),
        Given::List(all) => {
            // A name is no index, and is looked for as the one before the first.
            let index = index.unwrap_or(0);
            let one = index.checked_sub(1).and_then(|at| all.get(at));
            let most = all.len();
            one.ok_or_else(|| format!("Parameter index \"{index}\" was out of range [1-{most}]"))
        }
        Given::Named(all) => {
            let one = all.iter().find(|(own, _)| own == name);
            match (one, index) {
                (Some((_, one)), _) => Ok(one),
                (None, Some(_)) => {
                    Err("Expected array table, but table contained named arguments.".to_owned())
                }
                (None, None) => Err(format!("Parameter name \"{name}\" not found in table")),
            }
        }
    }
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Whether a part of a filled-in text may be a parameter of a kind.
fn may_be(part: &str, kind: Kind) -> bool {
    let unsigned = part.strip_prefix('-').unwrap_or(part);
    match kind {
        Kind::Int => is_digits(unsigned),
        Kind::Fixed => unsigned
            .split_once('.')
            .is_some_and(|(whole, part)| is_digits(whole) && is_digits(part)),
        Kind::Num => {
            let (whole, part) = unsigned.split_once('.').unwrap_or((unsigned, "0"));
            let mut groups = whole.split(',');
            let first = groups.next().unwrap_or("");
            is_digits(part)
                && is_digits(first)
                && first.len() <= 3
                && groups.all(|group| is_digits(group) && group.len() == 3)
        }
        Kind::Hex => {
            let is = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
            !part.is_empty() && part.bytes().all(is)
        }
        Kind::HexUpper => {
            let is = |b: u8| b.is_ascii_digit() || (b'A'..=b'F').contains(&b);
            !part.is_empty() && part.bytes().all(is)
        }
        _ => true,
    }
}

fn written(filling: &Filling, kind: Kind, way: &Way) -> Result<String, String> {
    let number = match filling {
        Filling::Found(text) => {
            return Ok(match kind {
                Kind::Fixed | Kind::Num => localized(text, way.locale),
                Kind::Translate => (way.translate)(text).unwrap_or_else(|| text.clone()),
                _ => text.clone(),
            })
        }
        Filling::Text(text) => match kind {
            Kind::Plain => return Ok(text.clone()),
            Kind::Translate => {
                return Ok((way.translate)(text).unwrap_or_else(|| text.clone()));
            }
            _ => {
                let name = kind.name();
                return Err(format!(
                    "Format type {name} requires numerical parameter.\n"
                ));
            }
        },
        Filling::Number(number) => *number,
    };
    let local = || Moment::at(number + (way.offset)(number));
    Ok(match kind {
        Kind::Int => {
            // Half away from nought, with no nought below nought.
            let whole = number.round();
            format!("{:.0}", if whole == 0.0 { 0.0 } else { whole })
        }
        Kind::Plain | Kind::Fixed | Kind::Translate => format!("{number:.2}"),
        Kind::Num => localized(&grouped(number), way.locale),
        Kind::Hex | Kind::HexUpper => {
            if !(-9.223_372_036_854_775e18..1.844_674_407_370_955e19).contains(&number) {
                return Err(format!(
                    "Number out of range for hex/HEX format ({number:.6})\n"
                ));
            }
            let bits = match number < 0.0 {
                true => (number as i64).cast_unsigned(),
                false => number as u64,
            };
            match kind {
                Kind::Hex => format!("{bits:x}"),
                _ => format!("{bits:X}"),
            }
        }
        Kind::DateTime => {
            let m = Moment::at(number);
            format!(
                "{} {:02}:{:02}:{:02}",
                m.date("-"),
                m.hour,
                m.minute,
                m.second
            )
        }
        Kind::Iso8601 => {
            let m = Moment::at(number);
            format!(
                "{}T{:02}:{:02}:{:02}Z",
                m.date("-"),
                m.hour,
                m.minute,
                m.second
            )
        }
        Kind::ShortTime => local().short_time(way.locale),
        Kind::ShortDate => local().short_date(way.locale),
        Kind::ShortDateTime => {
            let m = local();
            format!("{} {}", m.short_date(way.locale), m.short_time(way.locale))
        }
    })
}

/// A number with two places and commas between its thousands.
fn grouped(number: f64) -> String {
    let text = format!("{:.2}", number.abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, "00"));
    let mut out = String::new();
    if number < 0.0 {
        out.push('-');
    }
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    format!("{out}.{part}")
}

/// A number written as English does, with the marks another language has.
fn localized(text: &str, locale: &str) -> String {
    let (thousands, point) = match locale {
        "es" | "es-es" | "pt" | "pt-br" => ('.', ','),
        "pt-pt" => ('\u{a0}', ','),
        _ => match language(locale) {
            "de" | "it" => ('.', ','),
            "fr" | "ru" => ('\u{a0}', ','),
            _ => (',', '.'),
        },
    };
    let mark = |c| match c {
        ',' => thousands,
        '.' => point,
        c => c,
    };
    text.chars().map(mark).collect()
}

/// The first part of a locale's id: `es` of `es-mx`.
pub(super) fn language(locale: &str) -> &str {
    locale.split('-').next().unwrap_or(locale)
}

/// A moment by its parts.
struct Moment {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

impl Moment {
    /// `seconds` after the start of 1970.
    fn at(seconds: f64) -> Moment {
        // As far as a year of four digits goes, either way.
        let seconds = seconds.clamp(-6.2e10, 2.5e11).floor() as i64;
        let days = seconds.div_euclid(86_400);
        let within = seconds.rem_euclid(86_400);
        // Years counted from March, so that a leap day is the last of its year.
        let shifted = days + 719_468;
        let era = shifted.div_euclid(146_097);
        let of_era = shifted.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        Moment {
            year: year + era * 400 + i64::from(month <= 2),
            month,
            day,
            hour: within / 3600,
            minute: within / 60 % 60,
            second: within % 60,
        }
    }

    fn date(&self, mark: &str) -> String {
        format!(
            "{:04}{mark}{:02}{mark}{:02}",
            self.year, self.month, self.day
        )
    }

    fn short_date(&self, locale: &str) -> String {
        let backwards = |mark: &str| {
            let (year, month, day) = (self.year, self.month, self.day);
            format!("{day:02}{mark}{month:02}{mark}{year:04}")
        };
        match (locale, language(locale)) {
            ("en" | "en-us", _) => {
                format!("{:02}/{:02}/{:04}", self.month, self.day, self.year)
            }
            ("fr-ca", _) => self.date("-"),
            (_, "en" | "es" | "fr" | "it" | "pt" | "ar") => backwards("/"),
            (_, "de" | "ru") => backwards("."),
            (_, "ja" | "zh") => self.date("/"),
            _ => self.date("-"),
        }
    }

    fn short_time(&self, locale: &str) -> String {
        let (hour, minute) = (self.hour, self.minute);
        let half = if hour < 12 { "AM" } else { "PM" };
        match (locale, language(locale)) {
            ("en" | "en-us" | "es-mx", _) => {
                format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
            }
            (_, "ar") => format!("{hour:02}:{minute:02} {half}"),
            _ => format!("{hour:02}:{minute:02}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(locale: &str) -> Way<'_> {
        Way {
            locale,
            offset: &|_| 0.0,
            translate: &|text| (text == "one").then(|| "uno".to_owned()),
        }
    }

    fn filled(text: &str, given: Filling, locale: &str) -> Result<String, String> {
        Pattern::read(text)?.fill(&Given::List(vec![given]), &way(locale))
    }

    #[test]
    fn a_number_is_written_as_studio_writes_it() {
        let all = "{1}|{1:int}|{1:fixed}|{1:num}|{1:hex}|{1:HEX}";
        for (n, es) in [
            (5.0, "5.00|5|5.00|5,00|5|5"),
            (5.5, "5.50|6|5.50|5,50|5|5"),
            (99.8, "99.80|100|99.80|99,80|63|63"),
            (
                -99.5,
                "-99.50|-100|-99.50|-99,50|ffffffffffffff9d|FFFFFFFFFFFFFF9D",
            ),
            (0.001, "0.00|0|0.00|0,00|0|0"),
            (
                1e10,
                "10000000000.00|10000000000|10000000000.00|10.000.000.000,00|2540be400|2540BE400",
            ),
        ] {
            assert_eq!(filled(all, Filling::Number(n), "es").unwrap(), es);
        }
        let n = Filling::Number(-1_234_567.891);
        for (locale, text) in [
            ("en-us", "-1,234,567.89"),
            ("es-mx", "-1,234,567.89"),
            ("de-de", "-1.234.567,89"),
            ("pt-br", "-1.234.567,89"),
            ("pt-pt", "-1\u{a0}234\u{a0}567,89"),
            ("fr-ca", "-1\u{a0}234\u{a0}567,89"),
            ("ja", "-1,234,567.89"),
        ] {
            assert_eq!(
                filled("{1:num}", n.clone(), locale).unwrap(),
                text,
                "{locale}"
            );
        }
        let refused = filled("{1:hex}", Filling::Number(1e20), "en");
        let why = "Number out of range for hex/HEX format (100000000000000000000.000000)\n";
        assert_eq!(refused.unwrap_err(), why);
    }

    #[test]
    fn a_moment_is_written_as_studio_writes_it() {
        let all = "{1:shorttime}|{1:shortdatetime}|{1:shortdate}|{1:datetime}|{1:iso8601}";
        let at = Filling::Number(1_507_824_158.0);
        for (locale, text) in [
            ("en-us", "4:02 PM|10/12/2017 4:02 PM|10/12/2017"),
            ("en-gb", "16:02|12/10/2017 16:02|12/10/2017"),
            ("es-mx", "4:02 PM|12/10/2017 4:02 PM|12/10/2017"),
            ("fr-ca", "16:02|2017-10-12 16:02|2017-10-12"),
            ("de", "16:02|12.10.2017 16:02|12.10.2017"),
            ("zh-cn", "16:02|2017/10/12 16:02|2017/10/12"),
            ("ar", "16:02 PM|12/10/2017 16:02 PM|12/10/2017"),
            ("ko", "16:02|2017-10-12 16:02|2017-10-12"),
        ] {
            let text = format!("{text}|2017-10-12 16:02:38|2017-10-12T16:02:38Z");
            assert_eq!(filled(all, at.clone(), locale).unwrap(), text, "{locale}");
        }
        let start = filled("{1:datetime}", Filling::Number(-1.0), "en").unwrap();
        assert_eq!(start, "1969-12-31 23:59:59");
        let leap = filled(
            "{1:datetime} {1:shorttime}",
            Filling::Number(951_782_400.0),
            "en-us",
        );
        assert_eq!(leap.unwrap(), "2000-02-29 00:00:00 12:00 AM");
    }

    #[test]
    fn what_is_wrong_is_said_as_studio_says_it() {
        for (text, why) in [
            ("a {1", "Incomplete parameter token at end of string."),
            ("{1:zzz}", "Unknown format specifier \"zzz\""),
        ] {
            assert_eq!(Pattern::read(text).unwrap_err(), why);
        }
        let fill = |text: &str, given: Given| {
            let pattern = Pattern::read(text).unwrap();
            pattern.fill(&given, &way("en")).unwrap_err()
        };
        let one = || Filling::Text("x".to_owned());
        let named = || Given::Named(vec![("A".to_owned(), one())]);
        for (text, given, why) in [
            (
                "{1}",
                Given::Nothing,
                "Found parameter token, but had no parameters",
            ),
            (
                "{1}",
                Given::NotTable,
                "Found parameter token but parameters was not a table",
            ),
            (
                "{2}",
                Given::List(vec![one()]),
                "Parameter index \"2\" was out of range [1-1]",
            ),
            (
                "{N}",
                Given::List(vec![one(), one()]),
                "Parameter index \"0\" was out of range [1-2]",
            ),
            ("{N}", named(), "Parameter name \"N\" not found in table"),
            (
                "{1}",
                named(),
                "Expected array table, but table contained named arguments.",
            ),
            (
                "{A:int}",
                named(),
                "Format type int requires numerical parameter.\n",
            ),
        ] {
            assert_eq!(fill(text, given), why);
        }
        let braces = Pattern::read("{{1}} {1}").unwrap();
        let given = Given::List(vec![one()]);
        assert_eq!(braces.fill(&given, &way("en")).unwrap(), "{1} x");
        assert_eq!(Pattern::read("{{}}").unwrap().plain(), Some("{}"));
    }

    #[test]
    fn a_filled_in_text_is_recognised_and_written_again() {
        let es = |source: &str, to: &str, text: &str| {
            let given = Pattern::read(source).unwrap().matches(text)?;
            Some(Pattern::read(to).unwrap().fill(&given, &way("es")).unwrap())
        };
        for (kind, text, to) in [
            ("int", "5", Some("5")),
            ("int", "-5", Some("-5")),
            ("int", "5.5", None),
            ("int", "+5", None),
            ("int", "", None),
            ("fixed", "5", None),
            ("fixed", "5.5", Some("5,5")),
            ("fixed", "5.555", Some("5,555")),
            ("fixed", "1,234.50", None),
            ("num", "5", Some("5")),
            ("num", "1,234.50", Some("1.234,50")),
            ("num", "1234.50", None),
            ("hex", "ff", Some("ff")),
            ("hex", "FF", None),
            ("HEX", "FF", Some("FF")),
            ("translate", "one", Some("uno")),
            ("translate", "two", Some("two")),
            ("shortdate", "10/10/2017", Some("10/10/2017")),
        ] {
            let source = format!("A {{1:{kind}}} b");
            let to = to.map(|to| format!("Z{to}"));
            let found = es(&source, &format!("Z{{1:{kind}}}"), &format!("A {text} b"));
            assert_eq!(found, to, "{kind} {text}");
        }
        assert_eq!(
            es("{1} and {2}", "{2}/{1}", "q and r"),
            Some("r/q".to_owned())
        );
        assert_eq!(es("S {1}", "D{1}", "S "), Some("D".to_owned()));
        assert_eq!(es("{a}{b}{c}{d}{e}x", "", &"y".repeat(400)), None);
    }
}
