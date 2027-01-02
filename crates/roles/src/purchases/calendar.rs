//! Times as payment providers write them, and the months that subscriptions are paid for.

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The days from the start of 1970 to a day of the Gregorian calendar.
fn days_to(year: u64, month: u64, day: u64) -> Option<u64> {
    // Years are counted from March, so that the day that is not always there comes last.
    let (year, month) = match month > 2 {
        true => (year, month - 3),
        false => (year.checked_sub(1)?, month + 9),
    };
    let days = year * 365 + year / 4 - year / 100 + year / 400;
    (days + (153 * month + 2) / 5 + day).checked_sub(719_469)
}

/// The year, month and day that is so many days from the start of 1970.
fn day_of(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let of_month = day - (153 * month + 2) / 5 + 1;
    let (month, next) = match month < 10 {
        true => (month + 3, 0),
        false => (month - 9, 1),
    };
    (era * 400 + year + next, month, of_month)
}

fn days_in(year: u64, month: u64) -> u64 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The same time of day a month on, on the last day of a month that is too short.
pub fn month_after(ms: u64) -> u64 {
    let (year, month, day) = day_of(ms / DAY_MS);
    let (year, month) = match month {
        12 => (year + 1, 1),
        month => (year, month + 1),
    };
    let day = day.min(days_in(year, month));
    let days = days_to(year, month, day).unwrap_or(0);
    days * DAY_MS + ms % DAY_MS
}

/// Reads a time of RFC 3339, as `2027-02-28T10:00:00Z`, in milliseconds since 1970.
pub fn read_time(text: &str) -> Option<u64> {
    let (day, time) = text.split_once(['T', 't'])?;
    let whole = |text: &str| -> Option<u64> {
        let plain = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        plain.then(|| text.parse().ok())?
    };
    let mut parts = day.split('-').map(whole);
    let [year, month, day] = [parts.next()??, parts.next()??, parts.next()??];
    let is_day = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=days_in(year, month)).contains(&day);
    if parts.next().is_some() || !is_day {
        return None;
    }
    let (time, ahead) = {
        let at = time.find(['Z', 'z', '+', '-'])?;
        let (time, zone) = time.split_at(at);
        let (sign, zone) = zone.split_at(1);
        let minutes = match zone {
            "" => 0,
            zone => {
                let (hours, minutes) = zone.split_once(':')?;
                whole(hours)? * 60 + whole(minutes)?
            }
        };
        (time, if sign == "-" { -1 } else { 1 } * minutes as i64)
    };
    let mut parts = time.split(':');
    let (hour, minute, second) = (whole(parts.next()?)?, whole(parts.next()?)?, parts.next()?);
    let (second, part) = second.split_once('.').unwrap_or((second, "0"));
    let second = whole(second)?;
    if parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let part = whole(&format!("{:0<3}", part.get(..3).unwrap_or(part)))?;
    let minutes = (days_to(year, month, day)? * 1440 + hour * 60 + minute) as i64 - ahead;
    Some(u64::try_from(minutes).ok()? * 60_000 + second * 1000 + part)
}

/// Writes a time as [`read_time`] reads it, to the second.
pub fn write_time(ms: u64) -> String {
    let (year, month, day) = day_of(ms / DAY_MS);
    let second = ms % DAY_MS / 1000;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

/// The day a time is on, as a player reads it: `28 February 2027`.
pub fn day_in_words(ms: u64) -> String {
    let (year, month, day) = day_of(ms / DAY_MS);
    let month = MONTHS.get(month as usize - 1).copied().unwrap_or_default();
    format!("{day} {month} {year}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(text: &str) -> String {
        write_time(month_after(read_time(text).unwrap()))
    }

    #[test]
    fn times_are_read_as_they_are_written() {
        assert_eq!(read_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(read_time("2000-02-29T12:00:00Z"), Some(951_825_600_000));
        assert_eq!(
            read_time("2027-01-02T03:04:05.67Z"),
            Some(1_798_859_045_670)
        );
        assert_eq!(
            read_time("2027-01-02T05:04:05+02:00"),
            read_time("2027-01-02T03:04:05Z")
        );
        for days in (0..60_000).step_by(17) {
            let ms = days * DAY_MS + 3_723_000;
            assert_eq!(read_time(&write_time(ms)), Some(ms));
        }
        for wrong in [
            "",
            "2027-01-02",
            "2027-02-29T00:00:00Z",
            "2027-13-01T00:00:00Z",
            "2027-01-02T24:00:00Z",
            "2027-01-02T00:00:00",
            "2027-01-02T00:00:+1Z",
        ] {
            assert_eq!(read_time(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_month_ends_on_the_same_day_or_the_last() {
        assert_eq!(after("2027-01-02T03:04:05Z"), "2027-02-02T03:04:05Z");
        assert_eq!(after("2027-01-31T10:00:00Z"), "2027-02-28T10:00:00Z");
        assert_eq!(after("2028-01-31T10:00:00Z"), "2028-02-29T10:00:00Z");
        assert_eq!(after("2027-12-15T10:00:00Z"), "2028-01-15T10:00:00Z");
        let day = read_time("2027-02-28T10:00:00Z").unwrap();
        assert_eq!(day_in_words(day), "28 February 2027");
    }
}
