//! Style sheets: which rules each object matches, and what they make of it.
//!
//! A `StyleLink` links a `StyleSheet` to what it is in. Each `StyleRule` of the sheet, and
//! of those it derives from, says values for the properties of what its selector matches,
//! and may give it components that are there only in the style. A value may name a token,
//! which is an attribute of a sheet or a rule.
//!
//! ```text
//! list     = chain { "," chain }
//! chain    = [ step ] compound { step compound }
//! step     = ">" | ">>" | "::"
//! compound = filter { filter }
//! filter   = Class | "." Tag | "#" Name | ":" State | "@" Query
//! ```

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_classdata::attributes_of;
use placewright_classdata::kept::{
    read_kept, read_transitions, write_kept, write_transitions, MORE_ATTRIBUTES,
};
use placewright_core::tween::TweenInfo;
use placewright_core::{DataModel, InstanceId, Styled, Value};

/// How deep tokens that name tokens, and sheets that derive from sheets, are followed.
const DEEPEST: usize = 16;

/// The property that holds the conditions of a `StyleQuery`.
const HELD_CONDITIONS: &str = "ConditionsSerialize";

/// The property that holds the transitions of a `StyleRule`.
const HELD_TRANSITIONS: &str = "PropertyTransitionsSerialize";

/// The name a rule's default transition is under.
pub const EVERY: &str = "*";

/// The conditions of a `StyleQuery`.
const CONDITIONS: [&str; 9] = [
    "MinSize",
    "MaxSize",
    "MinAspectRatio",
    "MaxAspectRatio",
    "AspectRatioRange",
    "PreferredInput",
    "PreferredTextSize",
    "ReducedMotionEnabled",
    "ViewportDisplaySize",
];

/// What of the player's device and settings a style may go by. The host says it, but for
/// the size of the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surroundings {
    /// The number of the `PreferredInput`.
    pub input: u32,
    /// The number of the `PreferredTextSize`.
    pub text_size: u32,
    pub reduced_motion: bool,
}

impl Default for Surroundings {
    fn default() -> Self {
        Surroundings {
            input: 0,
            text_size: 1,
            reduced_motion: false,
        }
    }
}

/// How something stands to what the part of a selector before it matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// It is the same thing.
    Same,
    Child,
    Within,
    /// A component that only the style gives it.
    Made,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Filter {
    Class(Rc<str>),
    Tag(Rc<str>),
    Name(Rc<str>),
    State(u32),
    Query(Rc<str>),
}

type Chain = Vec<(Step, Vec<Filter>)>;

/// The chains of a selector, or what is wrong with it.
fn read_selector(text: &str) -> Result<Vec<Chain>, String> {
    text.split(',').map(read_chain).collect()
}

/// What `StyleRule.SelectorError` says of a selector: nothing if it is sound.
pub fn selector_error(selector: &str) -> String {
    read_selector(selector).err().unwrap_or_default()
}

/// The component of an object's style that a selector such as `::UICorner` names, or why
/// there is none.
pub(crate) fn made_by<'a>(dress: &'a Dress, selector: &str) -> Result<&'a Made, String> {
    let chain = read_chain(selector)?;
    let mut within = &dress.made;
    let mut found = None;
    for (step, filters) in &chain {
        let of = |filter: &Filter| match filter {
            Filter::Class(class) => Some(class.clone()),
            _ => None,
        };
        let class = filters.iter().find_map(of).unwrap_or_default();
        let name = named(filters).and_then(|(name, _)| name);
        let same = |one: &&Made| one.own.class.as_ref() == Some(&class) && one.name == name;
        let made = within.iter().find(same).filter(|_| *step == Step::Made);
        let Some(made) = made else {
            return Err(format!(
                "Selector segment '{class}' not found (pseudo-instance does not exist)"
            ));
        };
        within = &made.inner;
        found = Some(made);
    }
    found.ok_or_else(|| format!("\"{selector}\": the selector is not finished"))
}

