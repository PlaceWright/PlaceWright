//! Finds the assets a place's scripts name, by reading their source. Nothing is run.
//! The ids of places they name are found from the same reading, by [`crate::place_ids`].
//!
//! - A reference written out in a string, as `"rbxassetid://123"`, is sure.
//! - Where a reference's id is joined to it, as `"rbxassetid://" .. id`, what the id can
//!   be is [followed](crate::scripts::follow) back to where it is written: a variable, a table, a
//!   module, an object of the place. What is found is sure; where some or all of it
//!   cannot be told, the line is given with why.
//! - A number with no prefix is only taken where the words round it say it is an asset:
//!   given to a call that loads one (`LoadAsset(123)`), set to a property that holds one
//!   (`SoundId = 1234567`), or kept under a name that says so when a join could not be
//!   followed. It is marked possible.
//! - So is a number of 14 or 15 digits, as long as the ids given now, wherever it is
//!   written, unless its name says it is something else. Any other number is not an asset.
//!
//! Every number passes [`ids::check`]; one that fails is given with why.
//!
//! - A file of the assets folder is named by its path, as `"asset://images/door.png"`: a
//!   string that is that and nothing else is one path, spaces and all. Pieces put together
//!   that are each written out are one too. Where a piece is only known as the game runs,
//!   the line is given: every file of the folder is in the packs, so it is found all the
//!   same.

pub(crate) mod follow;
pub(crate) mod luau;
pub mod paths;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};

use placewright_pack::ids::{Thumbnail, PERSON};

use crate::asset_refs::defaults::stands_for;
use crate::asset_refs::ids::{self, Refusal, Sure};
use crate::asset_refs::references::{self, AssetKind};
use crate::place_ids::{Evidence, How};
use crate::scripts::follow::{
    gives_module, loaded_by, At, Env, Follower, Origin, Script, Val, Why,
};
use crate::scripts::luau::{Node, Source};

/// Where an id is written.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Spot {
    /// The script, or the object that keeps it.
    pub object: InstanceId,
    /// The line, from 1, in a script.
    pub line: Option<usize>,
    /// The attribute, or `Value`, in an object.
    pub field: Option<Rc<str>>,
}

/// An asset a script names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub spot: Spot,
    /// The reference as written or as the script makes it, or `rbxassetid://` and the
    /// number.
    pub reference: String,
    /// What it is, when its use says.
    pub kind: Option<AssetKind>,
    /// Whether it is only a number that may be an asset's id.
    pub possible: bool,
    /// How it was found, when it is not a whole reference: ``from table `Ids`, joined at
    /// line 9``.
    pub via: Option<String>,
}

/// A line that makes a reference whose id, or some of whose ids, cannot be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub script: InstanceId,
    pub line: usize,
    pub why: String,
    /// Whether some of its ids were found.
    pub some: bool,
    /// Whether it makes the path of a file of the assets folder, and no id.
    pub path: bool,
}

/// A number that was looked at as an id and is not taken for one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub spot: Spot,
    pub number: String,
    pub why: Refusal,
}

/// What a place's scripts name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// By where each is written, scripts in the tree's order.
    pub found: Vec<Found>,
    pub made: Vec<Made>,
    pub refused: Vec<Refused>,
}

/// More than one in this many of the values a table gives a join being no ids is taken
/// to mean that it is not a table of ids.
const BAD_SHARE: usize = 4;

/// Whether an instance is a script of any of the three classes.
pub fn is_script(model: &DataModel, id: InstanceId) -> bool {
    matches!(
        model.class_name(id).as_deref(),
        Ok("Script" | "LocalScript" | "ModuleScript")
    )
}

/// What a place's scripts say: the assets they name, the ids of places, what they sell, and
/// what they keep and send of players.
pub type Said = (
    Scan,
    Evidence,
    crate::purchases::Evidence,
    crate::store_page::Keeps,
);

