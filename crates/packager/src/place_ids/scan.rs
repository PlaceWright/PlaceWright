//! What one place's scripts say of the ids of places. The scripts are read once, for
//! this and for the assets, and values are followed by the same [`Follower`].

use std::collections::{BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use placewright_core::{InstanceId, Value};

use super::{check_id, Evidence, How, IdUse, Untold};
use crate::asset_refs::ids;
use crate::scripts::follow::{At, Follower, Origin, Seen, Val, Why};
use crate::scripts::luau::{Goes, Node};
use crate::scripts::words_of;

/// The methods of `TeleportService` whose first argument is a place's id.
const CALLS: [&str; 8] = [
    "Teleport",
    "TeleportAsync",
    "TeleportToPlaceInstance",
    "TeleportToPrivateServer",
    "TeleportToSpawnByName",
    "TeleportPartyAsync",
    "ReserveServer",
    "ReserveServerAsync",
];

/// The smallest number that is taken for a place's id by its name alone: a shorter one
/// is more often a place in a race.
const LEAST_NAMED: u64 = 1_000_000;

/// What a game as a whole is called, which has an id of its own.
const UNIVERSE: [&str; 2] = ["universe", "experience"];

/// The other things a name says an id is of.
const NOT_PLACES: [&str; 9] = [
    "user", "player", "owner", "creator", "group", "badge", "pass", "gamepass", "product",
];

/// How many reasons one teleport is given.
const MOST_REASONS: usize = 2;

/// What a place's scripts say. `all` is every instance of the place.
pub(crate) fn scan(follow: &mut Follower<'_>, all: &[InstanceId]) -> Evidence {
    let mut keys = Vec::new();
    let mut reads_place_id = false;
    for script in follow.scripts {
        let mut hasher = DefaultHasher::new();
        follow
            .model
            .name(script.id)
            .unwrap_or_default()
            .hash(&mut hasher);
        if let Ok(Some(Value::String(source))) = follow.model.set_value(script.id, "Source") {
            source.hash(&mut hasher);
            reads_place_id |= source.contains("PlaceId");
        }
        keys.push(hasher.finish());
    }
    let mut scanner = Scanner {
        follow,
        found: Evidence {
            scripts: keys.iter().copied().collect(),
            ..Evidence::default()
        },
        keys,
        used: HashSet::new(),
    };
    scanner.calls();
    if reads_place_id {
        scanner.comparisons();
    }
    scanner.named(all);
    let mut found = scanner.found;
    let mut seen = HashSet::new();
    found
        .uses
        .retain(|used| seen.insert((used.id, used.how, used.at.clone(), used.names.clone())));
    found.untold.dedup();
    found
}

struct Scanner<'f, 't> {
    follow: &'f mut Follower<'t>,
    found: Evidence,
    /// Each script's hash, by its place in the follower's list.
    keys: Vec<u64>,
    /// Where the numbers taken are written.
    used: HashSet<Origin>,
}

impl Scanner<'_, '_> {
    fn at(&self, at: At) -> String {
        let script = &self.follow.scripts[at.script];
        format!("{}:{}", script.name, self.follow.line(at))
    }

    fn each_expr(&self) -> Vec<At> {
        let scripts = self.follow.scripts.iter().enumerate();
        scripts
            .flat_map(|(script, s)| (0..s.tree.exprs.len()).map(move |expr| At { script, expr }))
            .collect()
    }

    // ----- Teleports -----

    fn calls(&mut self) {
        for at in self.each_expr() {
            if let Some((call, id)) = self.teleport(at) {
                self.call(at, call, id);
            }
        }
    }

    /// The method and the place's id of a call that teleports: `service:Teleport(id)`,
    /// `service.Teleport(service, id)` or `pcall(service.Teleport, service, id)`.
    fn teleport(&mut self, at: At) -> Option<(&'static str, At)> {
        let tree = self.follow.tree(at);
        let of = |expr| At { expr, ..at };
        let known = |name: &str| CALLS.into_iter().find(|&call| call == name);
        let (on, call, id) = match tree.node(at.expr) {
            Node::Method(on, name, args) => (*on, known(name)?, *args.first()?),
            Node::Call(callee, args) => {
                let method = |expr| match tree.node(expr) {
                    Node::Index(on, key) => Some((*on, known(tree.text(*key)?)?)),
                    _ => None,
                };
                if let Some((on, call)) = method(*callee) {
                    (on, call, *args.get(1)?)
                } else {
                    // After what is called come `xpcall`'s handler, `self` and the id.
                    let skips = 2 + usize::from(tree.builtin(*callee) == Some("xpcall"));
                    let first = usize::from(tree.library(*callee) == Some(("task", "delay")));
                    let (on, call) = method(*args.get(first)?)?;
                    (on, call, *args.get(first + skips)?)
                }
            }
            _ => return None,
        };
        self.is_service(of(on)).then_some((call, of(id)))
    }

    /// Whether an expression is `TeleportService`, or is named as it where it cannot be
    /// followed.
    fn is_service(&mut self, at: At) -> bool {
        let seen = self.follow.follow(at, &None);
        let model = self.follow.model;
        if !seen.vals.is_empty() {
            return seen.objects().any(|id| {
                let class = model.class_name(id);
                class.as_deref() == Ok("TeleportService")
            });
        }
        let named = seen.why.iter().any(|why| {
            matches!(why, Why::NoObject(name) | Why::Property(name) | Why::NoField(name)
                if name == "TeleportService")
        });
        named || {
            let path = self.follow.words_of(at);
            let words = words_of(path.rsplit('.').next().unwrap_or_default());
            ["teleport", "service"]
                .iter()
                .all(|word| words.iter().any(|w| w == word))
        }
    }

    fn call(&mut self, at: At, call: &'static str, id: At) {
        let seen = self.follow.follow(id, &None);
        let (some, bad) = self.take(at, How::Teleport(call), &seen);
        let mut why: Vec<String> = seen
            .why
            .iter()
            .filter(|why| **why != Why::ThisPlace)
            .map(Why::to_string)
            .take(MOST_REASONS)
            .collect();
        why.extend(bad);
        if why.is_empty() && !some && !seen.is_this_place() {
            why.push(if seen.vals.is_empty() {
                "the id is never given a value".to_owned()
            } else {
                "what it is given is not a number".to_owned()
            });
        }
        if !why.is_empty() {
            self.found.untold.push(Untold {
                at: self.at(at),
                call,
                why: why.join(", or "),
                some,
            });
        }
    }

    /// Notes each number an expression can be as an id. Whether any is one, and why one
    /// that is not is none.
    fn take(&mut self, at: At, how: How, seen: &Seen) -> (bool, Option<String>) {
        let numbers = seen.vals.iter().filter_map(|val| match val {
            Val::Number {
                origin,
                text,
                guess,
            } => Some((origin.clone(), text.clone(), *guess)),
            _ => None,
        });
        let mut bad = None;
        let mut good = Vec::new();
        for (origin, text, guess) in numbers {
            match check_id(&text) {
                Ok(id) => good.push((origin, id, guess)),
                Err(why) => bad = Some(format!("`{text}` is no id: {why}")),
            }
        }
        // Of a table's, those it says are something else are not meant.
        if good.iter().any(|(from, ..)| !self.is_other(from)) {
            good.retain(|(from, ..)| !self.is_other(from));
        }
        let several = good.iter().any(|(_, id, _)| *id != good[0].1);
        for (origin, id, guess) in &good {
            // Of several, one written where it is given is meant all the same: one from a
            // table may be any of the table's.
            let from_table = match origin {
                Origin::Script(at) => self.follow.root_table(*at).is_some(),
                Origin::Object(..) => false,
            };
            let exact = !guess && !(several && from_table);
            let line = self.at(at);
            self.note(*id, how, line, Some(at.script), origin, exact);
        }
        (!good.is_empty(), bad)
    }

    /// Notes an id. `script` is the one that uses it, `origin` where it is written.
    fn note(
        &mut self,
        id: u64,
        how: How,
        at: String,
        script: Option<usize>,
        origin: &Origin,
        exact: bool,
    ) {
        let names = self.names_of(origin);
        let table = match origin {
            Origin::Script(from) => self.follow.root_table(*from).map(|table| {
                let mut hasher = DefaultHasher::new();
                (self.keys[table.script], table.expr).hash(&mut hasher);
                hasher.finish()
            }),
            Origin::Object(..) => None,
        };
        let script = script.map(|script| self.keys[script]);
        self.used.insert(origin.clone());
        self.found.uses.push(IdUse {
            id,
            how,
            at,
            script,
            names,
            exact,
            table,
        });
    }

    // ----- Comparisons with `game.PlaceId` -----

    fn comparisons(&mut self) {
        for at in self.each_expr() {
            let of = |expr| At { expr, ..at };
            let tree = self.follow.tree(at);
            match tree.node(at.expr) {
                Node::Equal(parts) => {
                    // Most are with `nil` or a word, which no id is.
                    let no_id = |&part: &usize| match tree.node(part) {
                        Node::Plain => true,
                        Node::Text(text) => check_id(text).is_err(),
                        _ => false,
                    };
                    if parts.iter().any(no_id) {
                        continue;
                    }
                    if !parts
                        .iter()
                        .any(|&part| self.follow.is_this_place(of(part)))
                    {
                        continue;
                    }
                    let seen: Vec<_> = parts
                        .iter()
                        .map(|&part| self.follow.follow(of(part), &None))
                        .collect();
                    let own = |seen: &Seen| {
                        let number = |val: &Val| matches!(val, Val::Number { .. });
                        seen.is_this_place() && !seen.vals.iter().any(number)
                    };
                    if !seen.iter().any(|seen| own(seen)) {
                        continue;
                    }
                    for other in seen.iter().filter(|seen| !own(seen)) {
                        self.compared(at, other);
                    }
                }
                // `Places[game.PlaceId]`
                Node::Index(base, key) if !matches!(tree.node(*key), Node::Text(_)) => {
                    if self.follow.is_this_place(of(*key)) {
                        self.listed(at, of(*base), true);
                    }
                }
                // `table.find(places, game.PlaceId)`
                Node::Call(callee, args) if tree.library(*callee) == Some(("table", "find")) => {
                    if let [list, wanted, ..] = args[..] {
                        if self.follow.is_this_place(of(wanted)) {
                            self.listed(at, of(list), false);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Notes what `game.PlaceId` is compared with: one of several is only listed.
    fn compared(&mut self, at: At, seen: &Seen) {
        let ids: BTreeSet<_> = seen
            .vals
            .iter()
            .filter_map(|val| match val {
                Val::Number { text, .. } => check_id(text).ok(),
                _ => None,
            })
            .collect();
        let how = if ids.len() == 1 {
            How::Compared
        } else {
            How::Listed
        };
        self.take(at, how, seen);
    }

    /// Notes the keys, or the values, of a table `game.PlaceId` is looked for in.
    fn listed(&mut self, at: At, table: At, keys: bool) {
        let tables: Vec<_> = self.follow.follow(table, &None).tables().collect();
        let mut seen = Seen::default();
        for table in tables {
            for (key, value) in self.follow.entries(table) {
                if let Some(one) = if keys { key } else { Some(value) } {
                    let one = self.follow.follow(one, &None);
                    seen.vals.extend(one.vals.iter().cloned());
                }
            }
        }
        self.compared(at, &seen);
    }

    // ----- Names beside ids -----

    /// The names a number is kept under, the nearest first: what names it in its own
    /// table, then the names on the way to it.
    fn names_of(&self, origin: &Origin) -> Vec<String> {
        let model = self.follow.model;
        let name = |id| model.name(id).unwrap_or_default().to_string();
        let mut names: Vec<String> = match origin {
            Origin::Object(id, attribute) => {
                let mut names: Vec<String> = attribute.iter().map(|a| a.to_string()).collect();
                names.push(name(*id));
                names.extend(model.parent(*id).ok().flatten().map(name));
                names
            }
            Origin::Script(at) => {
                let mut names = self.follow.names_to(*at);
                names.reverse();
                let beside = self.beside(*at);
                let after = names.len().min(1);
                names.splice(after..after, beside);
                names
            }
        };
        names.retain(|name| !name.is_empty());
        names
    }

    /// Whether a number's own name says it is the id of something other than a place, as
    /// `universeId`, whatever the table it is in is called.
    fn is_other(&self, origin: &Origin) -> bool {
        match origin {
            Origin::Object(_, Some(attribute)) => is_other_id(attribute),
            Origin::Object(id, None) => {
                let name = self.follow.model.name(*id);
                name.is_ok_and(|name| is_other_id(&name))
            }
            Origin::Script(at) => {
                let names = self.follow.names_to(*at);
                let own = names.iter().rev().find(|name| !name.is_empty());
                own.is_some_and(|name| is_other_id(name))
            }
        }
    }

    /// The texts beside a number that name it: `{ Name = "Lobby", Id = 5 }`,
    /// `[5] = "Lobby"` and `[5] = { Name = "Lobby" }`.
    fn beside(&self, at: At) -> Vec<String> {
        let tree = self.follow.tree(at);
        let titles = |table| -> Vec<String> {
            let Node::Table(items) = tree.node(table) else {
                return Vec::new();
            };
            let items = items.iter().filter_map(|(key, value)| {
                let words = words_of(tree.text((*key)?)?);
                let last = words.last()?;
                let names = ["name", "title", "map", "place", "key"].contains(&last.as_str());
                names.then(|| tree.text(*value).map(str::to_owned))?
            });
            items.collect()
        };
        let Goes::Into(table) = tree.exprs[at.expr].goes else {
            return Vec::new();
        };
        let Node::Table(items) = tree.node(table) else {
            return Vec::new();
        };
        match items.iter().find(|(key, _)| *key == Some(at.expr)) {
            Some((_, value)) => match tree.text(*value) {
                Some(text) => vec![text.to_owned()],
                None => titles(*value),
            },
            None => titles(table),
        }
    }

    /// The long numbers kept under a name that says they are places' ids, which nothing
    /// else that was found uses.
    fn named(&mut self, all: &[InstanceId]) {
        for at in self.each_expr() {
            let text = match self.follow.node(at) {
                Node::Number(number) => ids::without_marks(number),
                Node::Text(text) => (*text).to_owned(),
                _ => continue,
            };
            self.name(Origin::Script(at), &text);
        }
        let model = self.follow.model;
        let mut kept = Vec::new();
        for (name, held) in &self.follow.attributes {
            for (id, value) in held {
                kept.push((
                    Origin::Object(*id, Some(name.as_str().into())),
                    value.clone(),
                ));
            }
        }
        for &id in all {
            if model.is_a(id, "ValueBase").unwrap_or(false) {
                let value = model.get(id, "Value").unwrap_or(Value::Nil);
                kept.push((Origin::Object(id, None), value));
            }
        }
        for (origin, value) in kept {
            let text = match value {
                Value::Int(n) => n.to_string(),
                Value::Number(n) => n.to_string(),
                Value::String(text) => text.to_string(),
                _ => continue,
            };
            self.name(origin, &text);
        }
    }

    fn name(&mut self, origin: Origin, text: &str) {
        let Some(id) = check_id(text).ok().filter(|&id| id >= LEAST_NAMED) else {
            return;
        };
        let says_place = |name: &String| {
            let words = words_of(name);
            words
                .iter()
                .any(|word| word == "place" || word == "placeid")
        };
        if self.used.contains(&origin)
            || !self.names_of(&origin).iter().any(says_place)
            || self.is_other(&origin)
        {
            return;
        }
        let (at, script) = match &origin {
            Origin::Script(at) => (self.at(*at), Some(at.script)),
            Origin::Object(object, field) => {
                let name = self.follow.model.full_name(*object).unwrap_or_default();
                let field = field.as_deref().unwrap_or("Value");
                (format!("{name}.{field}"), None)
            }
        };
        self.note(id, How::Named, at, script, &origin, false);
    }
}

/// Whether a name says its number is the id of something other than a place: `groupId`,
/// `VIP_BADGE_ID`, `experience`. `gameId` is a universe's, as `game.GameId` is, but
/// `LOBBY_GAME_ID` may well be a place's.
fn is_other_id(name: &str) -> bool {
    let mut words = words_of(name);
    if words
        .iter()
        .any(|word| word == "place" || word == "placeid")
    {
        return false;
    }
    let Some(last) = words.pop() else {
        return false;
    };
    let of = match last.strip_suffix("id") {
        Some("") => words.pop().unwrap_or_default(),
        Some(of) => of.to_owned(),
        None => return words.is_empty() && UNIVERSE.contains(&last.as_str()),
    };
    let of = of.as_str();
    UNIVERSE.contains(&of) || NOT_PLACES.contains(&of) || (of == "game" && words.is_empty())
}