fn read_chain(text: &str) -> Result<Chain, String> {
    let mut rest = text.trim();
    let mut chain: Chain = Vec::new();
    let mut step = None;
    while !rest.is_empty() {
        let next = [(">>", Step::Within), (">", Step::Child), ("::", Step::Made)]
            .into_iter()
            .find_map(|(sign, step)| Some((rest.strip_prefix(sign)?, step)));
        if let Some((after, next)) = next {
            if step.is_some() {
                return Err(format!("\"{}\": two combinators in a row", text.trim()));
            }
            step = Some(next);
            rest = after.trim_start();
            continue;
        }
        let sign = rest.chars().next().filter(|c| ".#:@".contains(*c));
        let word = &rest[sign.map_or(0, char::len_utf8)..];
        let end = word
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-')))
            .unwrap_or(word.len());
        let (word, after) = word.split_at(end);
        if word.is_empty() {
            let wrong = rest.chars().next().unwrap_or(' ');
            return Err(format!("\"{}\": unexpected '{wrong}'", text.trim()));
        }
        let filter = match sign {
            Some('.') => Filter::Tag(word.into()),
            Some('#') => Filter::Name(word.into()),
            Some('@') => Filter::Query(word.into()),
            Some(_) => Filter::State(match word {
                "Idle" => 0,
                "Hover" => 1,
                "Press" => 2,
                "NonInteractable" => 3,
                _ => return Err(format!("\"{word}\" is not a GuiState")),
            }),
            None => Filter::Class(word.into()),
        };
        match (step.take(), chain.last_mut()) {
            (None, Some((_, compound))) => compound.push(filter),
            (step, _) => chain.push((step.unwrap_or(Step::Same), vec![filter])),
        }
        rest = after.trim_start();
    }
    if step.is_some() || chain.is_empty() {
        return Err(format!("\"{}\": the selector is not finished", text.trim()));
    }
    let made = chain.iter().position(|(step, _)| *step == Step::Made);
    if made.is_some_and(|at| chain[at..].iter().any(|(step, _)| *step != Step::Made)) {
        return Err(format!(
            "\"{}\": what a style makes holds only what a style makes",
            text.trim()
        ));
    }
    Ok(chain)
}

/// A rule's chain as one within the rule it is in. A state, a query or a component goes
/// on from what that rule matches; a class, a tag or a name is something in it.
fn nested(outer: &Chain, inner: &Chain) -> Chain {
    let mut chain = outer.clone();
    let mut parts = inner.iter();
    if let Some((step, filters)) = parts.next() {
        let goes_on = matches!(filters.first(), Some(Filter::State(_) | Filter::Query(_)));
        match (step, chain.last_mut()) {
            (Step::Same, Some((_, last))) if goes_on => last.extend(filters.iter().cloned()),
            (Step::Same, Some(_)) => chain.push((Step::Within, filters.clone())),
            _ => chain.push((*step, filters.clone())),
        }
    }
    chain.extend(parts.cloned());
    chain
}

type Named = Vec<(Rc<str>, Value)>;