pub fn scan(model: &DataModel) -> Said {
    let all = model.descendants(model.root()).unwrap_or_default();
    let mut scripts = Vec::new();
    for &id in &all {
        let source = model.set_value(id, "Source");
        if let (true, Ok(Some(Value::String(source)))) = (is_script(model, id), source) {
            scripts.push(Script {
                id,
                name: model.full_name(id).unwrap_or_default(),
                tree: luau::parse(source),
            });
        }
    }
    let mut scanner = Scanner {
        follow: Follower::new(model, &scripts),
        scripts: &scripts,
        scan: Scan::default(),
        taken: HashMap::new(),
        kinds: HashMap::new(),
        used: HashSet::new(),
        lost: BTreeSet::new(),
    };
    scanner.joins();
    scanner.properties();
    scanner.texts();
    scanner.named_like_assets();
    scanner.objects(&all);
    let places = crate::place_ids::scan(&mut scanner.follow, &all);
    let purchases = crate::purchases::scan(&mut scanner.follow, &all);
    let mut keeps = crate::store_page::scan(&mut scanner.follow);
    scanner.long_as_ids(&places, &purchases);
    if keeps.saves {
        // Last, as it follows what the others take for unknown.
        crate::player_keys::scan(&mut scanner.follow, &mut keeps);
    }
    let mut scan = scanner.scan;
    // One way of using a number may refuse it and another take it.
    let taken: HashSet<_> = scan.found.iter().map(|found| found.spot.clone()).collect();
    scan.refused.retain(|refused| {
        let id = refused.number.parse().unwrap_or(0);
        !taken.contains(&refused.spot)
            || !scan.found.iter().any(|found| {
                found.spot == refused.spot && references::asset_id(&found.reference) == Some(id)
            })
    });
    let order: HashMap<_, _> = all.iter().enumerate().map(|(n, &id)| (id, n)).collect();
    let place = |spot: &Spot| (order.get(&spot.object).copied(), spot.line);
    scan.found.sort_by_key(|found| place(&found.spot));
    scan.refused.sort_by_key(|refused| place(&refused.spot));
    scan.made
        .sort_by_key(|made| (order.get(&made.script).copied(), made.line));
    scan.made.dedup();
    (scan, places, purchases, keeps)
}

struct Scanner<'t> {
    follow: Follower<'t>,
    scripts: &'t [Script<'t>],
    scan: Scan,
    /// Where each number taken is, with the ways it was: places in [`Scan::found`].
    taken: HashMap<Origin, Vec<usize>>,
    /// What the whole references in strings are, by the properties they come to.
    kinds: HashMap<At, AssetKind>,
    /// The strings a join's prefix is in.
    used: HashSet<At>,
    /// The scripts with a join nothing was found for.
    lost: BTreeSet<usize>,
}

/// Where and how numbers are used as ids.
struct Usage {
    /// Where the number is joined, set or given.
    at: At,
    /// `joined`, ``set to `SoundId` ``.
    how: String,
    /// What comes before the id in the reference and after it.
    before: String,
    after: String,
    /// The value is the number itself, with nothing followed.
    direct: bool,
    /// How sure it is that a number is meant as an id, and whether to mark it.
    sure: Sure,
    possible: bool,
}

/// Each number found, with what it is used as.
type Numbers = BTreeMap<(Origin, Rc<str>, bool), BTreeSet<Option<AssetKind>>>;

const PREFIX: &str = "rbxassetid://";

