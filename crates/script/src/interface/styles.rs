//! Style sheets as scripts make and read them, and what a style makes of an instance.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_classdata::{attributes_of, opaque};
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::{conditions, transitions, EVERY};
use rbx_types::{Attributes, Variant};

use super::{list, nothing, one, Methods};
use crate::instance::attributes::to_variant;
use crate::instance::{scriptable, set_any};
use crate::runtime::call::{cannot_cast, fail, instance_of, key_text, missing, or_fail, Args};
use crate::runtime::signal::{fire, flush_if_immediate, SignalRef};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

pub(super) const RULE_METHODS: Methods = (
    "StyleRule",
    &[
        ("GetProperty", get_property),
        ("SetProperty", set_property),
        ("GetProperties", get_properties),
        ("SetProperties", set_properties),
        ("GetPropertyResolved", not_for_scripts::<0>),
        ("GetPropertiesResolved", not_for_scripts::<1>),
        ("SetPropertyTransition", set_transition),
        ("SetPropertyTransitions", set_transitions),
        ("GetPropertyTransitions", get_transitions),
        ("SetDefaultPropertyTransition", set_default_transition),
        ("GetDefaultPropertyTransition", get_default_transition),
    ],
);
pub(super) const BASE_METHODS: Methods = (
    "StyleBase",
    &[
        ("GetStyleRules", get_rules),
        ("SetStyleRules", set_rules),
        ("InsertStyleRule", insert_rule),
    ],
);
pub(super) const SHEET_METHODS: Methods = (
    "StyleSheet",
    &[("GetDerives", get_derives), ("SetDerives", set_derives)],
);
pub(super) const QUERY_METHODS: Methods = (
    "StyleQuery",
    &[
        ("GetCondition", get_condition),
        ("SetCondition", set_condition),
        ("GetConditions", get_conditions),
        ("SetConditions", set_conditions),
    ],
);
pub(super) const INSTANCE_METHODS: Methods = (
    "Instance",
    &[
        ("GetStyled", get_styled),
        ("GetStyledPropertyChangedSignal", styled_signal),
    ],
);

/// The signal of [`BASE_METHODS`]' class.
pub(crate) const RULES_CHANGED: &str = "StyleRulesChanged";
pub(super) const BASE_SIGNALS: &[&str] = &[RULES_CHANGED];
pub(super) const INSTANCE_SIGNALS: &[&str] = &["StyledPropertiesChanged"];

const RULE: &str = "StyleRule";
const SHEET: &str = "StyleSheet";
const DERIVE: &str = "StyleDerive";

/// The property the values of a rule are kept in, as a file has them.
const VALUES: &str = "Properties";

/// How deep sheets that derive from sheets are followed.
const DEEPEST: usize = 64;

/// The rules of a sheet or a rule, with the priority of each.
type Rules = Vec<(i64, InstanceId)>;

#[derive(Default)]
pub(crate) struct StyleState {
    /// The rules, as last told, of what a script listens to.
    told: RefCell<HashMap<InstanceId, Rules>>,
    /// The styled properties scripts listen to, each with the stored ones it follows.
    watched: RefCell<HashMap<InstanceId, Vec<Watched>>>,
}

struct Watched {
    name: String,
    stored: Vec<Rc<str>>,
}

type Named = Vec<(Rc<str>, Value)>;

// ----- What is kept by name -----

fn values_of(model: &DataModel, rule: InstanceId) -> Named {
    match model.set_value(rule, VALUES) {
        Ok(Some(value)) => attributes_of(value),
        _ => Vec::new(),
    }
}

fn keep_values(s: &Shared, rule: InstanceId, values: &Named) -> mlua::Result<()> {
    let mut kept = Attributes::new();
    for (name, value) in values {
        let Some(value) = to_variant(value) else {
            return fail(format!(
                "{} is not a supported style type",
                value.type_name()
            ));
        };
        kept.insert(name.to_string(), value);
    }
    let value = opaque(&Variant::Attributes(kept));
    or_fail(s.model.borrow_mut().set_unchecked(rule, VALUES, value))?;
    flush_if_immediate(s);
    Ok(())
}