/// The values some property of this instance holds as bytes, by name.
fn held(
    model: &DataModel,
    id: InstanceId,
    property: &str,
    read: fn(&[u8]) -> Option<Named>,
) -> Named {
    match model.set_value(id, property) {
        Ok(Some(Value::Bytes(bytes))) => read(bytes).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Puts a value in a list under a name, or takes away what is there. The list stays in
/// the order of its names.
fn put(list: &mut Vec<(Rc<str>, Value)>, name: &str, value: Value) {
    list.retain(|(held, _)| **held != *name);
    if value != Value::Nil {
        list.push((name.into(), value));
        list.sort_by(|(a, _), (b, _)| a.cmp(b));
    }
}

/// The conditions of a `StyleQuery`: `GetConditions`, and `GetCondition` for one.
pub fn conditions(model: &DataModel, query: InstanceId) -> Vec<(Rc<str>, Value)> {
    held(model, query, HELD_CONDITIONS, read_kept)
}

/// Sets all the conditions of a `StyleQuery`: `SetConditions`.
pub fn set_conditions(
    model: &mut DataModel,
    query: InstanceId,
    conditions: &[(Rc<str>, Value)],
) -> Result<(), placewright_core::Error> {
    let bytes = Value::Bytes(write_kept(conditions).into());
    model.set_unchecked(query, HELD_CONDITIONS, bytes)
}

/// Sets one condition, or takes it away with `Nil`: `SetCondition`.
pub fn set_condition(
    model: &mut DataModel,
    query: InstanceId,
    name: &str,
    value: Value,
) -> Result<(), placewright_core::Error> {
    let mut all = conditions(model, query);
    put(&mut all, name, value);
    set_conditions(model, query, &all)
}

/// The transitions of a `StyleRule`, each a `TweenInfo` or the text of a token, with the
/// default under [`EVERY`]: `GetPropertyTransitions`, and `GetDefaultPropertyTransition`
/// for that one.
pub fn transitions(model: &DataModel, rule: InstanceId) -> Vec<(Rc<str>, Value)> {
    held(model, rule, HELD_TRANSITIONS, read_transitions)
}

/// Sets all the transitions of a `StyleRule`: `SetPropertyTransitions`. What is neither a
/// `TweenInfo` nor text is left out.
pub fn set_transitions(
    model: &mut DataModel,
    rule: InstanceId,
    transitions: &[(Rc<str>, Value)],
) -> Result<(), placewright_core::Error> {
    let sound = |value: &Value| matches!(value, Value::TweenInfo(_) | Value::String(_));
    let kept: Vec<(Rc<str>, Value)> = transitions
        .iter()
        .filter(|(_, value)| sound(value))
        .cloned()
        .collect();
    let bytes = Value::Bytes(write_transitions(&kept).into());
    model.set_unchecked(rule, HELD_TRANSITIONS, bytes)
}

/// Sets the transition of one property, or takes it away with `Nil`:
/// `SetPropertyTransition`, and `SetDefaultPropertyTransition` with [`EVERY`].
pub fn set_transition(
    model: &mut DataModel,
    rule: InstanceId,
    property: &str,
    value: Value,
) -> Result<(), placewright_core::Error> {
    let mut all = transitions(model, rule);
    put(&mut all, property, value);
    set_transitions(model, rule, &all)
}

struct Rule {
    chain: Chain,
    values: Rc<[(Rc<str>, Value)]>,
    eases: Rc<[(Rc<str>, Value)]>,
    /// What tokens are looked for in, the nearest first.
    scopes: Rc<[InstanceId]>,
}

/// One sheet with all it derives from, its rules in the order they count: the last that
/// says something of a property wins.
pub(crate) struct Sheet {
    rules: Vec<Rule>,
}

/// What of an object the filters go by.
pub(crate) struct Seen {
    pub id: InstanceId,
    /// The number of its `GuiState`.
    pub state: u32,
    pub size: [f32; 2],
}

/// What rules make of one object.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Dress {
    pub own: Styled,
    pub made: Vec<Made>,
    pub eases: Eases,
}

/// How the properties of one thing turn into others, by the names of stored properties,
/// with the default under [`EVERY`].
pub(crate) type Eases = BTreeMap<Rc<str>, TweenInfo>;

/// A component that is there only in the style.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Made {
    pub name: Option<Rc<str>>,
    pub own: Styled,
    pub inner: Vec<Made>,
    pub eases: Eases,
}

/// The sheet a link of this instance's own names.
pub(crate) fn linked(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let links = model.children(id).unwrap_or_default().into_iter();
    links
        .filter(|link| model.is_a(*link, "StyleLink") == Ok(true))
        .find_map(|link| model.read(link).instance_of("StyleSheet", "StyleSheet"))
}