impl<'t> Scanner<'t> {
    fn each_expr(&self) -> impl Iterator<Item = At> + 't {
        let scripts = self.scripts;
        scripts
            .iter()
            .enumerate()
            .flat_map(|(script, s)| (0..s.tree.exprs.len()).map(move |expr| At { script, expr }))
    }

    fn spot(&self, origin: &Origin) -> Spot {
        match origin {
            Origin::Script(at) => Spot {
                object: self.scripts[at.script].id,
                line: Some(self.follow.line(*at)),
                field: None,
            },
            Origin::Object(object, attribute) => Spot {
                object: *object,
                line: None,
                field: Some(attribute.clone().unwrap_or_else(|| "Value".into())),
            },
        }
    }

    // ----- What is set to a property or given to a loader -----

    fn properties(&mut self) {
        let mut values = Vec::new();
        for (script, Script { tree, .. }) in self.scripts.iter().enumerate() {
            let mut property = |name: Option<&str>, expr| {
                let Some(name) = name else {
                    return;
                };
                let holds_id = references::id_kind_of(None, name);
                if let Some(kind) = references::kind_of(None, name).or(holds_id) {
                    let how = format!("set to `{name}`");
                    values.push((At { script, expr }, Some(kind), how, Sure::Possible));
                }
            };
            for set in &tree.sets {
                property(set.key.and_then(|key| tree.text(key)), set.value);
            }
            for made in &tree.exprs {
                if let Node::Table(items) = &made.node {
                    for (key, value) in items {
                        property(key.and_then(|key| tree.text(key)), *value);
                    }
                }
            }
            for (call, made) in tree.exprs.iter().enumerate() {
                let (Node::Call(_, args) | Node::Method(_, _, args)) = &made.node else {
                    continue;
                };
                for expr in emotes_in(tree, &made.node) {
                    let how = "given as an emote".to_owned();
                    let kind = Some(AssetKind::Animation);
                    values.push((At { script, expr }, kind, how, Sure::Meant));
                }
                if let (Some(kind), Some(&expr)) = (loaded_by(tree, call), args.first()) {
                    let how = "given to a call that loads an asset".to_owned();
                    values.push((At { script, expr }, kind, how, Sure::Meant));
                }
            }
        }
        for (at, kind, how, sure) in values {
            let seen = self.follow.follow(at, &None);
            let mut numbers = Numbers::new();
            for val in &seen.vals {
                match val {
                    Val::Number {
                        origin,
                        text,
                        guess,
                    } => {
                        let key = (origin.clone(), text.clone(), *guess);
                        numbers.entry(key).or_default().insert(kind);
                    }
                    Val::Text(text, Some(from)) => {
                        // A list of ids, as the hats of a `HumanoidDescription`.
                        let list = || text.split(',').map(str::trim);
                        if list().all(|id| ids::check(id, Sure::Meant).is_ok()) {
                            for id in list() {
                                let key = (Origin::Script(*from), id.into(), false);
                                numbers.entry(key).or_default().insert(kind);
                            }
                        }
                        if let Some(kind) = kind {
                            self.kinds.entry(*from).or_insert(kind);
                        }
                    }
                    _ => {}
                }
            }
            let direct = matches!(self.follow.node(at), Node::Number(_) | Node::Text(_));
            let usage = Usage {
                at,
                how,
                before: PREFIX.to_owned(),
                after: String::new(),
                direct,
                sure,
                possible: true,
            };
            self.take(numbers, &usage);
        }
    }

    // ----- What is joined to a prefix -----

    fn joins(&mut self) {
        for at in self.each_expr() {
            let of = |&expr: &usize| At { expr, ..at };
            let tree = self.follow.tree(at);
            match self.follow.node(at) {
                Node::Join(parts) => self.chain(at, &parts.iter().map(of).collect::<Vec<_>>()),
                Node::Call(callee, args) => match (tree.library(*callee), args.as_slice()) {
                    (Some(("table", "concat")), [list]) => {
                        if let Node::Table(items) = tree.node(*list) {
                            let parts: Vec<_> = items.iter().map(|(_, value)| of(value)).collect();
                            self.chain(at, &parts);
                        }
                    }
                    (Some(("string", "format")), [text, args @ ..]) => {
                        self.format(at, of(text), &args.iter().map(of).collect::<Vec<_>>());
                    }
                    _ => {}
                },
                Node::Method(text, "format", args) => {
                    self.format(at, of(text), &args.iter().map(of).collect::<Vec<_>>());
                }
                _ => {}
            }
        }
    }

    /// The one text an expression can be, and the string it is written in. In
    /// `s ..= id`, what `s` was before.
    fn fixed(&mut self, part: At, join: At) -> Option<(Rc<str>, Option<At>)> {
        let tree = self.follow.tree(part);
        let mut seen = None;
        if let Node::Name(bind) = self.follow.node(part) {
            let sources = &tree.bindings[*bind].sources;
            if sources
                .iter()
                .any(|s| matches!(s, Source::Expr(expr) if *expr == join.expr))
            {
                let before = sources.iter().find_map(|source| match source {
                    Source::Expr(expr) if *expr != join.expr => Some(At {
                        expr: *expr,
                        ..part
                    }),
                    _ => None,
                });
                seen = Some(self.follow.follow_near(before?));
            }
        }
        let seen = seen.unwrap_or_else(|| self.follow.follow_near(part));
        let mut vals = seen.vals.iter();
        match (vals.next(), vals.next()) {
            (Some(Val::Text(text, at)), None) if seen.why.is_empty() => Some((text.clone(), *at)),
            _ => None,
        }
    }

    /// Parts put end to end: each that comes just after a prefix is an id.
    fn chain(&mut self, at: At, parts: &[At]) {
        let mut text = String::new();
        let mut written = Vec::new();
        // What is known of it from its start, and the strings that is in.
        let mut start = Some((String::new(), Vec::new()));
        let mut known = true;
        for (n, &part) in parts.iter().enumerate() {
            if let Some((more, from)) = self.fixed(part, at) {
                if let (true, Some((start, from_start))) = (known, &mut start) {
                    start.push_str(&more);
                    from_start.extend(from);
                }
                text.push_str(&more);
                written.extend(from);
                continue;
            }
            known = false;
            if let Some(start) = references::open_end(&text) {
                self.used.extend(written.drain(..));
                let mut after = String::new();
                let mut whole = true;
                if let Some(&next) = parts.get(n + 1) {
                    match self.fixed(next, at) {
                        Some((rest, _)) => {
                            let end = |c: char| c.is_whitespace() || "\"'`<>{}()[],;|".contains(c);
                            after = rest.split(end).next().unwrap_or_default().to_owned();
                            whole = !after.starts_with(|c: char| c.is_ascii_digit());
                        }
                        None => whole = false,
                    }
                }
                self.join(at, &text[start..], after, whole.then_some(part));
            }
            // What is there now is not known, and ends no prefix.
            text = "?".to_owned();
            written.clear();
        }
        if let Some((start, from)) = start.take_if(|(start, _)| references::is_by_path(start)) {
            self.used.extend(from);
            self.path_made(at, known.then(|| unescaped(&start).into_owned()));
        }
    }

    /// Takes the path of a file that is put together, or notes that it is only known as the
    /// game runs.
    fn path_made(&mut self, at: At, whole: Option<String>) {
        let Some(reference) = whole else {
            let why = "the file's path is only known as the game runs".to_owned();
            self.made(at, why, false);
            if let Some(made) = self.scan.made.last_mut() {
                made.path = true;
            }
            return;
        };
        let kind = match self.kinds.get(&at) {
            Some(kind) => Some(*kind),
            None => self.follow.kind(at),
        };
        self.scan.found.push(Found {
            spot: self.spot(&Origin::Script(at)),
            reference,
            kind,
            possible: false,
            via: Some("put together there".to_owned()),
        });
    }

    /// `string.format` with a mark just after a prefix.
    fn format(&mut self, at: At, text: At, args: &[At]) {
        let Some((format, from)) = self.fixed(text, at) else {
            return;
        };
        if references::is_by_path(&format) {
            self.used.extend(from);
            self.path_made(at, None);
            return;
        }
        let mut n = 0;
        let mut from_here = 0;
        while let Some(mark) = format[from_here..].find('%').map(|to| from_here + to) {
            if format[mark..].starts_with("%%") {
                from_here = mark + 2;
                continue;
            }
            let Some(length) = references::format_mark(&format[mark..]) else {
                from_here = mark + 1;
                n += 1;
                continue;
            };
            from_here = mark + length;
            if let Some(start) = references::open_end(&format[..mark]) {
                self.used.extend(from);
                let rest = &format[from_here..];
                let end = |c: char| c.is_whitespace() || "\"'`<>{}()[],;|".contains(c);
                let after = rest.split(end).next().unwrap_or_default().to_owned();
                self.join(at, &format[start..mark], after, args.get(n).copied());
            }
            n += 1;
        }
    }

    /// Follows the id of one join, and takes what it finds. `id` is none when it is more
    /// than one part.
    fn join(&mut self, at: At, before: &str, after: String, id: Option<At>) {
        let of_thumbnail = Thumbnail::read(&format!("{before}1")).map(|made| made.of);
        match of_thumbnail {
            None => {}
            // A picture of an asset is one of the asset's own.
            Some("Asset") => {}
            // The engine has its own for every person.
            Some(of) if (Thumbnail { of, id: 1 }).stands_for().as_deref() == Some(PERSON) => return,
            Some(of) => {
                let why = format!(
                    "it makes a thumbnail: give its picture as rbxthumb/{of}-<id>.png in the \
                     assets folder"
                );
                self.made(at, why, false);
                return;
            }
        }
        let mut numbers = Numbers::new();
        let mut why = BTreeSet::new();
        let mut whole = false;
        let mut texts = false;
        // In a function that gives the reference back, each call has its own ids, and its
        // own use for them.
        let mut ways: Vec<(Env, Option<AssetKind>, bool)> = Vec::new();
        if let Some(function) = self.follow.returned_by(at) {
            let sites = self.follow.sites(at.script, function);
            for site in &sites.sites {
                let kind = self.follow.kind(site.call);
                let frame = self.follow.frame(at.script, function, site);
                ways.push((frame, kind, site.guess));
            }
        }
        if ways.is_empty() {
            ways.push((None, self.follow.kind(at), false));
        }
        match id {
            None => {
                why.insert(Why::Parts);
            }
            Some(id) => {
                for (env, kind, by_name) in ways {
                    let seen = self.follow.follow(id, &env);
                    why.extend(seen.why.iter().cloned());
                    for val in &seen.vals {
                        match val {
                            Val::Number {
                                origin,
                                text,
                                guess,
                            } => {
                                let key = (origin.clone(), text.clone(), *guess || by_name);
                                numbers.entry(key).or_default().insert(kind);
                            }
                            Val::Text(text, _) if references::is_reference(text) => whole = true,
                            Val::Text(text, _) if text.is_empty() => {}
                            _ => texts = true,
                        }
                    }
                }
            }
        }
        let direct = id.is_some_and(|id| {
            matches!(
                self.follow.node(id),
                Node::Number(_) | Node::Minus(_) | Node::Text(_)
            )
        });
        let usage = Usage {
            at,
            how: "joined".to_owned(),
            before: before.to_owned(),
            after,
            direct,
            sure: Sure::Meant,
            possible: false,
        };
        let any = !numbers.is_empty();
        let some = self.take(numbers, &usage);
        let mut why: Vec<String> = why.iter().take(2).map(Why::to_string).collect();
        if why.is_empty() && !any && !whole {
            why.push(if texts {
                "what is joined is not a number".to_owned()
            } else {
                "the id is never given a value".to_owned()
            });
        }
        if !why.is_empty() {
            self.made(at, why.join(", or "), some);
            if !some {
                self.lost.insert(at.script);
            }
        }
    }

    fn made(&mut self, at: At, why: String, some: bool) {
        self.scan.made.push(Made {
            script: self.scripts[at.script].id,
            line: self.follow.line(at),
            why,
            some,
            path: false,
        });
    }

    // ----- Taking numbers -----

    /// Checks numbers used one way, and takes those that can be ids. Whether any was.
    fn take(&mut self, numbers: Numbers, usage: &Usage) -> bool {
        // Those of one table are judged together.
        let mut tables: BTreeMap<Option<At>, Vec<_>> = BTreeMap::new();
        for number in numbers {
            let table = match &number.0 .0 {
                Origin::Script(at) => self.follow.root_table(*at),
                Origin::Object(..) => None,
            };
            tables.entry(table).or_default().push(number);
        }
        let mut any = false;
        for (table, numbers) in tables {
            let long = |text: &str| ids::check(text, Sure::Possible).is_ok();
            let has_long = numbers.iter().any(|((_, text, _), _)| long(text));
            // Short numbers are ids too, but not among long ones.
            let bad = numbers.iter().filter(|((_, text, _), _)| match has_long {
                true => !long(text),
                false => ids::check(text, usage.sure).is_err(),
            });
            let (bad, all) = (bad.count(), numbers.len());
            let doubted = table.is_some() && usage.sure == Sure::Meant && bad * BAD_SHARE > all;
            for ((origin, text, guess), kinds) in numbers {
                let sure = if doubted || guess {
                    Sure::Possible
                } else {
                    usage.sure
                };
                let id = match ids::check(&text, sure) {
                    Ok(id) => id,
                    Err(why) => {
                        self.refuse(origin, &text, why);
                        continue;
                    }
                };
                any = true;
                let possible = usage.possible || doubted || guess;
                let reference = format!("{}{id}{}", usage.before, usage.after);
                // One table may feed a join on every line: the first is enough to tell of.
                if kinds
                    .iter()
                    .all(|&kind| self.is_known(&origin, &reference, kind, possible))
                {
                    continue;
                }
                let mut via = (!usage.direct).then(|| self.via(&origin, usage));
                if let (true, Some(via)) = (doubted, &mut via) {
                    via.push_str(&format!(
                        "; {bad} of the {all} values it gives there are no asset ids"
                    ));
                }
                for kind in kinds {
                    self.found(
                        Found {
                            spot: self.spot(&origin),
                            reference: reference.clone(),
                            kind,
                            possible,
                            via: via.clone(),
                        },
                        &origin,
                    );
                }
            }
        }
        any
    }

    /// Whether a number taken already says all that taking it again would.
    fn is_known(
        &self,
        origin: &Origin,
        reference: &str,
        kind: Option<AssetKind>,
        possible: bool,
    ) -> bool {
        self.taken.get(origin).is_some_and(|taken| {
            taken.iter().any(|&n| {
                let old = &self.scan.found[n];
                (kind.is_none() || old.kind == kind)
                    && (possible || !old.possible)
                    && old.reference == reference
            })
        })
    }

    /// Notes a number taken. A use that says more of it takes the place of one that says
    /// less.
    fn found(&mut self, found: Found, origin: &Origin) {
        let taken = self.taken.entry(origin.clone()).or_default();
        for &n in taken.iter() {
            let old = &mut self.scan.found[n];
            if old.reference != found.reference {
                continue;
            }
            if old.kind == found.kind || old.kind.is_none() || found.kind.is_none() {
                old.kind = old.kind.or(found.kind);
                if old.possible && !found.possible {
                    old.possible = false;
                    old.via = found.via;
                }
                return;
            }
        }
        taken.push(self.scan.found.len());
        self.scan.found.push(found);
    }

    fn refuse(&mut self, origin: Origin, number: &str, why: Refusal) {
        let refused = Refused {
            spot: self.spot(&origin),
            number: number.to_owned(),
            why,
        };
        if !self.scan.refused.contains(&refused) {
            self.scan.refused.push(refused);
        }
    }

    /// Where a number comes from and what is done with it: ``from table `Ids`, joined at
    /// line 9``.
    fn via(&self, origin: &Origin, usage: &Usage) -> String {
        let script = &self.scripts[usage.at.script];
        let line = self.follow.line(usage.at);
        let here = matches!(origin, Origin::Script(at) if at.script == usage.at.script);
        let to = if here {
            format!("{} at line {line}", usage.how)
        } else {
            format!("{} at {}:{line}", usage.how, script.name)
        };
        match self.from(origin) {
            Some(from) => format!("from {from}, {to}"),
            None => to,
        }
    }

    /// The table or variable a number is kept in, in words.
    fn from(&self, origin: &Origin) -> Option<String> {
        let Origin::Script(at) = origin else {
            return None;
        };
        let names = self.follow.names_to(*at);
        let table = self.follow.root_table(*at).is_some();
        // The number's own name in its table is not the table's.
        let names = match names.split_last() {
            Some((_, names)) if table || names.len() > 1 => names,
            _ => &names,
        };
        let names: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| !name.is_empty())
            .collect();
        let what = if table { "table " } else { "" };
        (!names.is_empty()).then(|| format!("{what}`{}`", names.join(".")))
    }

    // ----- What is written whole -----

    /// The references strings hold: one, or several as in a list kept as text.
    fn texts(&mut self) {
        for at in self.each_expr() {
            let Node::Text(text) = self.follow.node(at) else {
                continue;
            };
            let whole = text.trim();
            if references::is_by_path(whole) && self.whole_path(at, whole) {
                continue;
            }
            let mut from = 0;
            for start in references::starts(text) {
                if start < from {
                    continue;
                }
                let rest = &text[start..];
                // Older scripts name a default with a backslash, which a string of a script
                // has twice: `"rbxasset://sounds\\hit.wav"`. One alone is of a mark, as `\n`.
                let shipped = references::is_shipped(rest);
                let read = if shipped {
                    Cow::Owned(rest.replace("\\\\", "//"))
                } else {
                    Cow::Borrowed(rest)
                };
                let end = read
                    .find(|c: char| c.is_whitespace() || "\"'`<>{}()[],;|\\".contains(c))
                    .unwrap_or(rest.len());
                // The name of an asset of the game may have spaces in it, and so may a
                // default's, as `Rocket shot.wav`.
                let named = (references::is_by_name(whole)
                    || stands_for(&slashed(whole)).is_some())
                    && rest.starts_with(whole);
                let end = if named { whole.len() } else { end };
                let reference = &rest[..end];
                if !references::is_reference(reference) {
                    continue;
                }
                from = start + end;
                let has_mark = reference.contains('%') && !references::is_by_name(reference);
                if reference.ends_with("://") || has_mark {
                    // It names nothing yet.
                    continue;
                }
                if references::open_end(reference).is_some() {
                    continue;
                }
                let kind = match self.kinds.get(&at) {
                    Some(kind) => Some(*kind),
                    None => self.follow.kind(at),
                };
                self.scan.found.push(Found {
                    spot: Spot {
                        object: self.scripts[at.script].id,
                        line: Some(self.follow.line(at) + text[..start].matches('\n').count()),
                        field: None,
                    },
                    reference: if shipped {
                        slashed(reference)
                    } else {
                        reference.to_owned()
                    },
                    kind,
                    possible: false,
                    via: None,
                });
            }
            if references::open_end(text).is_some() && !self.used.contains(&at) && self.is_kept(at)
            {
                let why = "what this is joined with could not be followed".to_owned();
                self.made(at, why, false);
                self.lost.insert(at.script);
            }
        }
    }

    /// Takes a string that is the path of a file and nothing else. `false` if it is a list of
    /// several.
    fn whole_path(&mut self, at: At, whole: &str) -> bool {
        if whole.matches("://").count() > 1 {
            return false;
        }
        if self.used.contains(&at) {
            return true;
        }
        let reference = unescaped(whole);
        // The start of a path, or one with a mark for what is put in it.
        let marked = |(at, _): (usize, _)| references::format_mark(&reference[at..]).is_some();
        if reference.ends_with('/') || reference.match_indices('%').any(marked) {
            if self.is_kept(at) {
                self.path_made(at, None);
            }
            return true;
        }
        let kind = match self.kinds.get(&at) {
            Some(kind) => Some(*kind),
            None => self.follow.kind(at),
        };
        self.scan.found.push(Found {
            spot: self.spot(&Origin::Script(at)),
            reference: reference.into_owned(),
            kind,
            possible: false,
            via: None,
        });
        true
    }

    /// Whether a string goes into a variable or a table, from where it may be joined, and
    /// not into a call that only looks for it, as `string.find(id, "rbxassetid://")`.
    fn is_kept(&self, at: At) -> bool {
        use luau::Goes;
        match self.follow.tree(at).exprs[at.expr].goes {
            Goes::Bound(_) | Goes::Set(_) | Goes::Returned(_) => true,
            Goes::Into(into) => matches!(self.follow.tree(at).node(into), Node::Table(_)),
            Goes::Nowhere => false,
        }
    }

    // ----- What is only named like an asset -----

    /// Where a join could not be followed at all, the long numbers its script and the
    /// modules that script requires keep under a name that says they are assets.
    fn named_like_assets(&mut self) {
        let mut near = self.lost.clone();
        for &script in &self.lost {
            let tree = &self.scripts[script].tree;
            for expr in 0..tree.exprs.len() {
                if gives_module(tree, expr) {
                    let module = self.follow.follow(At { script, expr }, &None);
                    near.extend(module.vals.iter().filter_map(|val| match val {
                        Val::Table(at) | Val::Function(at) => Some(at.script),
                        _ => None,
                    }));
                }
            }
        }
        for script in near {
            let tree = &self.scripts[script].tree;
            for expr in 0..tree.exprs.len() {
                let at = At { script, expr };
                let Some(text) = digits_of(tree.node(expr)) else {
                    continue;
                };
                let origin = Origin::Script(at);
                if self.taken.contains_key(&origin) {
                    continue;
                }
                let names = self.follow.names_to(at);
                let own = names.last().map_or("", String::as_str);
                if !is_named_like_an_asset(names.iter().map(String::as_str)) {
                    continue;
                }
                match ids::check(&text, Sure::Possible) {
                    Ok(id) => {
                        let from = self.from(&origin);
                        let from = from.map(|from| format!("from {from}, which "));
                        let found = Found {
                            spot: self.spot(&origin),
                            reference: references::reference_to(id),
                            kind: references::kind_of(None, own),
                            possible: true,
                            via: Some(format!(
                                "{}may be joined where the id could not be followed",
                                from.unwrap_or_default()
                            )),
                        };
                        self.found(found, &origin);
                    }
                    // A volume among the sounds is not worth a word.
                    Err(why) if own.is_empty() || is_named_like_an_asset([own]) => {
                        self.refuse(origin, &text, why);
                    }
                    Err(_) => {}
                }
            }
        }
    }

    /// The numbers as long as the ids assets are given now that nothing else took, as the
    /// way from one to where it is loaded may be longer than is followed. One that is a
    /// place's id by its use, a product's or a pass's, or that its names say is something
    /// else, is passed over.
    fn long_as_ids(&mut self, places: &Evidence, sold: &crate::purchases::Evidence) {
        // What is only named as a place's is judged by its names below.
        let used = places.uses.iter().filter(|used| used.how != How::Named);
        let mut others: HashSet<u64> = used.map(|used| used.id).collect();
        others.extend(sold.products.keys().chain(sold.passes.keys()));
        for at in self.each_expr() {
            let id = digits_of(self.follow.node(at)).map(|text| ids::check(&text, Sure::Possible));
            let Some(Ok(id)) = id else {
                continue;
            };
            let origin = Origin::Script(at);
            if id < ids::LEAST_MODERN || others.contains(&id) || self.taken.contains_key(&origin) {
                continue;
            }
            let names = self.follow.names_to(at);
            let words: Vec<String> = names.iter().flat_map(|name| words_of(name)).collect();
            let any = |of: &[&str]| words.iter().any(|word| of.contains(&word.as_str()));
            if any(&OTHER_LONG_IDS) && !any(&ASSET_WORDS) {
                continue;
            }
            let from = self.from(&origin).map(|from| format!("from {from}, "));
            let found = Found {
                spot: self.spot(&origin),
                reference: references::reference_to(id),
                kind: None,
                possible: true,
                via: Some(format!("{}by its length alone", from.unwrap_or_default())),
            };
            self.found(found, &origin);
        }
    }

    /// References in attributes, and the numbers objects keep under a name that ends in
    /// `Id`.
    fn objects(&mut self, all: &[InstanceId]) {
        let model = self.follow.model;
        let mut kept = Vec::new();
        for (name, held) in &self.follow.attributes {
            for (id, value) in held {
                let origin = Origin::Object(*id, Some(name.as_str().into()));
                kept.push((origin, Rc::from(name.as_str()), value.clone()));
            }
        }
        for &id in all {
            if model.is_a(id, "ValueBase").unwrap_or(false) {
                let value = model.get(id, "Value").unwrap_or(Value::Nil);
                kept.push((
                    Origin::Object(id, None),
                    model.name(id).unwrap_or_default(),
                    value,
                ));
            }
        }
        for (origin, name, value) in kept {
            let is_attribute = matches!(origin, Origin::Object(_, Some(_)));
            let text = match value {
                Value::Int(n) => n.to_string(),
                Value::Number(n) => n.to_string(),
                Value::String(text) => text.to_string(),
                _ => continue,
            };
            let kind = references::kind_of(None, &name);
            // A whole reference in a `StringValue` is a property like any other.
            if is_attribute && references::is_reference(&text) {
                self.scan.found.push(Found {
                    spot: self.spot(&origin),
                    reference: text.trim().to_owned(),
                    kind,
                    possible: false,
                    via: None,
                });
                continue;
            }
            let words = words_of(&name);
            let says_id = words.last().is_some_and(|word| word == "id");
            let says_asset = kind.is_some() || is_named_like_an_asset([&*name]);
            let may = !words.iter().any(|word| OTHER_IDS.contains(&word.as_str()))
                && (says_asset || !self.lost.is_empty());
            if !says_id || !may || self.taken.contains_key(&origin) {
                continue;
            }
            if let Ok(id) = ids::check(&text, Sure::Possible) {
                let found = Found {
                    spot: self.spot(&origin),
                    reference: references::reference_to(id),
                    kind,
                    possible: true,
                    via: Some("by its name alone".to_owned()),
                };
                self.found(found, &origin);
            }
        }
    }
}

