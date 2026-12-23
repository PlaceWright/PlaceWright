//! How a date is written in each language: the names of months and days and the order
//! of the parts. The formats of `en-us` and `zh-cn` are those the public documentation
//! of `DateTime` lists; the others are each language's usual way.

/// One language. Formats are in the tokens of [`super::date_time`], with text that is
/// not a token in square brackets.
pub(crate) struct Locale {
    /// The names it is asked for by, in lower case. The first two letters alone name the
    /// first locale that has them.
    codes: &'static [&'static str],
    pub(crate) months: [&'static str; 12],
    pub(crate) months_short: [&'static str; 12],
    /// From Sunday.
    pub(crate) days: [&'static str; 7],
    pub(crate) days_short: [&'static str; 7],
    pub(crate) days_shortest: [&'static str; 7],
    /// The part of the day at an hour and a minute; the flag asks for lower case.
    pub(crate) part_of_day: fn(i64, i64, bool) -> &'static str,
    /// What `LT`, `LTS`, `L`, `l`, `LL`, `ll`, `LLL`, `lll`, `LLLL` and `llll` stand for.
    pub(crate) composites: [&'static str; 10],
}

const ENGLISH_MONTHS: [&str; 12] = [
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
const ENGLISH_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const ENGLISH_DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const ENGLISH_DAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const ENGLISH_DAYS_SHORTEST: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
/// Chinese and Japanese write a month as its number.
const NUMBERED_MONTHS: [&str; 12] = [
    "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
];
const CHINESE_MONTHS: [&str; 12] = [
    "一月",
    "二月",
    "三月",
    "四月",
    "五月",
    "六月",
    "七月",
    "八月",
    "九月",
    "十月",
    "十一月",
    "十二月",
];
const CHINESE_DAYS: [&str; 7] = [
    "星期日",
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
];
const CHINESE_DAYS_SHORT: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
const CHINESE_DAYS_SHORTEST: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];

fn am_pm(hour: i64, _: i64, lower: bool) -> &'static str {
    match (hour < 12, lower) {
        (true, false) => "AM",
        (true, true) => "am",
        (false, false) => "PM",
        (false, true) => "pm",
    }
}

fn chinese(hour: i64, minute: i64, _: bool) -> &'static str {
    match hour * 100 + minute {
        ..600 => "凌晨",
        600..900 => "早上",
        900..1130 => "上午",
        1130..1230 => "中午",
        1230..1800 => "下午",
        _ => "晚上",
    }
}

fn japanese(hour: i64, _: i64, _: bool) -> &'static str {
    if hour < 12 {
        "午前"
    } else {
        "午後"
    }
}

fn korean(hour: i64, _: i64, _: bool) -> &'static str {
    if hour < 12 {
        "오전"
    } else {
        "오후"
    }
}

const LOCALES: [Locale; 12] = [
    Locale {
        codes: &["en-us", "en"],
        months: ENGLISH_MONTHS,
        months_short: ENGLISH_MONTHS_SHORT,
        days: ENGLISH_DAYS,
        days_short: ENGLISH_DAYS_SHORT,
        days_shortest: ENGLISH_DAYS_SHORTEST,
        part_of_day: am_pm,
        composites: [
            "h:mm A",
            "h:mm:ss A",
            "MM/DD/YYYY",
            "M/D/YYYY",
            "MMMM D, YYYY",
            "MMM D, YYYY",
            "MMMM D, YYYY h:mm A",
            "MMM D, YYYY h:mm A",
            "dddd, MMMM D, YYYY h:mm A",
            "ddd, MMM D, YYYY h:mm A",
        ],
    },
    Locale {
        codes: &["en-gb", "en-au", "en-nz", "en-ie"],
        months: ENGLISH_MONTHS,
        months_short: ENGLISH_MONTHS_SHORT,
        days: ENGLISH_DAYS,
        days_short: ENGLISH_DAYS_SHORT,
        days_shortest: ENGLISH_DAYS_SHORTEST,
        part_of_day: am_pm,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "DD/MM/YYYY",
            "D/M/YYYY",
            "D MMMM YYYY",
            "D MMM YYYY",
            "D MMMM YYYY HH:mm",
            "D MMM YYYY HH:mm",
            "dddd, D MMMM YYYY HH:mm",
            "ddd, D MMM YYYY HH:mm",
        ],
    },
    Locale {
        codes: &["zh-cn", "zh-hans", "zh-hans-cn", "zh-sg"],
        months: CHINESE_MONTHS,
        months_short: NUMBERED_MONTHS,
        days: CHINESE_DAYS,
        days_short: CHINESE_DAYS_SHORT,
        days_shortest: CHINESE_DAYS_SHORTEST,
        part_of_day: chinese,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "YYYY/MM/DD",
            "YYYY/M/D",
            "YYYY年M月D日",
            "YYYY年M月D日",
            "YYYY年M月D日Ah点mm分",
            "YYYY年M月D日 HH:mm",
            "YYYY年M月D日ddddAh点mm分",
            "YYYY年M月D日dddd HH:mm",
        ],
    },
    Locale {
        codes: &["zh-tw", "zh-hant", "zh-hant-tw", "zh-hk"],
        months: CHINESE_MONTHS,
        months_short: NUMBERED_MONTHS,
        days: CHINESE_DAYS,
        days_short: ["週日", "週一", "週二", "週三", "週四", "週五", "週六"],
        days_shortest: CHINESE_DAYS_SHORTEST,
        part_of_day: chinese,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "YYYY/MM/DD",
            "YYYY/M/D",
            "YYYY年M月D日",
            "YYYY年M月D日",
            "YYYY年M月D日 HH:mm",
            "YYYY年M月D日 HH:mm",
            "YYYY年M月D日 dddd HH:mm",
            "YYYY年M月D日 dddd HH:mm",
        ],
    },
    Locale {
        codes: &["fr-fr"],
        months: [
            "janvier",
            "février",
            "mars",
            "avril",
            "mai",
            "juin",
            "juillet",
            "août",
            "septembre",
            "octobre",
            "novembre",
            "décembre",
        ],
        months_short: [
            "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
            "nov.", "déc.",
        ],
        days: [
            "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
        ],
        days_short: ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
        days_shortest: ["di", "lu", "ma", "me", "je", "ve", "sa"],
        part_of_day: am_pm,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "DD/MM/YYYY",
            "D/M/YYYY",
            "D MMMM YYYY",
            "D MMM YYYY",
            "D MMMM YYYY HH:mm",
            "D MMM YYYY HH:mm",
            "dddd D MMMM YYYY HH:mm",
            "ddd D MMM YYYY HH:mm",
        ],
    },
    Locale {
        codes: &["de-de"],
        months: [
            "Januar",
            "Februar",
            "März",
            "April",
            "Mai",
            "Juni",
            "Juli",
            "August",
            "September",
            "Oktober",
            "November",
            "Dezember",
        ],
        months_short: [
            "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.",
            "Dez.",
        ],
        days: [
            "Sonntag",
            "Montag",
            "Dienstag",
            "Mittwoch",
            "Donnerstag",
            "Freitag",
            "Samstag",
        ],
        days_short: ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."],
        days_shortest: ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
        part_of_day: am_pm,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "DD.MM.YYYY",
            "D.M.YYYY",
            "D. MMMM YYYY",
            "D. MMM YYYY",
            "D. MMMM YYYY HH:mm",
            "D. MMM YYYY HH:mm",
            "dddd, D. MMMM YYYY HH:mm",
            "ddd, D. MMM YYYY HH:mm",
        ],
    },
    Locale {
        codes: &["es-es"],
        months: [
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre",
        ],
        months_short: [
            "ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sep.", "oct.", "nov.",
            "dic.",
        ],
        days: [
            "domingo",
            "lunes",
            "martes",
            "miércoles",
            "jueves",
            "viernes",
            "sábado",
        ],
        days_short: ["dom.", "lun.", "mar.", "mié.", "jue.", "vie.", "sáb."],
        days_shortest: ["do", "lu", "ma", "mi", "ju", "vi", "sá"],
        part_of_day: am_pm,
        composites: [
            "H:mm",
            "H:mm:ss",
            "DD/MM/YYYY",
            "D/M/YYYY",
            "D [de] MMMM [de] YYYY",
            "D [de] MMM [de] YYYY",
            "D [de] MMMM [de] YYYY H:mm",
            "D [de] MMM [de] YYYY H:mm",
            "dddd, D [de] MMMM [de] YYYY H:mm",
            "ddd, D [de] MMM [de] YYYY H:mm",
        ],
    },
    Locale {
        codes: &["pt-br"],
        months: [
            "janeiro",
            "fevereiro",
            "março",
            "abril",
            "maio",
            "junho",
            "julho",
            "agosto",
            "setembro",
            "outubro",
            "novembro",
            "dezembro",
        ],
        months_short: [
            "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
        ],
        days: [
            "domingo",
            "segunda-feira",
            "terça-feira",
            "quarta-feira",
            "quinta-feira",
            "sexta-feira",
            "sábado",
        ],
        days_short: ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"],
        days_shortest: ["do", "2ª", "3ª", "4ª", "5ª", "6ª", "sá"],
        part_of_day: am_pm,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "DD/MM/YYYY",
            "D/M/YYYY",
            "D [de] MMMM [de] YYYY",
            "D [de] MMM [de] YYYY",
            "D [de] MMMM [de] YYYY HH:mm",
            "D [de] MMM [de] YYYY HH:mm",
            "dddd, D [de] MMMM [de] YYYY HH:mm",
            "ddd, D [de] MMM [de] YYYY HH:mm",
        ],
    },
    Locale {
        codes: &["it-it"],
        months: [
            "gennaio",
            "febbraio",
            "marzo",
            "aprile",
            "maggio",
            "giugno",
            "luglio",
            "agosto",
            "settembre",
            "ottobre",
            "novembre",
            "dicembre",
        ],
        months_short: [
            "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
        ],
        days: [
            "domenica",
            "lunedì",
            "martedì",
            "mercoledì",
            "giovedì",
            "venerdì",
            "sabato",
        ],
        days_short: ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
        days_shortest: ["do", "lu", "ma", "me", "gi", "ve", "sa"],
        part_of_day: am_pm,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "DD/MM/YYYY",
            "D/M/YYYY",
            "D MMMM YYYY",
            "D MMM YYYY",
            "D MMMM YYYY HH:mm",
            "D MMM YYYY HH:mm",
            "dddd D MMMM YYYY HH:mm",
            "ddd D MMM YYYY HH:mm",
        ],
    },
    Locale {
        codes: &["ja-jp"],
        months: NUMBERED_MONTHS,
        months_short: NUMBERED_MONTHS,
        days: [
            "日曜日",
            "月曜日",
            "火曜日",
            "水曜日",
            "木曜日",
            "金曜日",
            "土曜日",
        ],
        days_short: ["日", "月", "火", "水", "木", "金", "土"],
        days_shortest: ["日", "月", "火", "水", "木", "金", "土"],
        part_of_day: japanese,
        composites: [
            "HH:mm",
            "HH:mm:ss",
            "YYYY/MM/DD",
            "YYYY/M/D",
            "YYYY年M月D日",
            "YYYY年M月D日",
            "YYYY年M月D日 HH:mm",
            "YYYY年M月D日 HH:mm",
            "YYYY年M月D日 dddd HH:mm",
            "YYYY年M月D日(ddd) HH:mm",
        ],
    },
    Locale {
        codes: &["ko-kr"],
        months: [
            "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
        ],
        months_short: [
            "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
        ],
        days: [
            "일요일",
            "월요일",
            "화요일",
            "수요일",
            "목요일",
            "금요일",
            "토요일",
        ],
        days_short: ["일", "월", "화", "수", "목", "금", "토"],
        days_shortest: ["일", "월", "화", "수", "목", "금", "토"],
        part_of_day: korean,
        composites: [
            "A h:mm",
            "A h:mm:ss",
            "YYYY.MM.DD.",
            "YYYY.M.D.",
            "YYYY년 MMMM D일",
            "YYYY년 MMM D일",
            "YYYY년 MMMM D일 A h:mm",
            "YYYY년 MMM D일 A h:mm",
            "YYYY년 MMMM D일 dddd A h:mm",
            "YYYY년 MMM D일 ddd A h:mm",
        ],
    },
    Locale {
        codes: &["ru-ru"],
        months: [
            "января",
            "февраля",
            "марта",
            "апреля",
            "мая",
            "июня",
            "июля",
            "августа",
            "сентября",
            "октября",
            "ноября",
            "декабря",
        ],
        months_short: [
            "янв.",
            "февр.",
            "мар.",
            "апр.",
            "мая",
            "июня",
            "июля",
            "авг.",
            "сент.",
            "окт.",
            "нояб.",
            "дек.",
        ],
        days: [
            "воскресенье",
            "понедельник",
            "вторник",
            "среда",
            "четверг",
            "пятница",
            "суббота",
        ],
        days_short: ["вс", "пн", "вт", "ср", "чт", "пт", "сб"],
        days_shortest: ["вс", "пн", "вт", "ср", "чт", "пт", "сб"],
        part_of_day: am_pm,
        composites: [
            "H:mm",
            "H:mm:ss",
            "DD.MM.YYYY",
            "D.M.YYYY",
            "D MMMM YYYY г.",
            "D MMM YYYY г.",
            "D MMMM YYYY г., H:mm",
            "D MMM YYYY г., H:mm",
            "dddd, D MMMM YYYY г., H:mm",
            "ddd, D MMM YYYY г., H:mm",
        ],
    },
];

/// The way of writing a date a locale's name asks for: the locale of that name, else the
/// first of its language, else `en-us`.
pub(crate) fn locale(name: &str) -> &'static Locale {
    let name = name.to_ascii_lowercase().replace('_', "-");
    let language = name.split('-').next().unwrap_or_default();
    let exact = LOCALES.iter().find(|l| l.codes.contains(&name.as_str()));
    let alike = || {
        LOCALES
            .iter()
            .find(|l| l.codes[0].split('-').next() == Some(language))
    };
    exact.or_else(alike).unwrap_or(&LOCALES[0])
}