/// Puts a value under a name, or takes away what is there for nil.
fn put(all: &mut Named, name: &str, value: Value) {
    all.retain(|(own, _)| **own != *name);
    if value != Value::Nil {
        all.push((name.into(), value));
    }
}

/// The value given as an argument, which something of a style can be.
fn value_of(given: &LuaValue) -> mlua::Result<Value> {
    match from_lua(given) {
        Ok(value) => Ok(value),
        Err(_) => fail(format!(
            "{} is not a supported style type",
            script_type_name(given)
        )),
    }
}

/// A dictionary given as argument 1.
fn dictionary(args: &Args) -> mlua::Result<Named> {
    let given = match args.get(1) {
        LuaValue::Table(given) => given,
        LuaValue::Nil => return missing(1),
        other => return cannot_cast(other, "Dictionary"),
    };
    let mut all = Named::new();
    for pair in given.pairs::<LuaValue, LuaValue>() {
        let (name, value) = pair?;
        put(&mut all, &key_text(&name), value_of(&value)?);
    }
    Ok(all)
}

fn table(lua: &Lua, s: &Shared, all: &Named) -> mlua::Result<MultiValue> {
    let table = lua.create_table()?;
    for (name, value) in all {
        table.raw_set(&**name, s.to_lua(lua, value)?)?;
    }
    Ok(MultiValue::from_iter([LuaValue::Table(table)]))
}

fn named(lua: &Lua, s: &Shared, all: &Named, name: &str) -> mlua::Result<MultiValue> {
    let found = all.iter().find(|(own, _)| **own == *name);
    one(lua, s, found.map_or(&Value::Nil, |(_, value)| value))
}

// ----- StyleRule -----

fn get_property(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    let all = values_of(&s.model.borrow(), id);
    named(lua, s, &all, &name)
}

fn set_property(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    let value = value_of(args.get(2))?;
    let mut all = values_of(&s.model.borrow(), id);
    put(&mut all, &name, value);
    keep_values(s, id, &all)?;
    nothing()
}

fn get_properties(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let all = values_of(&s.model.borrow(), id);
    table(lua, s, &all)
}

fn set_properties(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    keep_values(s, id, &dictionary(args)?)?;
    nothing()
}

/// What was given for a transition. Studio says nothing of what cannot be one, which is
/// as good as nil.
fn transition_of(given: &LuaValue) -> Value {
    from_lua(given).unwrap_or(Value::Nil)
}

fn keep_transition(s: &Shared, rule: InstanceId, name: &str, to: Value) -> mlua::Result<()> {
    or_fail(placewright_gui::set_transition(
        &mut s.model.borrow_mut(),
        rule,
        name,
        to,
    ))?;
    flush_if_immediate(s);
    Ok(())
}

fn set_transition(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    keep_transition(s, id, &args.cast_string(1)?, transition_of(args.get(2)))?;
    nothing()
}

fn set_default_transition(
    _: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    keep_transition(s, id, EVERY, transition_of(args.get(1)))?;
    nothing()
}

fn set_transitions(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let given = match args.get(1) {
        LuaValue::Table(given) => given,
        LuaValue::Nil => return missing(1),
        other => return cannot_cast(other, "Dictionary"),
    };
    let mut all = Named::new();
    for pair in given.pairs::<LuaValue, LuaValue>() {
        let (name, value) = pair?;
        put(&mut all, &key_text(&name), transition_of(&value));
    }
    or_fail(placewright_gui::set_transitions(
        &mut s.model.borrow_mut(),
        id,
        &all,
    ))?;
    flush_if_immediate(s);
    nothing()
}