/// A number as a script writes it, or a text of digits alone.
fn digits_of(node: &Node<'_>) -> Option<String> {
    match node {
        Node::Number(number) => Some(ids::without_marks(number)),
        Node::Text(text) if text.bytes().all(|b| b.is_ascii_digit()) => Some((*text).to_owned()),
        _ => None,
    }
}

/// The ids an emote is given by: the second argument of `AddEmote`, and each of the lists
/// in the table `SetEmotes` takes.
fn emotes_in(tree: &luau::Tree<'_>, call: &Node<'_>) -> Vec<usize> {
    match call {
        Node::Method(_, "AddEmote", args) => args.get(1).copied().into_iter().collect(),
        Node::Method(_, "SetEmotes", args) => {
            let items = |expr: usize| match tree.node(expr) {
                Node::Table(items) => items.iter().map(|(_, value)| *value).collect(),
                _ => Vec::new(),
            };
            let lists = args.first().map(|&emotes| items(emotes));
            lists.into_iter().flatten().flat_map(items).collect()
        }
        _ => Vec::new(),
    }
}

/// The words of a name that say what it keeps are assets.
const ASSET_WORDS: [&str; 15] = [
    "asset",
    "sound",
    "sfx",
    "music",
    "song",
    "audio",
    "image",
    "icon",
    "decal",
    "texture",
    "anim",
    "animation",
    "mesh",
    "picture",
    "track",
];