/// The sheets this one derives from, the one that counts least first.
fn derives(model: &DataModel, sheet: InstanceId) -> Vec<InstanceId> {
    let mut found: Vec<(i64, InstanceId)> = model
        .children(sheet)
        .unwrap_or_default()
        .into_iter()
        .map(|id| model.read(id))
        .filter(|read| read.is("StyleDerive"))
        .filter_map(|read| {
            let from = read.instance_of("StyleSheet", "StyleSheet")?;
            Some((read.whole("Priority", 0), from))
        })
        .collect();
    found.sort_by_key(|(priority, _)| *priority);
    found.into_iter().map(|(_, id)| id).collect()
}

impl Sheet {
    pub(crate) fn read(model: &mut DataModel, id: InstanceId) -> Sheet {
        // Every sheet it is made of, the one that counts least first.
        let mut sheets = Vec::new();
        gather(model, id, 0, &mut sheets);
        let mut nearest = sheets.clone();
        nearest.reverse();
        let mut rules: Vec<(i64, Rule)> = Vec::new();
        for sheet in sheets {
            add_rules(model, sheet, &[], &nearest, 0, &mut rules);
        }
        rules.sort_by_key(|(priority, _)| *priority);
        Sheet {
            rules: rules.into_iter().map(|(_, rule)| rule).collect(),
        }
    }

    /// Whether any of its rules may go by how large something is.
    pub(crate) fn asks(&self) -> bool {
        let is_query =
            |filter: &Filter| matches!(filter, Filter::Class(class) if &**class == "StyleQuery");
        let mut links = self.rules.iter().flat_map(|rule| &rule.chain);
        links.any(|(_, filters)| filters.iter().any(is_query))
    }

    /// What the rules make of something. `above` is what it is in, itself last.
    pub(crate) fn dress(&self, model: &DataModel, above: &[Seen], place: &Place) -> Dress {
        let mut dress = Dress::default();
        let Some(own) = above.last() else {
            return dress;
        };
        let Ok(class) = model.class_name(own.id) else {
            return dress;
        };
        // Whether a query a style makes holds is known before what goes by it.
        let mut held: Vec<Vec<Rc<str>>> = vec![Vec::new(); above.len()];
        for (at, held) in held.iter_mut().enumerate() {
            let mut queries: BTreeMap<Rc<str>, Styled> = BTreeMap::new();
            for rule in &self.rules {
                let made = rule.chain.iter().position(|(step, _)| *step == Step::Made);
                let Some(made) = made.filter(|made| made + 1 == rule.chain.len()) else {
                    continue;
                };
                let Some((name, true)) = named(&rule.chain[made].1) else {
                    continue;
                };
                if matches(model, &rule.chain[..made], &above[..=at], &[], place) {
                    let query = queries.entry(name.unwrap_or_default()).or_default();
                    rule.give(model, "StyleQuery", query, &mut Eases::new());
                }
            }
            let holds = |query: &Styled| {
                let said = |name: &str| query.values.get(name).cloned();
                conditions_hold(&said, above[at].size, place)
            };
            held.extend(
                queries
                    .into_iter()
                    .filter(|(_, query)| holds(query))
                    .map(|(name, _)| name),
            );
        }
        for rule in &self.rules {
            let made = rule.chain.iter().position(|(step, _)| *step == Step::Made);
            let (host, made) = rule.chain.split_at(made.unwrap_or(rule.chain.len()));
            if !matches(model, host, above, &held, place) {
                continue;
            }
            if made.is_empty() {
                rule.give(model, &class, &mut dress.own, &mut dress.eases);
                continue;
            }
            let mut within = &mut dress.made;
            for (depth, (_, filters)) in made.iter().enumerate() {
                let class = filters.iter().find_map(|filter| match filter {
                    Filter::Class(class) => Some(class.clone()),
                    _ => None,
                });
                let Some(class) = class.filter(|class| &**class != "StyleQuery") else {
                    break;
                };
                let name = named(filters).and_then(|(name, _)| name);
                let same = |one: &Made| one.own.class.as_ref() == Some(&class) && one.name == name;
                let at = within.iter().position(same).unwrap_or_else(|| {
                    within.push(Made {
                        name,
                        own: Styled {
                            class: Some(class.clone()),
                            ..Styled::default()
                        },
                        ..Made::default()
                    });
                    within.len() - 1
                });
                let one = &mut within[at];
                if depth + 1 == made.len() {
                    rule.give(model, &class, &mut one.own, &mut one.eases);
                }
                within = &mut one.inner;
            }
        }
        dress
    }
}

