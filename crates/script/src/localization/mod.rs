//! `LocalizationService`, `LocalizationTable` and `Translator`: texts in the language of
//! the player, by key, by the text itself, and in the interface without any script.
//!
//! The design is in `.claude/docs/design/localization.md`.

mod format;
mod table;
mod translator;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use mlua::{Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::players::local_player;
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{cannot_cast, fail, instance_of, missing, or_fail, Args};
use crate::runtime::services::{nothing, one, settle, Does, ServiceMethod};
use crate::runtime::Shared;

use format::{Given, Pattern, Way};
use table::{canonical, Entries, Entry};
use translator::Tables;

const SERVICE: &str = "LocalizationService";
const TABLE: &str = "LocalizationTable";
const TRANSLATOR: &str = "Translator";

/// The player's property that crosses to every client with the country.
const COUNTRY: &str = "CountryRegionCodeReplicate";
/// What the country is where nobody knows it.
const NOWHERE: &str = "XX";
const DEFAULT: &str = "en-us";

pub(crate) const METHODS: &[ServiceMethod] = &[
    (
        SERVICE,
        "GetCorescriptLocalizations",
        Does::Answers(no_tables),
    ),
    (SERVICE, "GetTableEntries", Does::Answers(table_entries)),
    (SERVICE, "GetTranslatorForPlayer", Does::Answers(for_player)),
    (
        SERVICE,
        "GetTranslatorForPlayerAsync",
        Does::Waits(for_player_later),
    ),
    (
        SERVICE,
        "GetTranslatorForLocaleAsync",
        Does::Waits(for_locale),
    ),
    (
        SERVICE,
        "GetCountryRegionForPlayerAsync",
        Does::Waits(country),
    ),
    (TABLE, "GetContents", Does::Answers(get_contents)),
    (TABLE, "SetContents", Does::Answers(set_contents)),
    (TABLE, "GetEntries", Does::Answers(get_entries)),
    (TABLE, "SetEntries", Does::Answers(set_entries)),
    (TABLE, "SetEntry", Does::Answers(set_entry)),
    (TABLE, "SetEntryKey", Does::Answers(set_key)),
    (TABLE, "SetEntrySource", Does::Answers(set_source)),
    (TABLE, "SetEntryContext", Does::Answers(set_context)),
    (TABLE, "SetEntryExample", Does::Answers(set_example)),
    (TABLE, "SetEntryValue", Does::Answers(set_value)),
    (TABLE, "RemoveEntry", Does::Answers(remove_entry)),
    (TABLE, "RemoveEntryValue", Does::Answers(remove_value)),
    (TABLE, "RemoveKey", Does::Answers(remove_key)),
    (TABLE, "RemoveTargetLocale", Does::Answers(remove_locale)),
    (TABLE, "GetString", Does::Answers(get_string)),
    (TABLE, "GetTranslator", Does::Answers(get_translator)),
    (
        TRANSLATOR,
        "FormatByKey",
        Does::Answers(translator::format_by_key),
    ),
    (
        TRANSLATOR,
        "Translate",
        Does::Answers(translator::translate),
    ),
];

/// A table's contents, and what was read of them.
type Read = (Rc<str>, Rc<Entries>);

/// What decides how the interface's words are shown: the locale, and each table looked in
/// with its contents and the locale of its sources.
type Seen = (Rc<str>, Vec<(InstanceId, Rc<str>, Rc<str>)>);

#[derive(Default)]
pub(crate) struct LocalizationState {
    /// The machine's locale; empty for the default.
    system: RefCell<Rc<str>>,
    tables: RefCell<HashMap<InstanceId, Read>>,
    /// The translators that go with a player's language, and the player.
    followers: RefCell<Vec<(InstanceId, InstanceId)>>,
    /// The tables objects of the interface name as their own.
    roots: RefCell<Vec<InstanceId>>,
    seen: RefCell<Option<Seen>>,
}

// ----- Locales -----

/// The locale the game is shown in on a machine of the locale `system`: as Roblox does,
/// one of a language's own, whichever country the machine is set to, where Roblox has
/// only one of it.
fn shown_locale(system: &str) -> String {
    const HOMES: [(&str, &str); 15] = [
        ("en", "en-us"),
        ("es", "es-es"),
        ("fr", "fr-fr"),
        ("de", "de-de"),
        ("it", "it-it"),
        ("pt", "pt-br"),
        ("ru", "ru-ru"),
        ("ja", "ja-jp"),
        ("ko", "ko-kr"),
        ("id", "id-id"),
        ("tr", "tr-tr"),
        ("vi", "vi-vn"),
        ("th", "th-th"),
        ("pl", "pl-pl"),
        ("ar", "ar-001"),
    ];
    let own = format::language(system);
    if own == "zh" {
        let traditional = ["hant", "tw", "hk", "mo"];
        let is = system.split('-').any(|part| traditional.contains(&part));
        return if is { "zh-tw" } else { "zh-cn" }.to_owned();
    }
    // The two that are translated on their own.
    if matches!(system, "es-mx" | "fr-ca") {
        return system.to_owned();
    }
    let home = HOMES.iter().find(|(language, _)| *language == own);
    home.map_or(system, |(_, home)| home).to_owned()
}

/// The country of a locale's id, in capitals.
fn country_of(system: &str) -> String {
    let parts = system.split('-').skip(1);
    let country = parts
        .filter(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
        .last();
    country.map_or(NOWHERE.to_owned(), str::to_ascii_uppercase)
}

/// A locale's id as a machine gives it, or `None` if it is none: `es_MX.UTF-8`, `es-MX`.
fn tidy(locale: &str) -> Option<String> {
    let id = locale.split(['.', '@']).next().unwrap_or("");
    let id = canonical(id);
    let good = id.len() <= 35
        && id.split('-').all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        && (2..=3).contains(&format::language(&id).len());
    good.then_some(id)
}

/// Says which locale the machine is set to.
pub(crate) fn set_system(shared: &Shared, locale: &str) {
    if let Some(id) = tidy(locale) {
        // By it the fonts tell how characters look that several languages share.
        shared.gui.gui.borrow_mut().fonts.set_language(&id);
        *shared.localization.system.borrow_mut() = id.into();
    }
}

fn system(shared: &Shared) -> Rc<str> {
    let system = shared.localization.system.borrow();
    match &**system {
        "" => DEFAULT.into(),
        _ => Rc::clone(&system),
    }
}

/// Says which locale a player's machine is set to.
pub(crate) fn set_player(shared: &Shared, player: InstanceId, locale: &str) {
    let Some(id) = tidy(locale) else { return };
    let mut model = shared.model.borrow_mut();
    let shown = Value::string(&*shown_locale(&id));
    if model.get(player, "LocaleId").ok().as_ref() != Some(&shown) {
        let _ = model.set_unchecked(player, "LocaleId", shown);
    }
    let _ = model.set_unchecked_quietly(player, COUNTRY, Value::string(&*country_of(&id)));
}

/// What `LocalizationService` and the interface say that no property holds.
pub(crate) fn worked_out(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> Option<Value> {
    match key {
        "SystemLocaleId" if model.is_a(id, SERVICE) == Ok(true) => {
            Some(Value::String(system(shared)))
        }
        "RobloxLocaleId" if model.is_a(id, SERVICE) == Ok(true) => {
            Some(Value::string(&*shown_locale(&system(shared))))
        }
        "LocalizedText" => {
            let own = || model.read(id).text("Text").unwrap_or_default();
            let gui = shared.gui.gui.try_borrow().ok();
            let shown = gui.and_then(|gui| gui.translation(id));
            Some(Value::String(shown.unwrap_or_else(own)))
        }
        _ => None,
    }
}

// ----- Tables -----

fn contents(model: &DataModel, table: InstanceId) -> Rc<str> {
    let contents = model.read(table).text("Contents");
    contents.unwrap_or_else(|| "[]".into())
}

fn source_locale(model: &DataModel, table: InstanceId) -> String {
    let id = model.read(table).text("SourceLocaleId");
    id.map_or(DEFAULT.to_owned(), |id| canonical(&id))
}

/// What a table holds, read again only when it changed.
fn entries(
    shared: &Shared,
    lua: &Lua,
    model: &DataModel,
    table: InstanceId,
) -> mlua::Result<Rc<Entries>> {
    let text = contents(model, table);
    let mut tables = shared.localization.tables.borrow_mut();
    if let Some((of, read)) = tables.get(&table) {
        if Rc::ptr_eq(of, &text) || *of == text {
            return Ok(Rc::clone(read));
        }
    }
    let read = Rc::new(Entries::new(
        Entries::parse(lua, &text)?.unwrap_or_default(),
    ));
    tables.retain(|table, _| model.contains(*table));
    tables.insert(table, (text, Rc::clone(&read)));
    Ok(read)
}

fn write(shared: &Shared, table: InstanceId, all: Vec<Entry>) -> mlua::Result<MultiValue> {
    let text: Rc<str> = Entries::text(&all).into();
    {
        let mut model = shared.model.borrow_mut();
        let value = Value::String(Rc::clone(&text));
        // No change of a table fires a signal, as in Studio.
        or_fail(model.set_unchecked_quietly(table, "Contents", value))?;
    }
    let read = Rc::new(Entries::new(all));
    let mut tables = shared.localization.tables.borrow_mut();
    tables.insert(table, (text, read));
    nothing()
}

/// Changes a table's entries and writes them.
fn change(
    (lua, shared, table): (&Lua, &Rc<Shared>, InstanceId),
    make: impl FnOnce(&mut Vec<Entry>) -> Result<(), String>,
) -> mlua::Result<MultiValue> {
    let mut all = {
        let model = shared.model.borrow();
        entries(shared, lua, &model, table)?.all.clone()
    };
    if let Err(why) = make(&mut all) {
        return fail(why);
    }
    write(shared, table, all)
}

/// The tables in a table, the deepest first, and then the table itself.
fn from_the_deepest(model: &DataModel, table: InstanceId, found: &mut Vec<InstanceId>) {
    for child in model.children(table).unwrap_or_default() {
        if model.is_a(child, TABLE) == Ok(true) {
            from_the_deepest(model, child, found);
        }
    }
    found.push(table);
}

/// The tables every text is looked for in, in order: those under the service.
fn of_service(model: &DataModel) -> Vec<InstanceId> {
    let mut found = Vec::new();
    if let Some(service) = model.service(SERVICE) {
        for child in model.children(service).unwrap_or_default() {
            if model.is_a(child, TABLE) == Ok(true) {
                from_the_deepest(model, child, &mut found);
            }
        }
    }
    found
}

/// A table and the tables it is in, itself first.
fn and_above(model: &DataModel, table: InstanceId) -> Vec<InstanceId> {
    let mut found = Vec::new();
    let mut at = Some(table);
    while let Some(id) = at.filter(|id| model.is_a(*id, TABLE) == Ok(true)) {
        found.push(id);
        at = model.parent(id).ok().flatten();
    }
    found
}

/// Where a text is looked for: the tables in order, and the locale.
struct Looking<'a> {
    shared: &'a Shared,
    lua: &'a Lua,
    model: &'a DataModel,
    tables: Vec<InstanceId>,
    locale: &'a str,
}

impl Looking<'_> {
    /// The translation of a text shown at `place`, filled in if it has parameters.
    fn text(&self, text: &str, place: &str) -> Option<String> {
        for &table in &self.tables {
            let entries = entries(self.shared, self.lua, self.model, table).ok()?;
            let sources = source_locale(self.model, table);
            let found = entries.by_source(text, place, self.locale, &sources);
            let Some(found) = found else { continue };
            let Ok(pattern) = Pattern::read(found.text) else {
                continue;
            };
            let given = found.given.unwrap_or(Given::Nothing);
            // One whose translation names what its source has not is passed over.
            if let Ok(text) = self.fill(&pattern, &given, place) {
                return Some(text);
            }
        }
        None
    }

    fn fill(&self, pattern: &Pattern, given: &Given, place: &str) -> Result<String, String> {
        // A translated parameter is a text as it stands: it has none of its own.
        let whole = |text: &str| {
            self.tables.iter().find_map(|&table| {
                let entries = entries(self.shared, self.lua, self.model, table).ok()?;
                let sources = source_locale(self.model, table);
                let found = entries.by_source(text, place, self.locale, &sources)?;
                let pattern = Pattern::read(found.text).ok()?;
                pattern.plain().map(str::to_owned)
            })
        };
        pattern.fill(
            given,
            &Way {
                locale: self.locale,
                offset: &|at| self.shared.clock.local_offset(at),
                translate: &whole,
            },
        )
    }

    fn key(&self, key: &str) -> mlua::Result<Option<Pattern>> {
        for &table in &self.tables {
            let entries = entries(self.shared, self.lua, self.model, table)?;
            let sources = source_locale(self.model, table);
            if let Some(text) = entries.by_key(key, self.locale, &sources) {
                return match Pattern::read(text) {
                    Ok(pattern) => Ok(Some(pattern)),
                    Err(why) => fail(why),
                };
            }
        }
        Ok(None)
    }
}

// ----- The interface -----

/// Has the interface show its words in the player's language, and look again at them all
/// when a table or the language changed. The runtime calls this once a frame.
pub(crate) fn follow_interface(shared: &Rc<Shared>) {
    let seen = {
        let model = shared.model.borrow();
        let state = &shared.localization;
        state
            .roots
            .borrow_mut()
            .retain(|root| model.contains(*root));
        let mut tables = of_service(&model);
        let roots = state.roots.borrow();
        tables.extend(roots.iter().flat_map(|root| and_above(&model, *root)));
        let look = |table: InstanceId| {
            let sources = model.read(table).text("SourceLocaleId");
            let sources = sources.unwrap_or_else(|| DEFAULT.into());
            (table, contents(&model, table), sources)
        };
        let locale = local_player(&model)
            .and_then(|player| model.read(player).text("LocaleId"))
            .unwrap_or_else(|| DEFAULT.into());
        (locale, tables.into_iter().map(look).collect::<Vec<_>>())
    };
    let state = &shared.localization;
    // The same text is in most cases the same allocation, which compares at once.
    let same =
        |old: &Seen| {
            old.0 == seen.0
                && old.1.len() == seen.1.len()
                && old.1.iter().zip(&seen.1).all(|(a, b)| {
                    a.0 == b.0 && (Rc::ptr_eq(&a.1, &b.1) || a.1 == b.1) && a.2 == b.2
                })
        };
    if state.seen.borrow().as_ref().is_some_and(same) {
        return;
    }
    let everywhere = !of_service(&shared.model.borrow()).is_empty();
    state.seen.replace(Some(seen));
    let Ok(mut gui) = shared.gui.gui.try_borrow_mut() else {
        return;
    };
    let weak: Weak<Shared> = Rc::downgrade(shared);
    gui.translate(placewright_gui::Translation {
        everywhere,
        of: Rc::new(move |model, id, root, text| {
            let shared = weak.upgrade()?;
            shown(&shared, model, id, root, text)
        }),
    });
}

/// The words of an object of the interface in the player's language, or `None` if they are
/// in no table. `root` is the table it, or what it is in, names as its own.
fn shown(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    root: Option<InstanceId>,
    text: &str,
) -> Option<Rc<str>> {
    let lua = shared.lua.try_upgrade()?;
    let mut tables = root.map_or_else(Vec::new, |root| and_above(model, root));
    if let Some(root) = root {
        let mut roots = shared.localization.roots.borrow_mut();
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    tables.extend(of_service(model));
    if tables.is_empty() {
        return None;
    }
    let locale = local_player(model)
        .and_then(|player| model.read(player).text("LocaleId"))
        .unwrap_or_else(|| DEFAULT.into());
    let place = model.full_name(id).unwrap_or_default();
    let looking = Looking {
        shared,
        lua: &lua,
        model,
        tables,
        locale: &canonical(&locale),
    };
    looking.text(text, &place).map(Rc::from)
}

/// Has each translator of a player go with the player's language. The runtime calls this
/// at the start of each step.
pub(crate) fn step(shared: &Shared) {
    let mut followers = shared.localization.followers.borrow_mut();
    if followers.is_empty() {
        return;
    }
    let mut model = shared.model.borrow_mut();
    followers.retain(|(translator, player)| {
        if !model.contains(*translator) || !model.contains(*player) {
            return false;
        }
        let locale = model.read(*player).text("LocaleId");
        if let Some(locale) = locale {
            if model.read(*translator).text("LocaleId").as_ref() != Some(&locale) {
                let _ = model.set_unchecked(*translator, "LocaleId", Value::String(locale));
            }
        }
        true
    });
}

// ----- Methods of the service -----

fn no_tables(lua: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, lua.create_table()?)
}

/// The instance given as argument 1, of a class.
fn given(shared: &Shared, args: &Args, class: &str) -> mlua::Result<InstanceId> {
    let value = args.get(1);
    if value.is_nil() {
        return missing(1);
    }
    let of_class = |id: &InstanceId| shared.model.borrow().is_a(*id, class) == Ok(true);
    match instance_of(value).filter(of_class) {
        Some(id) => Ok(id),
        None => cannot_cast(value, class),
    }
}

fn table_entries(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let model = s.model.borrow();
    let mut tables = Vec::new();
    let mut at = instance_of(args.get(1));
    while let Some(id) = at {
        if model.is_a(id, "GuiBase2d") == Ok(true) {
            if let Some(root) = model.read(id).instance("RootLocalizationTable") {
                tables = and_above(&model, root);
                break;
            }
        }
        at = model.parent(id).ok().flatten();
    }
    tables.extend(of_service(&model));
    let list = lua.create_table()?;
    for table in &tables {
        let entries = entries(s, lua, &model, *table)?;
        list.raw_push(table::to_script(lua, &entries.all)?)?;
    }
    if tables.is_empty() {
        // Where Studio has the game's table on the site, which is empty here.
        list.raw_push(lua.create_table()?)?;
    }
    one(lua, list)
}

fn player_translator(s: &Shared, lua: &Lua, args: &Args) -> mlua::Result<LuaValue> {
    let player = given(s, args, "Player")?;
    let locale = s.model.borrow().read(player).text("LocaleId");
    let locale = locale.unwrap_or_else(|| DEFAULT.into());
    let made = translator::make(s, &locale, Tables::Service)?;
    s.localization.followers.borrow_mut().push((made, player));
    s.instance(lua, made)
}

fn for_player(lua: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    one(lua, player_translator(s, lua, args)?)
}

fn for_player_later(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let made = player_translator(s, lua, args)?;
    settle(s, lua, thread, Ok(vec![made]));
    Ok(())
}

fn for_locale(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let locale = canonical(&args.cast_string(1)?);
    let made = translator::make(s, &locale, Tables::Service)?;
    let made = s.instance(lua, made)?;
    settle(s, lua, thread, Ok(vec![made]));
    Ok(())
}

fn country(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let player = given(s, args, "Player")?;
    let country = s.model.borrow().read(player).text(COUNTRY);
    let country = country.filter(|country| !country.is_empty());
    let country = country.unwrap_or_else(|| NOWHERE.into());
    let country = LuaValue::String(lua.create_string(&*country)?);
    settle(s, lua, thread, Ok(vec![country]));
    Ok(())
}

// ----- Methods of a table -----

/// So many texts, from argument 1 on.
fn texts<const N: usize>(args: &Args) -> mlua::Result<[String; N]> {
    let mut all = std::array::from_fn(|_| String::new());
    for (at, text) in all.iter_mut().enumerate() {
        if args.get(at + 1).is_nil() {
            return missing(at + 1);
        }
        *text = args.cast_string(at + 1)?;
    }
    Ok(all)
}

fn get_contents(l: &Lua, s: &Rc<Shared>, table: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let model = s.model.borrow();
    one(l, Entries::text(&entries(s, l, &model, table)?.all))
}

fn set_contents(
    lua: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let [text] = texts(args)?;
    match Entries::parse(lua, &text)? {
        Some(all) => write(s, table, all),
        None => fail("JSON parse error: Invalid value."),
    }
}

fn get_entries(l: &Lua, s: &Rc<Shared>, table: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let entries = entries(s, l, &s.model.borrow(), table)?;
    one(l, table::to_script(l, &entries.all)?)
}

fn set_entries(
    _: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    match table::from_script(args.get(1)) {
        Ok(all) => write(s, table, all),
        Err(why) => fail(why),
    }
}

fn set_entry(l: &Lua, s: &Rc<Shared>, table: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let [key, locale, text] = texts(args)?;
    let is_source = canonical(&locale) == source_locale(&s.model.borrow(), table);
    change((l, s, table), |all| {
        let known = all.iter().any(|entry| entry.key == key);
        if is_source || !known {
            let source = if is_source { &text } else { "" };
            table::set_field(all, [&key, source, ""], "Source", source)?;
        }
        table::set_value(all, [&key, "", ""], &locale, &text)
    })
}

fn set_field(
    (l, s, table): (&Lua, &Rc<Shared>, InstanceId),
    args: &Args,
    field: &str,
) -> mlua::Result<MultiValue> {
    let [key, source, context, to] = texts(args)?;
    change((l, s, table), |all| {
        table::set_field(all, [&key, &source, &context], field, &to)
    })
}

fn set_key(l: &Lua, s: &Rc<Shared>, table: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    set_field((l, s, table), args, "Key")
}

fn set_source(l: &Lua, s: &Rc<Shared>, table: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    set_field((l, s, table), args, "Source")
}

fn set_context(
    l: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    set_field((l, s, table), args, "Context")
}

fn set_example(
    l: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    set_field((l, s, table), args, "Example")
}

fn set_value(l: &Lua, s: &Rc<Shared>, table: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let [key, source, context, locale, text] = texts(args)?;
    change((l, s, table), |all| {
        table::set_value(all, [&key, &source, &context], &locale, &text)
    })
}

fn remove_entry(
    l: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let [key, source, context] = texts(args)?;
    change((l, s, table), |all| {
        table::remove(all, [&key, &source, &context]);
        Ok(())
    })
}

fn remove_value(
    l: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let [key, source, context, locale] = texts(args)?;
    change((l, s, table), |all| {
        table::remove_value(all, [&key, &source, &context], &locale);
        Ok(())
    })
}

fn remove_key(l: &Lua, s: &Rc<Shared>, table: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let [key] = texts(args)?;
    change((l, s, table), |all| {
        table::remove(all, [&key, "", ""]);
        Ok(())
    })
}

fn remove_locale(
    l: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let [locale] = texts(args)?;
    let locale = canonical(&locale);
    change((l, s, table), |all| {
        for entry in all {
            entry.values.remove(&locale);
        }
        Ok(())
    })
}

fn get_string(l: &Lua, s: &Rc<Shared>, table: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let [locale, key] = texts(args)?;
    let model = s.model.borrow();
    let entries = entries(s, l, &model, table)?;
    if !entries.has_key(&key) {
        return fail(format!("LocalizationTable does not contain key \"{key}\""));
    }
    let own = entries.all.iter().find(|entry| entry.key == key);
    match own.and_then(|entry| entry.values.get(&canonical(&locale))) {
        Some(text) => one(l, text.as_str()),
        None => fail(format!(
            "LocalizationTable entry with key \"{key}\" does not contain locale \"{locale}\""
        )),
    }
}

fn get_translator(
    lua: &Lua,
    s: &Rc<Shared>,
    table: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let [locale] = texts(args)?;
    let made = translator::make(s, &canonical(&locale), Tables::From(table))?;
    one(lua, s.instance(lua, made)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machines_locale_is_told_as_roblox_tells_it() {
        for (machine, shown, country) in [
            ("en-GB", "en-us", "GB"),
            ("es_MX.UTF-8", "es-mx", "MX"),
            ("es-AR", "es-es", "AR"),
            ("pt-PT", "pt-br", "PT"),
            ("zh-Hant-HK", "zh-tw", "HK"),
            ("zh-Hans-CN", "zh-cn", "CN"),
            ("de", "de-de", "XX"),
            ("uk-UA", "uk-ua", "UA"),
        ] {
            let id = tidy(machine).unwrap();
            assert_eq!((&*shown_locale(&id), &*country_of(&id)), (shown, country));
        }
        for none in ["", "C", "POSIX", "e", "en--us", "../x", "C.UTF-8"] {
            assert_eq!(tidy(none), None, "{none}");
        }
    }
}