/// The words of a name that say its numbers are something else.
const OTHER_IDS: [&str; 21] = [
    "user", "player", "group", "pass", "gamepass", "product", "badge", "place", "universe", "game",
    "owner", "creator", "team", "price", "cost", "time", "seed", "max", "min", "count", "amount",
];

/// The words of a name that say a number of 14 or 15 digits is something else. Fewer than
/// [`OTHER_IDS`], as few other things have numbers so long, and a table of a game's own
/// models may be called `PlayerModels`.
const OTHER_LONG_IDS: [&str; 9] = [
    "user",
    "pass",
    "gamepass",
    "product",
    "badge",
    "place",
    "universe",
    "experience",
    "seed",
];

/// The words of a name, each lower case and without an `s` at its end: `SoundIDs` is
/// `sound` and `id`.
pub(crate) fn words_of(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let letters: Vec<char> = name.chars().collect();
    let mut goes_on = false;
    for (n, &letter) in letters.iter().enumerate() {
        if !letter.is_alphabetic() {
            goes_on = false;
            continue;
        }
        let before_lower = letters.get(n + 1).is_some_and(|next| next.is_lowercase());
        let after_lower = n > 0 && letters[n - 1].is_lowercase();
        // The `s` of `IDs` is not a word's second letter.
        let plural = letters.get(n + 1) == Some(&'s')
            && !letters.get(n + 2).is_some_and(|next| next.is_lowercase());
        let starts = letter.is_uppercase() && (after_lower || (before_lower && !plural));
        if starts || !goes_on {
            words.push(String::new());
        }
        goes_on = true;
        if let Some(word) = words.last_mut() {
            word.extend(letter.to_lowercase());
        }
    }
    for word in &mut words {
        if word.len() > 2 && word.ends_with('s') && !word.ends_with("ss") {
            word.pop();
        }
    }
    words
}

