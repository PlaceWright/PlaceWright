//! What a `LocalizationTable` holds: its entries, how one is found, and which of its
//! translations is a locale's. It is kept in the table's `Contents` property, as JSON,
//! which is how a place file has it and how it crosses to clients.

use std::collections::{BTreeMap, HashMap};

use mlua::{Lua, Table as LuaTable, Value as LuaValue};

use super::format::{language, Given, Pattern};
use crate::values::json;

/// One text and its translations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Entry {
    pub key: String,
    pub source: String,
    pub context: String,
    pub example: String,
    /// By locale, in lower case.
    pub values: BTreeMap<String, String>,
}

/// The fields of an entry: as a script has them, and as `Contents` does.
const FIELDS: [(&str, &str); 4] = [
    ("Key", "key"),
    ("Context", "context"),
    ("Example", "examples"),
    ("Source", "source"),
];

impl Entry {
    fn field(&mut self, name: &str) -> &mut String {
        match name {
            "Key" => &mut self.key,
            "Context" => &mut self.context,
            "Example" => &mut self.example,
            _ => &mut self.source,
        }
    }

    /// Whether the key, the source and the context name this entry. A key does alone.
    fn is(&self, key: &str, source: &str, context: &str) -> bool {
        match key {
            "" => self.key.is_empty() && self.source == source && self.context == context,
            key => self.key == key,
        }
    }

    /// The translation for a locale: its own, or that of the nearest in the same
    /// language, or the source if that is the source's language.
    fn value(&self, locale: &str, source_locale: &str) -> Option<&str> {
        if let Some(own) = self.values.get(locale) {
            return Some(own);
        }
        let near = nearest(
            locale,
            |id| self.values.contains_key(id),
            || self.values.keys().map(String::as_str),
        );
        if let Some(near) = near {
            return self.values.get(&near).map(String::as_str);
        }
        let ours = locale == source_locale || language(locale) == language(source_locale);
        (ours && language(locale) != "zh" && !self.source.is_empty()).then_some(&self.source)
    }
}

/// The locale of the same language that stands in for one: the language alone, then its
/// own country, then the first there is. Chinese goes by its script.
fn nearest<'a, I: Iterator<Item = &'a str>>(
    locale: &str,
    has: impl Fn(&str) -> bool,
    all: impl Fn() -> I,
) -> Option<String> {
    const SIMPLE: [&str; 5] = ["zh-cn", "zh-hans", "zh-hans-cn", "zh-sg", "zh-hans-sg"];
    const TRADITIONAL: [&str; 5] = ["zh-tw", "zh-hant", "zh-hant-tw", "zh-hk", "zh-hant-hk"];
    let own = language(locale);
    if own == "zh" {
        let scripts = [&SIMPLE, &TRADITIONAL];
        let script = scripts.into_iter().find(|ids| ids.contains(&locale))?;
        return script.iter().find(|id| has(id)).map(|id| (*id).to_owned());
    }
    let homely = format!("{own}-{own}");
    if let Some(id) = [own, &homely].into_iter().find(|id| has(id)) {
        return Some(id.to_owned());
    }
    let mut all = all();
    all.find(|id| language(id) == own).map(str::to_owned)
}

/// A locale's id as the tables keep it.
pub(super) fn canonical(locale: &str) -> String {
    locale.to_ascii_lowercase().replace('_', "-")
}

/// The entries of a table, and where to look for a text.
#[derive(Default)]
pub(super) struct Entries {
    pub all: Vec<Entry>,
    /// The entries whose source is a text with no parameters, by it.
    plain: HashMap<String, Vec<usize>>,
    /// Those whose source has parameters.
    patterns: Vec<(Pattern, usize)>,
    by_key: HashMap<String, usize>,
}

/// An entry that was found, and how near its context is.
pub(super) struct Found<'a> {
    pub text: &'a str,
    /// What fills its parameters, if its source has any.
    pub given: Option<Given>,
    nearness: (usize, bool, usize),
}

impl Entries {
    pub(super) fn new(all: Vec<Entry>) -> Entries {
        let mut entries = Entries {
            all,
            ..Entries::default()
        };
        for (at, entry) in entries.all.iter().enumerate() {
            if !entry.key.is_empty() {
                entries.by_key.insert(entry.key.clone(), at);
            }
            if entry.source.is_empty() {
                continue;
            }
            // One that does not read was refused when it was set, or is a file's.
            let Ok(pattern) = Pattern::read(&entry.source) else {
                continue;
            };
            match pattern.plain() {
                Some(text) => entries.plain.entry(text.to_owned()).or_default().push(at),
                None => entries.patterns.push((pattern, at)),
            }
        }
        entries
    }

