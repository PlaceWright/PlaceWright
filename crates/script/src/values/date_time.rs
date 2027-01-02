//! `DateTime`: moments, the calendar, and dates as text.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_classdata::Record;
use placewright_core::Value;

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::library;
use crate::values::locales::{locale, Locale};
use crate::values::value_methods::Call;

const SECOND: i64 = 1000;
const DAY: i64 = 24 * 60 * 60 * SECOND;
/// The first and the last moment there is: the start of 1400 and the end of 9999.
const RANGE: std::ops::RangeInclusive<i64> = -17_987_443_200_000..=253_402_300_799_999;
/// The names a table of a moment's parts has, largest first.
const PARTS: [&str; 7] = [
    "Year",
    "Month",
    "Day",
    "Hour",
    "Minute",
    "Second",
    "Millisecond",
];

pub(crate) const METHODS: [&str; 5] = [
    "ToUniversalTime",
    "ToLocalTime",
    "ToIsoDate",
    "FormatUniversalTime",
    "FormatLocalTime",
];

/// The days from the start of 1970 to a date of the Gregorian calendar.
fn days_to(year: i64, month: i64, day: i64) -> i64 {
    // Counted in years from March, so that a leap day comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The year, month and day so many days from the start of 1970.
fn date_of(days: i64) -> [i64; 3] {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let from_march = (5 * of_year + 2) / 153;
    let day = of_year - (153 * from_march + 2) / 5 + 1;
    let month = (from_march + 2) % 12 + 1;
    let year = year + era * 400 + i64::from(month <= 2);
    [year, month, day]
}

fn days_in(year: i64, month: i64) -> i64 {
    let next = if month == 12 {
        days_to(year + 1, 1, 1)
    } else {
        days_to(year, month + 1, 1)
    };
    next - days_to(year, month, 1)
}

/// A moment's parts, in the order of [`PARTS`].
fn parts(moment: i64) -> [i64; 7] {
    let [year, month, day] = date_of(moment.div_euclid(DAY));
    let of_day = moment.rem_euclid(DAY);
    [
        year,
        month,
        day,
        of_day / 3_600_000,
        of_day / 60_000 % 60,
        of_day / SECOND % 60,
        of_day % SECOND,
    ]
}

/// The moment with those parts, or `None` for a date the calendar has not. A time of day
/// out of its range carries over.
fn moment([year, month, day, hour, minute, second, millisecond]: [i64; 7]) -> Option<i64> {
    let is_date = (1400..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=days_in(year, month)).contains(&day);
    if !is_date {
        return None;
    }
    let time = hour
        .checked_mul(3_600_000)?
        .checked_add(minute.checked_mul(60_000)?)?
        .checked_add(second.checked_mul(SECOND)?)?
        .checked_add(millisecond)?;
    let moment = (days_to(year, month, day) * DAY).checked_add(time)?;
    RANGE.contains(&moment).then_some(moment)
}

fn of(moment: i64) -> Value {
    Record::DateTime(moment).into()
}

/// A moment the engine counts from 1970.
pub(crate) fn of_ms(ms: u64) -> Value {
    of(i64::try_from(ms).unwrap_or(0))
}

/// How far local time is ahead of UTC at a moment, in milliseconds.
fn ahead(shared: &Shared, moment: i64) -> i64 {
    (shared.clock.local_offset(moment as f64 / 1000.0) * 1000.0).round() as i64
}

/// The moment at which local clocks show what UTC clocks show at `shown`.
fn from_local(shared: &Shared, shown: i64) -> i64 {
    // The offset is that of the moment itself, which a first guess is near enough to.
    let guess = shown - ahead(shared, shown);
    shown - ahead(shared, guess)
}

/// A date as ISO 8601 writes it, with its milliseconds if it has any.
fn to_iso(moment: i64) -> String {
    let [year, month, day, hour, minute, second, millisecond] = parts(moment);
    let fraction = if millisecond == 0 {
        String::new()
    } else {
        format!(".{millisecond:03}")
    };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{fraction}Z")
}

/// Reads fixed-width numbers and marks off the front of a text.
struct Iso<'a>(&'a str);

impl Iso<'_> {
    fn digits(&mut self, count: usize) -> Option<i64> {
        let (head, rest) = self.0.split_at_checked(count)?;
        if !head.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        self.0 = rest;
        head.parse().ok()
    }

    fn mark(&mut self, mark: &str) -> bool {
        let rest = self.0.strip_prefix(mark);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }
}