fn is_named_like_an_asset<'n>(names: impl IntoIterator<Item = &'n str>) -> bool {
    let mut says = false;
    for name in names {
        let words = words_of(name);
        if words.iter().any(|word| OTHER_IDS.contains(&word.as_str())) {
            return false;
        }
        says |= words == ["id"]
            || words
                .iter()
                .any(|word| ASSET_WORDS.contains(&word.as_str()));
    }
    says
}

/// A text as its script holds it, each backslash written once.
fn slashed(text: &str) -> String {
    text.replace("\\\\", "\\")
}

/// The text a string of a script is, from what is written between its quotes. An escape that
/// is none stays as it is written.
pub(crate) fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let Some(mark) = rest.chars().next() else {
            out.push('\\');
            break;
        };
        let coded = |from: usize, most: usize, base: u32| {
            let digits = rest[from..].chars().take(most);
            let length = digits.take_while(|c| c.is_digit(base)).count();
            let code = u32::from_str_radix(&rest[from..from + length], base).ok()?;
            Some((char::from_u32(code)?, from + length))
        };
        let (made, length) = match mark {
            'n' => (Some('\n'), 1),
            't' => (Some('\t'), 1),
            'r' => (Some('\r'), 1),
            '\\' | '"' | '\'' | '`' | '{' | '\n' => (Some(mark), 1),
            'z' => (None, 1 + rest[1..].len() - rest[1..].trim_start().len()),
            'x' => coded(1, 2, 16).map_or((Some('\\'), 0), |(c, end)| (Some(c), end)),
            'u' if rest.starts_with("u{") => match coded(2, 6, 16) {
                Some((c, end)) if rest[end..].starts_with('}') => (Some(c), end + 1),
                _ => (Some('\\'), 0),
            },
            '0'..='9' => coded(0, 3, 10).map_or((Some('\\'), 0), |(c, end)| (Some(c), end)),
            _ => (Some('\\'), 0),
        };
        out.extend(made);
        rest = &rest[length..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strings_escapes_are_read() {
        for (written, read) in [
            ("a b", "a b"),
            (r#"it\'s \"x\""#, "it's \"x\""),
            (r"a\\b\n", "a\\b\n"),
            (r"\x41\065\u{e9}", "AA\u{e9}"),
            ("a\\z \n  b", "ab"),
            (r"\q\", r"\q\"),
            (r"\xzz\999999", "\\xzz\u{3e7}999"),
        ] {
            assert_eq!(unescaped(written), read, "{written}");
        }
    }
}