/// The name a compound gives, and whether it is of a `StyleQuery`.
fn named(filters: &[Filter]) -> Option<(Option<Rc<str>>, bool)> {
    let name = filters.iter().find_map(|filter| match filter {
        Filter::Name(name) => Some(name.clone()),
        _ => None,
    });
    let query = filters
        .iter()
        .any(|filter| matches!(filter, Filter::Class(class) if &**class == "StyleQuery"));
    Some((name, query))
}

fn gather(model: &DataModel, sheet: InstanceId, depth: usize, found: &mut Vec<InstanceId>) {
    if depth < DEEPEST {
        for from in derives(model, sheet) {
            gather(model, from, depth + 1, found);
        }
    }
    // One reached by two ways counts where it counts most.
    found.retain(|one| *one != sheet);
    found.push(sheet);
}

fn add_rules(
    model: &mut DataModel,
    parent: InstanceId,
    outer: &[Chain],
    scopes: &[InstanceId],
    depth: usize,
    found: &mut Vec<(i64, Rule)>,
) {
    for id in model.children(parent).unwrap_or_default() {
        if model.is_a(id, "StyleRule") != Ok(true) || depth > DEEPEST {
            continue;
        }
        let read = model.read(id);
        let selector = read.text("Selector").unwrap_or_default();
        let priority = read.whole("Priority", 0);
        let said = read.value("Properties").unwrap_or(Value::Nil);
        let values: Rc<[(Rc<str>, Value)]> = attributes_of(&said).into();
        let eases: Rc<[(Rc<str>, Value)]> = transitions(model, id).into();
        let mut own = vec![id];
        own.extend(scopes);
        let own: Rc<[InstanceId]> = own.into();
        // One still being made is no mistake.
        let chains = if selector.is_empty() {
            Ok(Vec::new())
        } else {
            read_selector(&selector)
        };
        let error = Value::string(chains.as_ref().err().map_or("", String::as_str));
        if model.get(id, "SelectorError").as_ref() != Ok(&error) {
            let _ = model.set_unchecked(id, "SelectorError", error);
        }
        let chains = chains.unwrap_or_default();
        let chains: Vec<Chain> = if outer.is_empty() {
            chains
        } else {
            let pairs = outer
                .iter()
                .flat_map(|outer| chains.iter().map(move |inner| nested(outer, inner)));
            pairs.collect()
        };
        found.extend(chains.iter().map(|chain| {
            let rule = Rule {
                chain: chain.clone(),
                values: values.clone(),
                eases: eases.clone(),
                scopes: own.clone(),
            };
            (priority, rule)
        }));
        if !chains.is_empty() {
            add_rules(model, id, &chains, &own, depth + 1, found);
        }
    }
}

impl Rule {
    /// Gives what the rule says of the properties of a class, and of how they change.
    fn give(&self, model: &DataModel, class: &str, to: &mut Styled, eases: &mut Eases) {
        let classes = model.class_db();
        for (name, said) in self.eases.iter() {
            let Some(Value::TweenInfo(info)) = self.worth(model, said) else {
                continue;
            };
            match (classes.spread(class, name), classes.link(class, name)) {
                (Some(spread), _) => {
                    eases.extend(spread.over.iter().map(|one| (one.clone(), info)));
                }
                (None, Some(link)) => {
                    eases.insert(link.stored.clone(), info);
                }
                (None, None) => {
                    eases.insert(name.clone(), info);
                }
            }
        }
        for (name, said) in self.values.iter() {
            let Some(value) = self.worth(model, said) else {
                continue;
            };
            let Some(info) = classes.property(class, name) else {
                continue;
            };
            let Ok(value) = info.value_type.coerce(value) else {
                continue;
            };
            if let Some(spread) = classes.spread(class, name) {
                for one in &spread.over {
                    to.values.insert(one.clone(), value.clone());
                }
                continue;
            }
            let Some(link) = classes.link(class, name) else {
                to.values.insert(name.clone(), value);
                continue;
            };
            let value = match link.view(name) {
                Some(view) => {
                    let before = to.values.get(&link.stored);
                    let before = before.or_else(|| classes.default(class, &link.stored));
                    (view.set)(before.unwrap_or(&Value::Nil), value)
                }
                None => match link.normalize {
                    Some(normalize) => normalize(value),
                    None => Some(value),
                },
            };
            if let Some(value) = value {
                to.values.insert(link.stored.clone(), value);
            }
        }
    }