/// The moment an ISO 8601 text names, or `None` if it is not one.
fn from_iso(text: &str) -> Option<i64> {
    let mut rest = Iso(text.trim());
    let mut parts = [0; 7];
    parts[0] = rest.digits(4)?;
    let dashed = rest.mark("-");
    parts[1] = rest.digits(2)?;
    if dashed && !rest.mark("-") {
        return None;
    }
    parts[2] = rest.digits(2)?;
    let mut offset = 0;
    if !rest.0.is_empty() {
        if !(rest.mark("T") || rest.mark("t") || rest.mark(" ")) {
            return None;
        }
        parts[3] = rest.digits(2)?;
        let colons = rest.mark(":");
        parts[4] = rest.digits(2)?;
        if (colons && rest.mark(":")) || (!colons && !rest.0.is_empty()) {
            if let Some(second) = rest.digits(2) {
                parts[5] = second;
            } else if colons {
                return None;
            }
        }
        if rest.mark(".") || rest.mark(",") {
            let length = rest.0.bytes().take_while(u8::is_ascii_digit).count();
            let (fraction, after) = rest.0.split_at(length);
            let padded = format!("{fraction:0<3}");
            parts[6] = padded.get(..3)?.parse().ok()?;
            if length == 0 {
                return None;
            }
            rest.0 = after;
        }
        let ahead = rest.mark("+");
        if ahead || rest.mark("-") {
            let hours = rest.digits(2)?;
            rest.mark(":");
            let minutes = if rest.0.is_empty() {
                0
            } else {
                rest.digits(2)?
            };
            offset = (hours * 60 + minutes) * 60_000 * if ahead { 1 } else { -1 };
        } else if !(rest.mark("Z") || rest.mark("z")) && !rest.0.is_empty() {
            return None;
        }
    }
    let in_day = parts[3] <= 24 && parts[4] < 60 && parts[5] <= 60;
    if !rest.0.is_empty() || !in_day {
        return None;
    }
    let moment = moment(parts)? - offset;
    RANGE.contains(&moment).then_some(moment)
}

/// The composite tokens, in the order of a locale's `composites`.
const COMPOSITES: [&str; 10] = [
    "LT", "LTS", "L", "l", "LL", "ll", "LLL", "lll", "LLLL", "llll",
];
/// The elemental tokens.
const ELEMENTS: [&str; 26] = [
    "YYYY", "YY", "MMMM", "MMM", "MM", "M", "DDDD", "DDD", "DD", "D", "dddd", "ddd", "dd", "d",
    "HH", "H", "hh", "h", "mm", "m", "ss", "s", "SSS", "SS", "S", "A",
];

/// The longest token a text starts with.
fn token(text: &str) -> Option<&'static str> {
    let all = COMPOSITES.iter().chain(&ELEMENTS).chain(&["a"]);
    all.copied()
        .filter(|token| text.starts_with(token))
        .max_by_key(|token| token.len())
}

/// A moment, given by its parts, as a format asks for it. `own` is set for a locale's own
/// format, in which text in square brackets stands for itself.
fn format(at: &[i64; 7], format: &str, locale: &Locale, own: bool) -> String {
    let mut out = String::new();
    let mut rest = format;
    while let Some(next) = rest.chars().next() {
        if own && next == '[' {
            if let Some((text, after)) = rest[1..].split_once(']') {
                out.push_str(text);
                rest = after;
                continue;
            }
        }
        match token(rest) {
            Some(token) => {
                match COMPOSITES.iter().position(|composite| *composite == token) {
                    Some(index) => {
                        let format_of = locale.composites[index];
                        out.push_str(&self::format(at, format_of, locale, true));
                    }
                    None => out.push_str(&element(at, token, locale)),
                }
                rest = &rest[token.len()..];
            }
            None => {
                out.push(next);
                rest = &rest[next.len_utf8()..];
            }
        }
    }
    out
}

fn element(at: &[i64; 7], token: &str, locale: &Locale) -> String {
    let [year, month, day, hour, minute, second, millisecond] = *at;
    let (names, weekday) = (
        month as usize - 1,
        (days_to(year, month, day) + 4).rem_euclid(7) as usize,
    );
    let of_year = days_to(year, month, day) - days_to(year, 1, 1) + 1;
    let half = (hour + 11) % 12 + 1;
    match token {
        "YYYY" => format!("{year:04}"),
        "YY" => format!("{:02}", year % 100),
        "MMMM" => locale.months[names].to_owned(),
        "MMM" => locale.months_short[names].to_owned(),
        "MM" => format!("{month:02}"),
        "M" => month.to_string(),
        "DDDD" => format!("{of_year:03}"),
        "DDD" => of_year.to_string(),
        "DD" => format!("{day:02}"),
        "D" => day.to_string(),
        "dddd" => locale.days[weekday].to_owned(),
        "ddd" => locale.days_short[weekday].to_owned(),
        "dd" => locale.days_shortest[weekday].to_owned(),
        "d" => weekday.to_string(),
        "HH" => format!("{hour:02}"),
        "H" => hour.to_string(),
        "hh" => format!("{half:02}"),
        "h" => half.to_string(),
        "mm" => format!("{minute:02}"),
        "m" => minute.to_string(),
        "ss" => format!("{second:02}"),
        "s" => second.to_string(),
        "SSS" => format!("{millisecond:03}"),
        "SS" => format!("{:02}", millisecond / 10),
        "S" => (millisecond / 100).to_string(),
        "A" => (locale.part_of_day)(hour, minute, false).to_owned(),
        _ => (locale.part_of_day)(hour, minute, true).to_owned(),
    }
}