    /// Reads `Contents`. `None` if it is not JSON.
    pub(super) fn parse(lua: &Lua, text: &str) -> mlua::Result<Option<Vec<Entry>>> {
        let Some(LuaValue::Table(list)) = json::decode(lua, text.as_bytes())? else {
            return Ok(None);
        };
        let mut all = Vec::with_capacity(list.raw_len());
        for given in list.sequence_values::<LuaValue>() {
            let LuaValue::Table(given) = given? else {
                continue;
            };
            let mut entry = Entry::default();
            for (name, kept) in FIELDS {
                if let Some(text) = text_of(&given.raw_get(kept)?) {
                    *entry.field(name) = text;
                }
            }
            if let LuaValue::Table(values) = given.raw_get("values")? {
                values.for_each(|locale: LuaValue, text: LuaValue| {
                    if let (Some(locale), Some(text)) = (text_of(&locale), text_of(&text)) {
                        entry.values.insert(canonical(&locale), text);
                    }
                    Ok(())
                })?;
            }
            all.push(entry);
        }
        Ok(Some(all))
    }

    /// The entries as `Contents` has them.
    pub(super) fn text(all: &[Entry]) -> String {
        let mut out = String::from("[");
        for (at, entry) in all.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            out.push('{');
            let fields = [
                ("key", &entry.key),
                ("context", &entry.context),
                ("examples", &entry.example),
                ("source", &entry.source),
            ];
            for (name, text) in fields {
                if !text.is_empty() {
                    json::quote(&mut out, name);
                    out.push(':');
                    json::quote(&mut out, text);
                    out.push(',');
                }
            }
            out.push_str("\"values\":{");
            for (at, (locale, text)) in entry.values.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                json::quote(&mut out, locale);
                out.push(':');
                json::quote(&mut out, text);
            }
            out.push_str("}}");
        }
        out.push(']');
        out
    }

    /// The translation of a key for a locale.
    pub(super) fn by_key(&self, key: &str, locale: &str, source_locale: &str) -> Option<&str> {
        self.all
            .get(*self.by_key.get(key)?)?
            .value(locale, source_locale)
    }

    pub(super) fn has_key(&self, key: &str) -> bool {
        self.by_key.contains_key(key)
    }

    /// The translation of a text shown at `place`, an instance's full name. Where
    /// several entries have the text, the one whose context is nearest to the place is
    /// taken, then one that has a context, then the later.
    pub(super) fn by_source(
        &self,
        text: &str,
        place: &str,
        locale: &str,
        source_locale: &str,
    ) -> Option<Found<'_>> {
        let found = |at: usize, given: Option<Given>| {
            let entry = self.all.get(at)?;
            Some(Found {
                text: entry.value(locale, source_locale)?,
                given,
                nearness: (
                    shared_end(&entry.context, place),
                    !entry.context.is_empty(),
                    at,
                ),
            })
        };
        let plain = self.plain.get(text).into_iter().flatten();
        let best = plain
            .filter_map(|&at| found(at, None))
            .max_by_key(|found| found.nearness);
        best.or_else(|| {
            let patterns = self.patterns.iter();
            patterns
                .filter_map(|(pattern, at)| found(*at, Some(pattern.matches(text)?)))
                .max_by_key(|found| found.nearness)
        })
    }
}

/// How many names two full names share, from the last backwards.
fn shared_end(a: &str, b: &str) -> usize {
    let names = a.rsplit('.').zip(b.rsplit('.'));
    names
        .take_while(|(a, b)| !a.is_empty() && a.eq_ignore_ascii_case(b))
        .count()
}