    /// A value, or what the token it names is worth. None for a token nothing gives.
    fn worth(&self, model: &DataModel, said: &Value) -> Option<Value> {
        let mut value = said.clone();
        for _ in 0..DEEPEST {
            let token = match &value {
                Value::String(text) => text.strip_prefix('$').map(Rc::<str>::from),
                _ => None,
            };
            let Some(token) = token else {
                return Some(value);
            };
            value = self.scopes.iter().find_map(|scope| {
                let known = model.set_value(*scope, "Attributes").ok()?;
                let mut known = known.map(attributes_of).unwrap_or_default();
                known.extend(held(model, *scope, MORE_ATTRIBUTES, read_kept));
                let mut known = known.into_iter();
                known.find_map(|(name, value)| (name == token).then_some(value))
            })?;
        }
        None
    }
}

/// What a style may go by that is no object's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub around: Surroundings,
    /// The number of the `DisplaySize`.
    pub display: u32,
}

/// Whether a chain matches the last of `above`, which holds the ones before it. `held`
/// has the queries of the style's own that hold for each.
fn matches(
    model: &DataModel,
    chain: &[(Step, Vec<Filter>)],
    above: &[Seen],
    held: &[Vec<Rc<str>>],
    place: &Place,
) -> bool {
    let Some(((step, filters), rest)) = chain.split_last() else {
        // Nothing before what the style makes: any object.
        return above
            .last()
            .is_some_and(|own| model.is_a(own.id, "GuiObject") == Ok(true));
    };
    let Some((own, outer)) = above.split_last() else {
        return false;
    };
    let queries = held.get(outer.len()).map_or(&[][..], Vec::as_slice);
    let passes = |filter: &Filter| match filter {
        Filter::Class(class) => model.is_a(own.id, class) == Ok(true),
        Filter::Tag(tag) => model.tags(own.id).is_ok_and(|tags| tags.has(tag)),
        Filter::Name(name) => model.name(own.id).is_ok_and(|own| *own == **name),
        Filter::State(state) => own.state == *state,
        Filter::Query(name) => {
            queries.contains(name) || built_in(name, place) || {
                let inner = model.children(own.id).unwrap_or_default();
                inner.into_iter().any(|id| {
                    model.is_a(id, "StyleQuery") == Ok(true)
                        && model.name(id).is_ok_and(|own| *own == **name)
                        && query_holds(model, id, own.size, place)
                })
            }
        }
    };
    if !filters.iter().all(passes) {
        return false;
    }
    match (rest.is_empty(), step) {
        (true, Step::Same) => true,
        (true, _) => !outer.is_empty(),
        (false, Step::Within) => {
            (1..=outer.len()).any(|to| matches(model, rest, &outer[..to], held, place))
        }
        (false, _) => matches(model, rest, outer, held, place),
    }
}

/// Whether the conditions of a `StyleQuery` in the tree hold for what it is in.
pub(crate) fn query_holds(
    model: &DataModel,
    id: InstanceId,
    size: [f32; 2],
    place: &Place,
) -> bool {
    let all = conditions(model, id);
    let said = |name: &str| {
        let kept = all.iter().find(|(held, _)| **held == *name);
        match kept {
            Some((_, value)) => Some(value.clone()),
            None => model.set_value(id, name).ok().flatten().cloned(),
        }
    };
    conditions_hold(&said, size, place)
}