fn get_transitions(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let all = transitions(&s.model.borrow(), id);
    table(lua, s, &all)
}

fn get_default_transition(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let all = transitions(&s.model.borrow(), id);
    named(lua, s, &all, EVERY)
}

/// What Roblox keeps for its own scripts.
fn not_for_scripts<const N: usize>(
    _: &Lua,
    _: &Shared,
    _: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let name = ["GetPropertyResolved", "GetPropertiesResolved"][N];
    fail(format!(
        "The current thread cannot call '{name}' (lacking capability RobloxScript)"
    ))
}

// ----- StyleBase -----

/// The rules in a sheet or a rule, in the order they count.
fn rules_of(model: &DataModel, id: InstanceId) -> Rules {
    let mut rules: Rules = model
        .children(id)
        .unwrap_or_default()
        .into_iter()
        .filter(|child| model.is_a(*child, RULE) == Ok(true))
        .map(|child| (model.read(child).whole("Priority", 0), child))
        .collect();
    rules.sort_by_key(|(priority, _)| *priority);
    rules
}

fn get_rules(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let rules = rules_of(&s.model.borrow(), id);
    let rules: Vec<Value> = rules
        .into_iter()
        .map(|(_, rule)| Value::Instance(Some(rule)))
        .collect();
    Ok(MultiValue::from_iter([list(lua, s, &rules)?]))
}

/// A list of instances of a class given as argument 1.
fn instances_arg(s: &Shared, args: &Args, class: &str) -> mlua::Result<Vec<InstanceId>> {
    let given = match args.get(1) {
        LuaValue::Table(given) => given,
        other => {
            return fail(format!(
                "Expected table argument, got {}",
                other.type_name().replace("integer", "number")
            ))
        }
    };
    let mut found = Vec::new();
    for (nth, value) in given.sequence_values::<LuaValue>().enumerate() {
        let value = value?;
        let model = s.model.borrow();
        match instance_of(&value).filter(|id| model.is_a(*id, class) == Ok(true)) {
            Some(id) => found.push(id),
            None => {
                let got = match instance_of(&value) {
                    Some(id) => or_fail(model.class_name(id))?.to_string(),
                    None => script_type_name(&value),
                };
                return fail(format!("Expected {class} at index {nth}, got {got}"));
            }
        }
    }
    Ok(found)
}

/// Whether one instance is another or holds it, so that it cannot go into it.
fn holds(model: &DataModel, one: InstanceId, other: InstanceId) -> bool {
    one == other || model.is_descendant_of(other, one) == Ok(true)
}

fn set_rules(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let rules = instances_arg(s, args, RULE)?;
    {
        let mut model = s.model.borrow_mut();
        for (_, old) in rules_of(&model, id) {
            if !rules.contains(&old) {
                or_fail(model.set_parent(old, None))?;
            }
        }
        for (nth, rule) in rules.iter().enumerate() {
            if holds(&model, *rule, id) {
                return fail("SetStyleRules(): a StyleRule cannot be put in itself");
            }
            set_any(&mut model, *rule, "Priority", Value::Int(nth as i64))?;
            or_fail(model.set_parent(*rule, Some(id)))?;
        }
    }
    flush_if_immediate(s);
    nothing()
}

fn insert_rule(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let rule = instance_of(args.get(1));
    let rule = rule.filter(|rule| s.model.borrow().is_a(*rule, RULE) == Ok(true));
    let Some(rule) = rule else {
        return fail("InsertStyleRule(): Expected StyleRule, got nil");
    };
    let priority = match args.get(2) {
        LuaValue::Nil => None,
        LuaValue::Integer(_) | LuaValue::Number(_) => Some(args.number(2)? as i64),
        other => return cannot_cast(other, "int"),
    };
    {
        let mut model = s.model.borrow_mut();
        if holds(&model, rule, id) {
            return fail("InsertStyleRule(): a StyleRule cannot be put in itself");
        }
        if let Some(priority) = priority {
            set_any(&mut model, rule, "Priority", Value::Int(priority))?;
        }
        or_fail(model.set_parent(rule, Some(id)))?;
    }
    flush_if_immediate(s);
    nothing()
}