fn text_of(value: &LuaValue) -> Option<String> {
    match value {
        LuaValue::String(text) => Some(text.to_string_lossy()),
        LuaValue::Integer(n) => Some(n.to_string()),
        LuaValue::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Reads what `SetEntries` is given.
pub(super) fn from_script(value: &LuaValue) -> Result<Vec<Entry>, String> {
    let LuaValue::Table(list) = value else {
        return Err("entries was not an array.".to_owned());
    };
    let mut all: Vec<Entry> = Vec::with_capacity(list.raw_len());
    let mut keys = std::collections::HashSet::new();
    for (at, given) in list.sequence_values::<LuaValue>().enumerate() {
        let at = at + 1;
        let Ok(LuaValue::Table(given)) = given else {
            return Err(format!("Entry at index {at} was not a table."));
        };
        let mut entry = Entry::default();
        for (name, _) in FIELDS {
            let value = given.raw_get(name).unwrap_or(LuaValue::Nil);
            if let Some(text) = text_of(&value) {
                *entry.field(name) = text;
            }
        }
        let Ok(LuaValue::Table(values)) = given.raw_get("Values") else {
            return Err(format!("Entry at index {at} had was missing \"Values\"."));
        };
        let wrong =
            |why: String| format!("Entry at index {at} had invalid Key/Source/Context: {why}");
        check(&entry.key, &entry.source).map_err(wrong)?;
        let mut refused = None;
        let _ = values.for_each(|locale: LuaValue, text: LuaValue| {
            if let (Some(locale), Some(text)) = (text_of(&locale), text_of(&text)) {
                if let Err(why) = Pattern::read(&text) {
                    refused.get_or_insert(why);
                }
                if !text.is_empty() {
                    entry.values.insert(canonical(&locale), text);
                }
            }
            Ok(())
        });
        if let Some(why) = refused {
            return Err(wrong(why));
        }
        if !entry.key.is_empty() && !keys.insert(entry.key.clone()) {
            return Err(wrong(CONFLICT.to_owned()));
        }
        all.push(entry);
    }
    Ok(all)
}

/// The entries as `GetEntries` gives them.
pub(super) fn to_script(lua: &Lua, all: &[Entry]) -> mlua::Result<LuaTable> {
    let list = lua.create_table_with_capacity(all.len(), 0)?;
    for entry in all {
        let given = lua.create_table()?;
        given.raw_set("Key", entry.key.as_str())?;
        given.raw_set("Source", entry.source.as_str())?;
        given.raw_set("Context", entry.context.as_str())?;
        given.raw_set("Example", entry.example.as_str())?;
        let values = lua.create_table()?;
        for (locale, text) in &entry.values {
            values.raw_set(locale.as_str(), text.as_str())?;
        }
        given.raw_set("Values", values)?;
        list.raw_push(given)?;
    }
    Ok(list)
}

const CONFLICT: &str = "The modified entry would conflict with an existing entry.";

/// Whether an entry may have the key and the source.
fn check(key: &str, source: &str) -> Result<(), String> {
    if key.is_empty() && source.is_empty() {
        return Err("Cannot create entry with empty source text and no key.".to_owned());
    }
    Pattern::read(source).map(|_| ())
}

/// The key, the source and the context a method names an entry by.
pub(super) type Which<'a> = [&'a str; 3];

/// The place of the entry named, made if there is none.
fn find_or_make(all: &mut Vec<Entry>, [key, source, context]: Which) -> Result<usize, String> {
    if let Some(at) = position(all, [key, source, context]) {
        return Ok(at);
    }
    check(key, source)?;
    all.push(Entry {
        key: key.to_owned(),
        source: source.to_owned(),
        context: context.to_owned(),
        ..Entry::default()
    });
    Ok(all.len() - 1)
}

fn position(all: &[Entry], [key, source, context]: Which) -> Option<usize> {
    all.iter().position(|entry| entry.is(key, source, context))
}

/// Sets one field of an entry, named as a script names it.
pub(super) fn set_field(
    all: &mut Vec<Entry>,
    which: Which,
    field: &str,
    to: &str,
) -> Result<(), String> {
    let was = position(all, which);
    let mut entry = match was.and_then(|at| all.get(at)) {
        Some(entry) => entry.clone(),
        None => Entry {
            key: which[0].to_owned(),
            source: which[1].to_owned(),
            context: which[2].to_owned(),
            ..Entry::default()
        },
    };
    *entry.field(field) = to.to_owned();
    check(&entry.key, &entry.source)?;
    if field != "Example" {
        let other = position(all, [&entry.key, &entry.source, &entry.context]);
        if other.is_some() && other != was {
            return Err(CONFLICT.to_owned());
        }
    }
    match was.and_then(|at| all.get_mut(at)) {
        Some(kept) => *kept = entry,
        None => all.push(entry),
    }
    Ok(())
}

/// Sets a translation, or takes it away if it is empty.
pub(super) fn set_value(
    all: &mut Vec<Entry>,
    which: Which,
    locale: &str,
    text: &str,
) -> Result<(), String> {
    Pattern::read(text)?;
    let at = find_or_make(all, which)?;
    if let Some(entry) = all.get_mut(at) {
        match text {
            "" => entry.values.remove(&canonical(locale)),
            text => entry.values.insert(canonical(locale), text.to_owned()),
        };
    }
    Ok(())
}

pub(super) fn remove(all: &mut Vec<Entry>, which: Which) {
    if let Some(at) = position(all, which) {
        all.remove(at);
    }
}

pub(super) fn remove_value(all: &mut [Entry], which: Which, locale: &str) {
    if let Some(entry) = position(all, which).and_then(|at| all.get_mut(at)) {
        entry.values.remove(&canonical(locale));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(source: &str, context: &str, values: &[(&str, &str)]) -> Entry {
        let values = values.iter();
        Entry {
            source: source.to_owned(),
            context: context.to_owned(),
            values: values
                .map(|(locale, text)| ((*locale).to_owned(), (*text).to_owned()))
                .collect(),
            ..Entry::default()
        }
    }

    #[test]
    fn a_locale_falls_back_as_studio_has_it() {
        let all = [
            ("es-es", "ES"),
            ("es-mx", "MX"),
            ("pt-br", "BR"),
            ("zh-cn", "CN"),
            ("zh-tw", "TW"),
        ];
        let full = entry("src", "", &all);
        let mexican = entry("src", "", &[("es-mx", "MX")]);
        for (entry, locale, text) in [
            (&full, "es", Some("ES")),
            (&full, "es-ar", Some("ES")),
            (&full, "es-mx", Some("MX")),
            (&mexican, "es", Some("MX")),
            (&full, "pt-pt", Some("BR")),
            (&full, "zh", None),
            (&full, "zh-hans", Some("CN")),
            (&full, "zh-hant", Some("TW")),
            (&full, "zh-hk", Some("TW")),
            (&full, "en-gb", Some("src")),
            (&full, "fr", None),
        ] {
            assert_eq!(entry.value(locale, "en-us"), text, "{locale}");
        }
    }

    #[test]
    fn the_nearest_context_wins_then_any_then_the_later() {
        let es = |context: &str, text: &str| entry("Screen", context, &[("es", text)]);
        let entries = Entries::new(vec![
            es("workspace.WindowScreen.SurfaceGui.TextLabel", "Mosquitero"),
            es("playerGui.ScreenGui.TextButton", "Pantalla"),
            es("", "Plain"),
            entry("Dup", "", &[("es", "one")]),
            entry("Dup", "", &[("es", "two")]),
        ]);
        let shown = |text: &str, place: &str| {
            let found = entries.by_source(text, place, "es", "en-us");
            found.map(|found| found.text.to_owned())
        };
        let mosquito = shown("Screen", "playerGui.ScreenGui.TextLabel");
        assert_eq!(mosquito.as_deref(), Some("Mosquitero"));
        let button = shown("Screen", "Players.A.PlayerGui.ScreenGui.TextButton");
        assert_eq!(button.as_deref(), Some("Pantalla"));
        assert_eq!(shown("Screen", "Game").as_deref(), Some("Pantalla"));
        assert_eq!(shown("Dup", "Game").as_deref(), Some("two"));
        assert_eq!(shown("dup", "Game"), None);
    }

    #[test]
    fn contents_read_back_as_they_were_written() {
        let lua = Lua::new();
        let mut one = entry("a \"b\"\n", "A.B", &[("es", "ñ"), ("fr", "x")]);
        one.key = "K".to_owned();
        one.example = "e".to_owned();
        let text = Entries::text(&[one.clone(), Entry::default()]);
        let start = r#"[{"key":"K","context":"A.B","examples":"e","source":"a \"b\"\n","values":"#;
        assert!(text.starts_with(start), "{text}");
        let back = Entries::parse(&lua, &text).unwrap().unwrap();
        assert_eq!(back, [one, Entry::default()]);
        assert!(Entries::parse(&lua, "nope").unwrap().is_none());
    }
}