fn conditions_hold(
    said: &dyn Fn(&str) -> Option<Value>,
    [wide, high]: [f32; 2],
    place: &Place,
) -> bool {
    let ratio = wide / high.max(f32::EPSILON);
    CONDITIONS
        .iter()
        .filter_map(|name| Some((*name, said(name)?)))
        .all(|(name, value)| match (name, value) {
            ("MinSize", Value::Vector2(least)) => wide >= least[0] && high >= least[1],
            ("MaxSize", Value::Vector2(most)) => wide < most[0] && high < most[1],
            ("MinAspectRatio", Value::Number(least)) => ratio >= least as f32,
            ("MaxAspectRatio", Value::Number(most)) => ratio < most as f32,
            ("AspectRatioRange", Value::NumberRange(range)) => {
                ratio >= range.min && ratio < range.max
            }
            ("PreferredInput", Value::Enum(item)) => item.value == place.around.input,
            ("PreferredTextSize", Value::Enum(item)) => item.value == place.around.text_size,
            ("ReducedMotionEnabled", Value::Bool(on)) => on == place.around.reduced_motion,
            ("ViewportDisplaySize", Value::Enum(item)) => item.value == place.display,
            _ => true,
        })
}

/// Whether the query is one of those every style has, and holds.
fn built_in(name: &str, place: &Place) -> bool {
    let around = &place.around;
    fn item(names: &[&'static str], at: u32) -> &'static str {
        names.get(at as usize).copied().unwrap_or_default()
    }
    let sets = [
        (
            "ReducedMotionEnabled",
            item(&["False", "True"], around.reduced_motion.into()),
        ),
        (
            "PreferredInput",
            item(
                &["KeyboardAndMouse", "Gamepad", "Touch", "MicroGamepad"],
                around.input,
            ),
        ),
        (
            "PreferredTextSize",
            item(
                &["", "Medium", "Large", "Larger", "Largest"],
                around.text_size,
            ),
        ),
        (
            "ViewportDisplaySize",
            item(&["Small", "Medium", "Large"], place.display),
        ),
    ];
    sets.iter()
        .any(|(set, now)| !now.is_empty() && name.strip_prefix(set) == Some(*now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selector_is_read_or_says_what_is_wrong() {
        let read = |text: &str| read_selector(text).unwrap();
        assert_eq!(read("Frame.A, #B").len(), 2);
        let chain = &read(".Menu > ImageLabel.Blue:Hover >> #Name")[0];
        let steps: Vec<Step> = chain.iter().map(|(step, _)| *step).collect();
        assert_eq!(steps, [Step::Same, Step::Child, Step::Within]);
        assert_eq!(chain[1].1.len(), 3);
        let made = &read("Frame::UIStroke #Outer::UIGradient")[0];
        assert_eq!(made[1].1.len(), 2);
        assert_eq!(made.len(), 3);
        for wrong in ["", "Frame >", "Frame > > A", "Frame:Over", "Frame!", "A,,B"] {
            assert_ne!(selector_error(wrong), "", "{wrong}");
        }
        assert_ne!(selector_error("Frame::UICorner > Frame"), "");
        assert_eq!(selector_error("@Wide Frame > TextButton"), "");
    }

    #[test]
    fn a_rule_in_a_rule_goes_on_from_it() {
        let chain = |text: &str| read_selector(text).unwrap().remove(0);
        let outer = chain("Frame");
        let both = |inner: &str| nested(&outer, &chain(inner));
        assert_eq!(both(":Hover"), chain("Frame:Hover"));
        assert_eq!(both("::UICorner"), chain("Frame::UICorner"));
        assert_eq!(both("> TextButton"), chain("Frame > TextButton"));
        assert_eq!(both("TextButton"), chain("Frame >> TextButton"));
        assert_eq!(both("@Wide Frame > .A"), chain("Frame@Wide Frame > .A"));
    }
}