/// From now on the signal of a sheet's or a rule's own rules is fired.
pub(crate) fn watch(s: &Shared, id: InstanceId) {
    let mut told = s.styles.told.borrow_mut();
    told.entry(id)
        .or_insert_with(|| rules_of(&s.model.borrow(), id));
}

/// Queues the signal of each sheet or rule whose own rules, or their order, changed since
/// it was last told: once, however many did.
pub(crate) fn tell_rules(s: &Shared) {
    let mut told = s.styles.told.borrow_mut();
    if told.is_empty() {
        return;
    }
    let mut model = s.model.borrow_mut();
    told.retain(|id, _| model.is_destroyed(*id) == Ok(false));
    for (id, before) in told.iter_mut() {
        let now = rules_of(&model, *id);
        if *before != now {
            *before = now;
            let _ = model.fire(*id, &Signal::named(RULES_CHANGED), &[]);
        }
    }
}

// ----- StyleSheet -----

/// The sheets one derives from, each with the `StyleDerive` that says so, the one that
/// counts least first.
fn derives_of(model: &DataModel, id: InstanceId) -> Vec<(InstanceId, Option<InstanceId>)> {
    let mut found: Vec<_> = model
        .children(id)
        .unwrap_or_default()
        .into_iter()
        .filter(|child| model.is_a(*child, DERIVE) == Ok(true))
        .map(|child| {
            let read = model.read(child);
            (
                read.whole("Priority", 0),
                (child, read.instance_of(SHEET, SHEET)),
            )
        })
        .collect();
    found.sort_by_key(|(priority, _)| *priority);
    found.into_iter().map(|(_, one)| one).collect()
}

/// Whether a sheet is one that another derives from, or that itself.
fn comes_from(model: &DataModel, sheet: InstanceId, other: InstanceId, depth: usize) -> bool {
    sheet == other
        || depth < DEEPEST
            && derives_of(model, sheet)
                .into_iter()
                .filter_map(|(_, from)| from)
                .any(|from| comes_from(model, from, other, depth + 1))
}

fn get_derives(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let derives = derives_of(&s.model.borrow(), id);
    let derives: Vec<Value> = derives
        .into_iter()
        .filter_map(|(_, from)| Some(Value::Instance(Some(from?))))
        .collect();
    Ok(MultiValue::from_iter([list(lua, s, &derives)?]))
}

fn set_derives(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let sheets = instances_arg(s, args, SHEET)?;
    {
        let mut model = s.model.borrow_mut();
        if sheets.iter().any(|from| comes_from(&model, *from, id, 0)) {
            return fail("Call to SetDerives creates a circular derive loop. Ignoring");
        }
        for (old, _) in derives_of(&model, id) {
            or_fail(model.destroy(old))?;
        }
        for (nth, from) in sheets.into_iter().enumerate() {
            let derive = or_fail(model.create(DERIVE))?;
            let name = format!("Derive from {}", or_fail(model.name(from))?);
            set_any(&mut model, derive, "Name", Value::string(name))?;
            set_any(&mut model, derive, SHEET, Value::Instance(Some(from)))?;
            set_any(&mut model, derive, "Priority", Value::Int(nth as i64))?;
            or_fail(model.set_parent(derive, Some(id)))?;
        }
    }
    flush_if_immediate(s);
    nothing()
}

// ----- StyleQuery -----

fn keep_conditions(s: &Shared, query: InstanceId, all: &Named) -> mlua::Result<()> {
    if let Some((_, odd)) = all.iter().find(|(_, value)| to_variant(value).is_none()) {
        return fail(format!("{} is not a supported style type", odd.type_name()));
    }
    or_fail(placewright_gui::set_conditions(
        &mut s.model.borrow_mut(),
        query,
        all,
    ))?;
    flush_if_immediate(s);
    Ok(())
}