/// A field of a `DateTime`.
pub(crate) fn field(moment: i64, key: &str) -> Option<Value> {
    match key {
        "UnixTimestamp" => Some(Value::Number(moment.div_euclid(SECOND) as f64)),
        "UnixTimestampMillis" => Some(Value::Number(moment as f64)),
        _ => None,
    }
}

/// Calls a method of a `DateTime`.
pub(crate) fn call(lua: &Lua, shared: &Shared, call: &Call, at: i64) -> mlua::Result<LuaValue> {
    let shown = if call.name.contains("Local") {
        at + ahead(shared, at)
    } else {
        at
    };
    let text = match call.name {
        "ToUniversalTime" | "ToLocalTime" => {
            let table = lua.create_table()?;
            for (name, part) in PARTS.iter().zip(parts(shown)) {
                table.raw_set(*name, part as f64)?;
            }
            return Ok(LuaValue::Table(table));
        }
        "ToIsoDate" => to_iso(at),
        _ => {
            let (pattern, name) = (call.string(1)?, call.string(2)?);
            format(&parts(shown), &pattern, locale(&name), false)
        }
    };
    Ok(LuaValue::String(lua.create_string(text)?))
}

/// The moment a number of milliseconds names, if there is one.
fn checked(milliseconds: f64) -> mlua::Result<Value> {
    let whole = milliseconds.trunc() as i64;
    if milliseconds.is_nan() || !RANGE.contains(&whole) {
        return fail("The timestamp is out of the range of a DateTime");
    }
    Ok(of(whole))
}

/// The moment the arguments of `fromUniversalTime` name, each rounded down.
fn from_parts(args: &Args) -> mlua::Result<i64> {
    let mut given = [1970, 1, 1, 0, 0, 0, 0];
    for (index, part) in given.iter_mut().enumerate() {
        *part = args.number_or(index, *part as f64)?.floor() as i64;
    }
    match moment(given) {
        Some(moment) => Ok(moment),
        None => fail("Invalid date: the values do not name a day of the calendar"),
    }
}

/// Adds the constructors to the libraries.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, libraries: &Table) -> mlua::Result<()> {
    type Make = fn(&Shared, &Args) -> mlua::Result<Value>;
    let makers: [(&'static str, Make); 6] = [
        ("now", |shared, _| checked(shared.unix_time() * 1000.0)),
        ("fromUnixTimestamp", |_, args| {
            checked(args.number_or(0, 0.0)?.trunc() * 1000.0)
        }),
        ("fromUnixTimestampMillis", |_, args| {
            checked(args.number_or(0, 0.0)?)
        }),
        ("fromUniversalTime", |_, args| Ok(of(from_parts(args)?))),
        ("fromLocalTime", |shared, args| {
            Ok(of(from_local(shared, from_parts(args)?)))
        }),
        ("fromIsoDate", |_, args| {
            Ok(from_iso(&args.string(0)?).map_or(Value::Nil, of))
        }),
    ];
    let table = library(lua, Vec::new())?;
    for (name, make) in makers {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| s.to_lua(lua, &make(&s, &args)?))?;
        table.raw_set(name, function)?;
    }
    libraries.raw_set("DateTime", table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_goes_there_and_back() {
        assert_eq!(days_to(1970, 1, 1), 0);
        assert_eq!(days_to(2000, 3, 1), 11_017);
        assert_eq!(*RANGE.start(), days_to(1400, 1, 1) * DAY);
        assert_eq!(*RANGE.end(), days_to(10_000, 1, 1) * DAY - 1);
        for day in (-208_188..2_932_897).step_by(97) {
            let [year, month, of_month] = date_of(day);
            assert_eq!(days_to(year, month, of_month), day);
        }
        assert_eq!(days_in(2024, 2), 29);
        assert_eq!(days_in(1900, 2), 28);
        assert_eq!(days_in(2023, 12), 31);
    }

    #[test]
    fn iso_dates_are_read_and_written() {
        let at = from_iso("2020-01-02T10:30:45Z").unwrap();
        assert_eq!(to_iso(at), "2020-01-02T10:30:45Z");
        assert_eq!(from_iso("2020-01-02T12:30:45.250+02:00"), Some(at + 250));
        assert_eq!(from_iso("20200102T103045Z"), Some(at));
        assert_eq!(
            to_iso(from_iso("2020-01-02").unwrap()),
            "2020-01-02T00:00:00Z"
        );
        for wrong in [
            "",
            "soon",
            "2020-13-01T00:00:00Z",
            "2021-02-29",
            "2020-01-02T10:30:45Q",
            "2020-01-02T10:30:",
            "2020-01-0210:30",
            "2020-01-02T10:61:00Z",
        ] {
            assert_eq!(from_iso(wrong), None, "{wrong}");
        }
    }
}