fn get_condition(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    let all = conditions(&s.model.borrow(), id);
    named(lua, s, &all, &name)
}

fn set_condition(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    let value = value_of(args.get(2))?;
    let mut all = conditions(&s.model.borrow(), id);
    put(&mut all, &name, value);
    keep_conditions(s, id, &all)?;
    nothing()
}

fn get_conditions(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let all = conditions(&s.model.borrow(), id);
    table(lua, s, &all)
}

fn set_conditions(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    keep_conditions(s, id, &dictionary(args)?)?;
    nothing()
}

// ----- Any instance -----

fn get_styled(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    super::gui::refresh(s);
    let model = s.model.borrow();
    let unknown = || fail(format!("GetStyled(): No such property named `{name}`"));
    if !args.get(2).is_nil() {
        let selector = args.cast_string(2)?;
        let gui = s.gui.gui.borrow();
        let found = match gui.styled_part(&model, id, &selector, &name) {
            Ok(Some(value)) => value,
            Ok(None) => return unknown(),
            Err(why) => return fail(format!("GetStyled: {why}")),
        };
        drop(model);
        return one(lua, s, &found);
    }
    if scriptable(&model, id, &name).is_none() {
        return unknown();
    }
    let styled = s.gui.gui.borrow().styled(&model, id, &name);
    let value = match styled {
        Some(value) => value,
        None => or_fail(model.get(id, &name))?,
    };
    drop(model);
    one(lua, s, &value)
}

/// What the name of the signal of a styled property begins with. No event has a space in
/// its name.
pub(crate) const STYLED: &str = "Styled ";

fn styled_signal(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.cast_string(1)?;
    let model = s.model.borrow();
    if scriptable(&model, id, &name).is_none() {
        return fail(format!("{name} is not a valid property name."));
    }
    let class = or_fail(model.class_name(id))?;
    let classes = model.class_db();
    let stored = match (classes.link(&class, &name), classes.spread(&class, &name)) {
        (Some(link), _) => vec![link.stored.clone()],
        (None, Some(spread)) => spread.over.to_vec(),
        (None, None) => vec![name.as_str().into()],
    };
    let mut watched = s.styles.watched.borrow_mut();
    watched.retain(|id, _| model.is_destroyed(*id) == Ok(false));
    let own = watched.entry(id).or_default();
    if !own.iter().any(|one| one.name == name) {
        own.push(Watched {
            name: name.clone(),
            stored,
        });
    }
    let signal = Signal::named(format!("{STYLED}{name}"));
    let signal = lua.create_userdata(SignalRef { id, signal })?;
    Ok(MultiValue::from_iter([LuaValue::UserData(signal)]))
}

/// Tells of each object whose style says something else of it than when this was last
/// called.
pub(super) fn tell_styled(s: &Shared) {
    let restyled = s.gui.gui.borrow_mut().take_restyled();
    let mut all: Vec<(InstanceId, std::collections::BTreeSet<Rc<str>>)> = Vec::new();
    for (id, names) in restyled {
        match all.iter_mut().find(|(own, _)| *own == id) {
            Some((_, own)) => own.extend(names),
            None => all.push((id, names)),
        }
    }
    for (id, names) in all {
        fire(s, id, INSTANCE_SIGNALS[0], &[]);
        let signals: Vec<String> = {
            let watched = s.styles.watched.borrow();
            let own = watched.get(&id).map_or(&[][..], Vec::as_slice);
            own.iter()
                .filter(|one| one.stored.iter().any(|stored| names.contains(stored)))
                .map(|one| format!("{STYLED}{}", one.name))
                .collect()
        };
        for signal in signals {
            fire(s, id, &signal, &[]);
        }
    }
}
