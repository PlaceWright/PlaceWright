//! Works out what an expression in a script can be, from the scripts and the place as
//! they are written. Nothing is run.
//!
//! It goes backwards from the expression: a variable is each thing it is set to, a field
//! is what its table holds, a function's argument is what its calls give it, a module is
//! what its script returns, an object is the one at that path in the place. What only
//! running the game would tell is given as a [`Why`] instead. Which branch is taken, and
//! in which order things are set, is not looked at, so an answer is everything a value
//! may be at any time.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};

use crate::asset_refs::ids;
use crate::asset_refs::references::{self, AssetKind};
use crate::scripts::luau::{BindId, ExprId, FnId, Goes, Node, Source, Tree};

/// How many steps one value is followed through before it is given up.
const MOST_STEPS: usize = 20_000;

/// The same for a question asked of very many expressions, whose answer is near when there
/// is one.
const NEAR_STEPS: usize = 200;

/// How many steps are followed one inside another: more would run out of stack.
const DEEPEST: usize = 60;

/// How many texts a join of texts is worked out to.
const MOST_TEXTS: usize = 64;

/// A script of the place.
pub struct Script<'t> {
    pub id: InstanceId,
    pub name: String,
    pub tree: Tree<'t>,
}

/// An expression of one of the scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct At {
    pub script: usize,
    pub expr: ExprId,
}

/// Where a number is written.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Origin {
    Script(At),
    /// An object's `Value`, or its attribute of that name.
    Object(InstanceId, Option<Rc<str>>),
}

/// What an expression can be.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Val {
    /// A number, or a text that is one, as written.
    Number {
        origin: Origin,
        text: Rc<str>,
        /// It was taken from among other things, with nothing to say it was the one meant.
        guess: bool,
    },
    Text(Rc<str>, Option<At>),
    Table(At),
    Function(At),
    Object(InstanceId),
    /// An object's children, or all under it.
    Children(InstanceId, bool),
}

/// Why something cannot be told without running the game.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    Store,
    Remote,
    Web,
    Typed,
    Arithmetic,
    Parts,
    Argument(Option<String>),
    Event,
    NotSet(String),
    Result(String),
    Property(String),
    NoField(String),
    NoObject(String),
    NoModule,
    Place,
    /// It is `game.PlaceId`: the id of the place the script is in.
    ThisPlace,
    TooLong,
}

impl Why {
    /// Whether it comes from outside the place, whatever is then read from it.
    fn is_outside(&self) -> bool {
        matches!(self, Why::Store | Why::Remote | Why::Web | Why::TooLong)
    }

    /// Whether it says more of a field read from it than the field's name does.
    fn tells_of_fields(&self) -> bool {
        let of_itself = matches!(self, Why::NoModule | Why::Argument(_) | Why::Event);
        of_itself || self.is_outside()
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Store => f.write_str("the id comes from a data store"),
            Why::Remote => f.write_str("the id comes from a remote event or function"),
            Why::Web => f.write_str("the id comes from the web"),
            Why::Typed => f.write_str("the id is text a player may type"),
            Why::Arithmetic => f.write_str("the id is worked out by arithmetic"),
            Why::Parts => f.write_str("the id is put together from several parts"),
            Why::Argument(Some(name)) => write!(
                f,
                "the id is an argument of the function `{name}`, and no call of it was found"
            ),
            Why::Argument(None) => {
                f.write_str("the id is an argument of a function, and no call of it was found")
            }
            Why::Event => f.write_str("the id is given by an event as the game runs"),
            Why::NotSet(name) => write!(f, "`{name}` is not set in this script"),
            Why::Result(name) => write!(
                f,
                "the id is a result of `{name}`, which is only known as the game runs"
            ),
            Why::Property(name) => write!(
                f,
                "the id is `{name}` of something only known as the game runs"
            ),
            Why::NoField(name) => write!(f, "the table it is read from has no `{name}`"),
            Why::NoObject(name) => write!(f, "the place has no `{name}` where it is looked for"),
            Why::NoModule => f.write_str("the module the id comes from was not found"),
            Why::Place => f.write_str("the id is a place in a list or a count"),
            Why::ThisPlace => f.write_str("the id is the place's own"),
            Why::TooLong => f.write_str("the id goes through more steps than are followed"),
        }
    }
}

/// Everything an expression can be, and why it may be more than that.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub vals: BTreeSet<Val>,
    pub why: BTreeSet<Why>,
}

impl Seen {
    fn val(val: Val) -> Seen {
        let mut seen = Seen::default();
        seen.vals.insert(val);
        seen
    }

    fn why(why: Why) -> Seen {
        let mut seen = Seen::default();
        seen.why.insert(why);
        seen
    }

    fn add(&mut self, other: &Seen) {
        self.vals.extend(other.vals.iter().cloned());
        self.why.extend(other.why.iter().cloned());
    }

    pub fn tables(&self) -> impl Iterator<Item = At> + '_ {
        self.vals.iter().filter_map(|val| match val {
            Val::Table(at) => Some(*at),
            _ => None,
        })
    }

    fn functions(&self) -> impl Iterator<Item = At> + '_ {
        self.vals.iter().filter_map(|val| match val {
            Val::Function(at) => Some(*at),
            _ => None,
        })
    }

    pub fn objects(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.vals.iter().filter_map(|val| match val {
            Val::Object(id) => Some(*id),
            _ => None,
        })
    }

    /// Whether it may be `game.PlaceId`.
    pub fn is_this_place(&self) -> bool {
        self.why.contains(&Why::ThisPlace)
    }

    /// The texts it can be, numbers as written, when it can be nothing else.
    fn texts(&self) -> Option<Vec<Rc<str>>> {
        let texts: Option<Vec<_>> = self
            .vals
            .iter()
            .map(|val| match val {
                Val::Number { text, .. } | Val::Text(text, _) => Some(text.clone()),
                _ => None,
            })
            .collect();
        texts.filter(|texts| !texts.is_empty() && self.why.is_empty())
    }

    /// Marks every number as a guess.
    fn guessed(&self) -> Seen {
        let vals = self.vals.iter().cloned().map(|val| match val {
            Val::Number { origin, text, .. } => Val::Number {
                origin,
                text,
                guess: true,
            },
            other => other,
        });
        Seen {
            vals: vals.collect(),
            why: self.why.clone(),
        }
    }
}

/// The call a function's body is looked at for.
#[derive(Debug)]
pub struct Frame {
    script: usize,
    function: FnId,
    args: Vec<At>,
    env: Env,
}

pub type Env = Option<Rc<Frame>>;

/// A call of a function.
#[derive(Clone, Debug)]
pub struct Site {
    pub call: At,
    args: Vec<At>,
    /// It is only of the same name.
    pub guess: bool,
}

/// The calls of a function, and why there may be more.
#[derive(Clone, Debug, Default)]
pub struct Sites {
    pub sites: Vec<Site>,
    why: BTreeSet<Why>,
}

/// What a table holds.
#[derive(Default)]
struct Fields {
    named: HashMap<Rc<str>, Vec<At>>,
    /// Those whose key is not known.
    loose: Vec<At>,
    /// Every value with its key, if it is given one.
    all: Vec<(Option<At>, At)>,
}

/// A variable and the fields that lead from it to a table.
type Path<'t> = (BindId, Vec<&'t str>);

pub struct Follower<'t> {
    pub model: &'t DataModel,
    pub scripts: &'t [Script<'t>],
    by_object: HashMap<InstanceId, usize>,
    /// The calls of a field or method, by its name.
    calls: HashMap<&'t str, Vec<At>>,
    /// The calls of what a script requires, called itself.
    module_calls: Vec<At>,
    /// How many functions have each name.
    functions: HashMap<&'t str, usize>,
    /// What is set in `_G` and `shared`, by name.
    shared: HashMap<&'t str, Vec<At>>,
    /// What each script sets through a path, by that path.
    sets: Vec<OnceCell<HashMap<Path<'t>, Vec<usize>>>>,
    /// The fields each script sets on any `self`.
    own: Vec<OnceCell<HashMap<&'t str, Vec<At>>>>,
    named: OnceCell<HashMap<Rc<str>, Vec<InstanceId>>>,
    /// Each attribute, by its name.
    pub attributes: BTreeMap<String, Vec<(InstanceId, Value)>>,
    known: HashMap<At, Rc<Seen>>,
    known_fields: HashMap<At, Rc<Fields>>,
    known_sites: HashMap<(usize, FnId), Rc<Sites>>,
    doing: HashSet<(At, usize)>,
    doing_sites: HashSet<(usize, FnId)>,
    depth: usize,
    steps: usize,
    /// How many steps the question now asked may take.
    most_steps: usize,
    /// How many times something was left out because it was being worked out already or
    /// went on too long: what is found meanwhile is not kept as the whole answer.
    cuts: usize,
}

impl<'t> Follower<'t> {
    pub fn new(model: &'t DataModel, scripts: &'t [Script<'t>]) -> Follower<'t> {
        let mut calls: HashMap<_, Vec<_>> = HashMap::new();
        let mut functions: HashMap<_, usize> = HashMap::new();
        let mut shared: HashMap<_, Vec<_>> = HashMap::new();
        let mut module_calls = Vec::new();
        for (script, Script { tree, .. }) in scripts.iter().enumerate() {
            for (expr, made) in tree.exprs.iter().enumerate() {
                let at = At { script, expr };
                match &made.node {
                    Node::Method(_, name, _) => calls.entry(*name).or_default().push(at),
                    Node::Call(callee, _) => match tree.node(*callee) {
                        Node::Index(_, key) => {
                            if let Some(name) = tree.text(*key) {
                                calls.entry(name).or_default().push(at);
                            }
                        }
                        Node::Name(bind) => {
                            for source in &tree.bindings[*bind].sources {
                                let Source::Expr(value) = source else {
                                    continue;
                                };
                                // `local asset = require(module).asset`
                                if let Node::Index(_, key) = tree.node(*value) {
                                    if let Some(name) = tree.text(*key) {
                                        calls.entry(name).or_default().push(at);
                                    }
                                } else if gives_module(tree, *value) {
                                    module_calls.push(at);
                                }
                            }
                        }
                        Node::Call(..) if gives_module(tree, *callee) => module_calls.push(at),
                        _ => {}
                    },
                    _ => {}
                }
            }
            for name in tree.functions.iter().filter_map(|function| function.name) {
                *functions.entry(name).or_default() += 1;
            }
            for set in &tree.sets {
                let name = set.key.and_then(|key| tree.text(key));
                if let (Some("_G" | "shared"), Some(name)) = (tree.builtin(set.base), name) {
                    let expr = set.value;
                    shared.entry(name).or_default().push(At { script, expr });
                }
            }
        }
        let mut attributes: BTreeMap<String, Vec<_>> = BTreeMap::new();
        for id in model.descendants(model.root()).unwrap_or_default() {
            for (name, value) in placewright_place::attributes(model, id) {
                attributes.entry(name).or_default().push((id, value));
            }
        }
        Follower {
            model,
            scripts,
            by_object: scripts.iter().enumerate().map(|(n, s)| (s.id, n)).collect(),
            calls,
            module_calls,
            functions,
            shared,
            sets: scripts.iter().map(|_| OnceCell::new()).collect(),
            own: scripts.iter().map(|_| OnceCell::new()).collect(),
            named: OnceCell::new(),
            attributes,
            known: HashMap::new(),
            known_fields: HashMap::new(),
            known_sites: HashMap::new(),
            doing: HashSet::new(),
            doing_sites: HashSet::new(),
            depth: 0,
            steps: 0,
            most_steps: MOST_STEPS,
            cuts: 0,
        }
    }

    pub fn tree(&self, at: At) -> &'t Tree<'t> {
        &self.scripts[at.script].tree
    }

    pub fn node(&self, at: At) -> &'t Node<'t> {
        self.tree(at).node(at.expr)
    }

    pub fn line(&self, at: At) -> usize {
        self.tree(at).exprs[at.expr].line
    }

    fn goes(&self, at: At) -> Goes {
        self.tree(at).exprs[at.expr].goes
    }

    /// What an expression can be, as a question of its own.
    pub fn follow(&mut self, at: At, env: &Env) -> Rc<Seen> {
        self.steps = 0;
        self.eval(at, env)
    }

    /// The same by a few steps alone: what is further off is [`Why::TooLong`].
    pub fn follow_near(&mut self, at: At) -> Rc<Seen> {
        self.most_steps = NEAR_STEPS;
        let seen = self.follow(at, &None);
        self.most_steps = MOST_STEPS;
        seen
    }

    /// Whether an expression may be `game.PlaceId`.
    pub fn is_this_place(&mut self, at: At) -> bool {
        self.follow_near(at).is_this_place()
    }

    fn eval(&mut self, at: At, env: &Env) -> Rc<Seen> {
        if env.is_none() {
            if let Some(known) = self.known.get(&at) {
                return known.clone();
            }
        }
        self.steps += 1;
        if self.steps > self.most_steps || self.depth >= DEEPEST {
            self.cuts += 1;
            return Rc::new(Seen::why(Why::TooLong));
        }
        let doing = (
            at,
            env.as_ref().map_or(0, |frame| Rc::as_ptr(frame) as usize),
        );
        if !self.doing.insert(doing) {
            self.cuts += 1;
            return Rc::default();
        }
        let cuts = self.cuts;
        self.depth += 1;
        let seen = Rc::new(self.eval_node(at, env));
        self.depth -= 1;
        self.doing.remove(&doing);
        if env.is_none() && self.cuts == cuts {
            self.known.insert(at, seen.clone());
        }
        seen
    }

    fn eval_node(&mut self, at: At, env: &Env) -> Seen {
        let of = |expr| At { expr, ..at };
        let number = |text: String| {
            Seen::val(Val::Number {
                origin: Origin::Script(at),
                text: text.into(),
                guess: false,
            })
        };
        match self.node(at) {
            Node::Text(text) if is_number(text) => number(text.trim().to_owned()),
            Node::Text(text) => Seen::val(Val::Text((*text).into(), Some(at))),
            Node::Number(text) => number(ids::without_marks(text)),
            Node::Minus(text) => number(format!("-{}", ids::without_marks(text))),
            Node::Plain => Seen::default(),
            Node::Join(parts) => self.joined(at, parts, env),
            Node::Name(bind) => self.variable(at.script, *bind, env),
            Node::Index(base, key) => self.index(of(*base), of(*key), env),
            Node::Call(..) | Node::Method(..) => self.result(at, 0, env),
            Node::Table(_) => Seen::val(Val::Table(at)),
            Node::Function(_) => Seen::val(Val::Function(at)),
            Node::Either(parts) => {
                let mut seen = Seen::default();
                for &part in parts {
                    seen.add(&self.eval(of(part), env));
                }
                seen
            }
            Node::And(_, second) => (*self.eval(of(*second), env)).clone(),
            Node::Worked(_) | Node::Equal(_) => Seen::why(Why::Arithmetic),
            Node::Rest => Seen::why(Why::Argument(None)),
        }
    }

    /// Texts put end to end, where every part is known. A whole reference is not worked
    /// out here: the join that makes it is looked at on its own.
    fn joined(&mut self, at: At, parts: &[ExprId], env: &Env) -> Seen {
        let mut whole = vec![String::new()];
        let mut only = None;
        for &expr in parts {
            let seen = self.eval(At { expr, ..at }, env);
            let Some(texts) = seen.texts() else {
                let mut unknown = Seen::default();
                unknown.why.extend(seen.why.iter().cloned());
                if unknown.why.is_empty() {
                    unknown.why.insert(Why::Parts);
                }
                return unknown;
            };
            if texts.iter().any(|text| !text.is_empty()) {
                only = match only {
                    None => Some(Some(seen)),
                    Some(_) => Some(None),
                };
            }
            if whole.len() * texts.len() > MOST_TEXTS {
                return Seen::why(Why::Parts);
            }
            whole = whole
                .iter()
                .flat_map(|start| texts.iter().map(move |text| format!("{start}{text}")))
                .collect();
            if whole
                .iter()
                .any(|text| references::open_end(text).is_some())
            {
                let last = parts.last() == Some(&expr);
                return match (last, whole.as_slice()) {
                    (true, [text]) => Seen::val(Val::Text(text.as_str().into(), Some(at))),
                    _ => Seen::default(),
                };
            }
        }
        if let Some(Some(only)) = only {
            return (*only).clone();
        }
        let mut seen = Seen::default();
        for text in whole {
            if is_number(&text) {
                seen.why.insert(Why::Parts);
            } else {
                seen.vals.insert(Val::Text(text.into(), Some(at)));
            }
        }
        seen
    }

    fn variable(&mut self, script: usize, bind: BindId, env: &Env) -> Seen {
        let binding = &self.scripts[script].tree.bindings[bind];
        if binding.sources.is_empty() && binding.global {
            return match binding.name {
                "script" => Seen::val(Val::Object(self.scripts[script].id)),
                "game" => Seen::val(Val::Object(self.model.root())),
                "workspace" | "Workspace" => match self.model.service("Workspace") {
                    Some(id) => Seen::val(Val::Object(id)),
                    None => Seen::why(Why::NoObject("Workspace".into())),
                },
                name => Seen::why(Why::NotSet(name.to_owned())),
            };
        }
        let mut seen = Seen::default();
        for source in &binding.sources {
            let at = |expr| At { script, expr };
            match *source {
                Source::Expr(expr) | Source::SelfOf(expr) => seen.add(&self.eval(at(expr), env)),
                Source::Result(expr, n) => seen.add(&self.result(at(expr), n, env)),
                Source::Param(function, n) => seen.add(&self.argument(script, function, n, env)),
                Source::Each(over, n) => seen.add(&self.each(at(over), n, env)),
                Source::Counter => {
                    seen.why.insert(Why::Place);
                }
            }
        }
        seen
    }

    fn argument(&mut self, script: usize, function: FnId, n: usize, env: &Env) -> Seen {
        let mut frame = env.as_ref();
        while let Some(inside) = frame {
            if (inside.script, inside.function) == (script, function) {
                let Some(&arg) = inside.args.get(n) else {
                    return Seen::default();
                };
                let env = inside.env.clone();
                return (*self.eval(arg, &env)).clone();
            }
            frame = inside.env.as_ref();
        }
        let sites = self.sites(script, function);
        let mut seen = Seen::default();
        seen.why.extend(sites.why.iter().cloned());
        for site in &sites.sites {
            if let Some(&arg) = site.args.get(n) {
                let given = self.eval(arg, &None);
                if site.guess {
                    seen.add(&given.guessed());
                } else {
                    seen.add(&given);
                }
            }
        }
        if sites.sites.is_empty() && sites.why.is_empty() {
            let name = self.scripts[script].tree.functions[function].name;
            seen.why.insert(Why::Argument(name.map(str::to_owned)));
        }
        seen
    }

    /// The variable at a place of a `for ... in`.
    fn each(&mut self, over: At, n: usize, env: &Env) -> Seen {
        let tree = self.tree(over);
        let over = match tree.node(over.expr) {
            Node::Call(callee, args) => match (tree.builtin(*callee), args.first()) {
                (Some("pairs" | "ipairs"), Some(&expr)) => At { expr, ..over },
                _ => over,
            },
            _ => over,
        };
        let list = self.eval(over, env);
        let mut seen = Seen::default();
        seen.why.extend(list.why.iter().cloned());
        for val in &list.vals {
            match val {
                Val::Table(table) if n == 0 => {
                    for (key, _) in &self.fields(*table).all {
                        match key {
                            Some(key) => seen.add(&self.eval(*key, &None)),
                            None => {
                                seen.why.insert(Why::Place);
                            }
                        }
                    }
                }
                Val::Table(table) => seen.add(&self.all_of(*table)),
                Val::Children(id, all) if n == 1 => {
                    let under = if *all {
                        self.model.descendants(*id)
                    } else {
                        self.model.children(*id)
                    };
                    let under = under.unwrap_or_default().into_iter();
                    seen.vals.extend(under.map(Val::Object));
                }
                _ => {
                    seen.why.insert(Why::Place);
                }
            }
        }
        seen
    }

    // ----- Tables -----

    /// The variable and fields an expression names, as `M.Sounds`. A variable that only
    /// stands for another path is that path.
    fn path(&self, at: At, left: usize) -> Option<Path<'t>> {
        let left = left.checked_sub(1)?;
        let tree = self.tree(at);
        match tree.node(at.expr) {
            Node::Name(bind) => {
                if let [Source::Expr(expr) | Source::SelfOf(expr)] =
                    tree.bindings[*bind].sources[..]
                {
                    if matches!(tree.node(expr), Node::Name(_) | Node::Index(..)) {
                        return self.path(At { expr, ..at }, left);
                    }
                }
                Some((*bind, Vec::new()))
            }
            Node::Index(base, key) => {
                let mut path = self.path(At { expr: *base, ..at }, left)?;
                path.1.push(tree.text(*key)?);
                Some(path)
            }
            _ => None,
        }
    }

    /// The path a table is put at where it is written, and the table or call it is in.
    fn path_to(&self, table: At) -> Option<Path<'t>> {
        let tree = self.tree(table);
        let mut names = Vec::new();
        let mut at = table.expr;
        let (bind, mut path) = loop {
            match tree.exprs[at].goes {
                Goes::Into(into) => {
                    match tree.node(into) {
                        Node::Table(items) => {
                            let (key, _) = items.iter().find(|(_, value)| *value == at)?;
                            names.push(tree.text((*key)?)?);
                        }
                        Node::Either(_) => {}
                        Node::Call(callee, args) if args.first() == Some(&at) => {
                            let wraps = tree.builtin(*callee) == Some("setmetatable")
                                || tree.library(*callee) == Some(("table", "freeze"));
                            if !wraps {
                                return None;
                            }
                        }
                        _ => return None,
                    }
                    at = into;
                }
                Goes::Bound(bind) => break (bind, Vec::new()),
                Goes::Set(set) => {
                    let set = &tree.sets[set];
                    let expr = set.base;
                    let (bind, mut path) = self.path(At { expr, ..table }, DEEPEST)?;
                    path.push(tree.text(set.key?)?);
                    break (bind, path);
                }
                _ => return None,
            }
        };
        path.extend(names.into_iter().rev());
        Some((bind, path))
    }

    /// What a table holds: what it is written with, and what the script sets in it after.
    fn fields(&mut self, table: At) -> Rc<Fields> {
        if let Some(known) = self.known_fields.get(&table) {
            return known.clone();
        }
        let tree = self.tree(table);
        let at = |expr| At { expr, ..table };
        let mut fields = Fields::default();
        let mut keyed = Vec::new();
        if let Node::Table(items) = tree.node(table.expr) {
            let mut place = 0;
            for &(key, value) in items {
                fields.all.push((key.map(at), at(value)));
                match key {
                    Some(key) => keyed.push((key, at(value))),
                    None => {
                        place += 1;
                        let name = place.to_string().into();
                        fields.named.entry(name).or_default().push(at(value));
                    }
                }
            }
        }
        let sets = self.sets[table.script].get_or_init(|| {
            let mut sets: HashMap<_, Vec<_>> = HashMap::new();
            for (n, set) in tree.sets.iter().enumerate() {
                if let Some(path) = self.path(at(set.base), DEEPEST) {
                    sets.entry(path).or_default().push(n);
                }
            }
            sets
        });
        let set = self.path_to(table).and_then(|path| sets.get(&path));
        for &set in set.into_iter().flatten() {
            let set = &tree.sets[set];
            fields.all.push((set.key.map(at), at(set.value)));
            match set.key {
                Some(key) => keyed.push((key, at(set.value))),
                None => fields.loose.push(at(set.value)),
            }
        }
        let cuts = self.cuts;
        for (key, value) in keyed {
            let texts = match tree.text(key) {
                Some(text) => Some(vec![text.into()]),
                None => self.eval(at(key), &None).texts(),
            };
            match texts {
                Some(texts) => {
                    for text in texts {
                        fields.named.entry(text).or_default().push(value);
                    }
                }
                None => fields.loose.push(value),
            }
        }
        let fields = Rc::new(fields);
        if self.cuts == cuts {
            self.known_fields.insert(table, fields.clone());
        }
        fields
    }

    /// Every value of a table with its key, if it is given one.
    pub fn entries(&mut self, table: At) -> Vec<(Option<At>, At)> {
        self.steps = 0;
        self.fields(table).all.clone()
    }

    /// Everything a table holds. A number kept beside other things is only a guess, as
    /// which of them is read is not known.
    fn all_of(&mut self, table: At) -> Seen {
        let mut seen = Seen::default();
        let mut others = false;
        let fields = self.fields(table);
        for (_, value) in &fields.all {
            let one = self.eval(*value, &None);
            others |= !one.why.is_empty();
            others |= one.vals.iter().any(|val| match val {
                Val::Number { .. } => false,
                Val::Text(text, _) => !text.is_empty() && !references::is_reference(text),
                _ => true,
            });
            seen.add(&one);
        }
        if others {
            seen = seen.guessed();
            // What else it holds is no reason an id is missing.
            seen.why.clear();
        }
        seen
    }

    /// What tables hold under a name, looking through `__index` as well.
    fn field(&mut self, tables: &[At], name: &str) -> Option<Seen> {
        let mut found = None::<Seen>;
        for &table in tables {
            let fields = self.fields(table);
            let mut values = fields.named.get(name).cloned().unwrap_or_default();
            if values.is_empty() || name.bytes().all(|b| b.is_ascii_digit()) {
                values.extend(&fields.loose);
            }
            if values.is_empty() {
                for &index in fields.named.get("__index").into_iter().flatten() {
                    let behind: Vec<_> = self.eval(index, &None).tables().collect();
                    if behind.contains(&table) || self.depth >= DEEPEST {
                        continue;
                    }
                    self.depth += 1;
                    if let Some(more) = self.field(&behind, name) {
                        found.get_or_insert_default().add(&more);
                    }
                    self.depth -= 1;
                }
            }
            for value in values {
                let value = self.eval(value, &None);
                found.get_or_insert_default().add(&value);
            }
        }
        found
    }

    /// What the methods of a script set on their `self` under a name.
    fn own_field(&mut self, on: At, name: &str) -> Option<Seen> {
        let tree = self.tree(on);
        let is_self =
            |expr| matches!(tree.node(expr), Node::Name(b) if tree.bindings[*b].name == "self");
        if !is_self(on.expr) {
            return None;
        }
        let own = self.own[on.script].get_or_init(|| {
            let mut own: HashMap<_, Vec<_>> = HashMap::new();
            for set in tree.sets.iter().filter(|set| is_self(set.base)) {
                if let Some(name) = set.key.and_then(|key| tree.text(key)) {
                    let expr = set.value;
                    own.entry(name).or_default().push(At { expr, ..on });
                }
            }
            own
        });
        let mut seen = Seen::default();
        for value in own.get(name)?.clone() {
            seen.add(&self.eval(value, &None));
        }
        Some(seen)
    }

    fn index(&mut self, base: At, key: At, env: &Env) -> Seen {
        let tree = self.tree(base);
        let name = tree.text(key.expr);
        if let (Some(library), Some(name)) = (tree.builtin(base.expr), name) {
            match library {
                "_G" | "shared" => {
                    let mut seen = Seen::default();
                    for value in self.shared.get(name).cloned().unwrap_or_default() {
                        seen.add(&self.eval(value, &None));
                    }
                    if seen.vals.is_empty() && seen.why.is_empty() {
                        seen.why.insert(Why::NotSet(format!("{library}.{name}")));
                    }
                    return seen;
                }
                "math" => return Seen::why(Why::Arithmetic),
                _ => {}
            }
        }
        let on = self.eval(base, env);
        let mut seen = Seen::default();
        let tables: Vec<_> = on.tables().collect();
        if !tables.is_empty() {
            seen.why.extend(on.why.iter().cloned());
            match self.eval(key, env).texts() {
                Some(names) => {
                    for name in names {
                        let found = self
                            .field(&tables, &name)
                            .or_else(|| self.own_field(base, &name));
                        match found {
                            Some(found) => seen.add(&found),
                            None => {
                                seen.why.insert(Why::NoField(name.to_string()));
                            }
                        }
                    }
                }
                None => {
                    for table in tables {
                        seen.add(&self.all_of(table));
                    }
                }
            }
            return seen;
        }
        let mut is_object = false;
        for val in &on.vals {
            match (val, name) {
                (Val::Object(id), Some(name)) => {
                    is_object = true;
                    seen.add(&self.of_object(*id, name));
                }
                (Val::Children(id, _), _) => {
                    is_object = true;
                    let children = self.model.children(*id).unwrap_or_default();
                    seen.vals.extend(children.into_iter().map(Val::Object));
                }
                _ => {}
            }
        }
        if is_object {
            return seen;
        }
        if let Some(found) = name.and_then(|name| self.own_field(base, name)) {
            return found;
        }
        if name == Some("Value") {
            for id in self.named_like(base) {
                if is_value(self.model, id) {
                    seen.add(&self.of_object(id, "Value"));
                }
            }
            if !seen.vals.is_empty() {
                return seen;
            }
        }
        seen.why
            .extend(on.why.iter().filter(|why| why.tells_of_fields()).cloned());
        if seen.why.is_empty() {
            match name {
                Some("Text") => {
                    seen.why.insert(Why::Typed);
                }
                Some(name) => {
                    seen.why.insert(Why::Property(name.to_owned()));
                }
                None if on.why.is_empty() => {
                    seen.why.insert(Why::Parts);
                }
                None => seen.why.extend(on.why.iter().cloned()),
            }
        }
        seen
    }

    // ----- Objects of the place -----

    /// A property or child of an object.
    fn of_object(&self, id: InstanceId, name: &str) -> Seen {
        let model = self.model;
        match name {
            "Parent" => {
                return match model.parent(id) {
                    Ok(Some(parent)) => Seen::val(Val::Object(parent)),
                    _ => Seen::why(Why::NoObject("Parent".into())),
                }
            }
            "Name" => {
                let name = model.name(id).unwrap_or_default();
                return Seen::val(Val::Text(name, None));
            }
            "Value" if is_value(model, id) => {
                let value = model.get(id, "Value").unwrap_or(Value::Nil);
                return kept(&value, Origin::Object(id, None));
            }
            "Text" => return Seen::why(Why::Typed),
            "PlaceId" if id == model.root() => return Seen::why(Why::ThisPlace),
            _ => {}
        }
        match self.child(id, name) {
            Some(child) => Seen::val(Val::Object(child)),
            None => Seen::why(Why::Property(name.to_owned())),
        }
    }

    fn child(&self, id: InstanceId, name: &str) -> Option<InstanceId> {
        let child = self.model.find_first_child(id, name).ok().flatten();
        child.or_else(|| {
            let service = || self.model.service(name);
            (id == self.model.root()).then(service).flatten()
        })
    }

    /// The objects of the name an expression ends with, as `player.Folder.Id` with `Id`.
    fn named_like(&self, at: At) -> Vec<InstanceId> {
        let tree = self.tree(at);
        let name = match tree.node(at.expr) {
            Node::Index(_, key) => tree.text(*key),
            Node::Method(_, "WaitForChild" | "FindFirstChild", args) => {
                args.first().and_then(|&name| tree.text(name))
            }
            Node::Name(bind) => match tree.bindings[*bind].sources[..] {
                [Source::Expr(expr)] if !matches!(tree.node(expr), Node::Name(_)) => {
                    return self.named_like(At { expr, ..at });
                }
                _ => None,
            },
            _ => None,
        };
        name.map(|name| self.all_named(name)).unwrap_or_default()
    }

    /// Every object of the place with a name.
    fn all_named(&self, name: &str) -> Vec<InstanceId> {
        let named = self.named.get_or_init(|| {
            let mut named: HashMap<_, Vec<_>> = HashMap::new();
            for id in self
                .model
                .descendants(self.model.root())
                .unwrap_or_default()
            {
                if let Ok(name) = self.model.name(id) {
                    named.entry(name).or_default().push(id);
                }
            }
            named
        });
        named.get(name).cloned().unwrap_or_default()
    }

    fn attribute(&mut self, on: At, name: &str, env: &Env) -> Seen {
        let objects: HashSet<_> = self.eval(on, env).objects().collect();
        let mut seen = Seen::default();
        for (id, value) in self.attributes.get(name).into_iter().flatten() {
            if objects.is_empty() || objects.contains(id) {
                seen.add(&kept(value, Origin::Object(*id, Some(name.into()))));
            }
        }
        for call in self.calls.get("SetAttribute").cloned().unwrap_or_default() {
            let tree = self.tree(call);
            if let Node::Method(_, _, args) = tree.node(call.expr) {
                if let [key, expr] = args[..] {
                    if tree.text(key) == Some(name) {
                        seen.add(&self.eval(At { expr, ..call }, &None));
                    }
                }
            }
        }
        if seen.vals.is_empty() && seen.why.is_empty() {
            seen.why.insert(Why::NoObject(format!("attribute {name}")));
        }
        seen
    }

    /// What the module an expression names returns.
    fn module(&mut self, at: At, env: &Env) -> Seen {
        let named = self.eval(at, env);
        let mut modules: Vec<_> = named.objects().collect();
        if modules.is_empty() {
            if let [Val::Text(path, _)] = Vec::from_iter(&named.vals)[..] {
                modules.extend(self.module_at(self.scripts[at.script].id, path));
            }
        }
        if modules.is_empty() {
            // Reached in a way only running tells, as through a player: the one module of
            // that name.
            let named = self.named_like(at);
            if let [one] = named[..] {
                modules.push(one);
            }
        }
        self.returned(&modules)
    }

    /// What the module at the end of a path of names returns, as [`imported`] reads it.
    fn import(&mut self, from: At, path: &[&str], env: &Env) -> Seen {
        let Some(last) = path.last() else {
            return self.module(from, env);
        };
        let from = self.eval(from, env);
        let to = |id| path.iter().try_fold(id, |at, name| self.child(at, name));
        let mut modules: Vec<_> = from.objects().filter_map(to).collect();
        if modules.is_empty() {
            // As for `require`: the one module of that name.
            if let [one] = self.all_named(last)[..] {
                modules.push(one);
            }
        }
        self.returned(&modules)
    }

    /// The package `TS.getModule` finds: in the nearest `node_modules` folder that has it,
    /// going up from the script.
    fn package(&self, script: usize, scope: &str, name: &str) -> Seen {
        let mut up = Some(self.scripts[script].id);
        while let Some(at) = up {
            let path = ["node_modules", scope, name];
            if let Some(found) = path.iter().try_fold(at, |at, name| self.child(at, name)) {
                return Seen::val(Val::Object(found));
            }
            up = self.model.parent(at).ok().flatten();
        }
        Seen::why(Why::NoObject(name.to_owned()))
    }

    /// What modules return.
    fn returned(&mut self, modules: &[InstanceId]) -> Seen {
        let mut seen = Seen::default();
        for id in modules {
            let Some(&script) = self.by_object.get(id) else {
                continue;
            };
            for returned in &self.scripts[script].tree.functions[0].returns {
                if let Some(&expr) = returned.first() {
                    seen.add(&self.eval(At { script, expr }, &None));
                }
            }
        }
        if seen.vals.is_empty() && seen.why.is_empty() {
            seen.why.insert(Why::NoModule);
        }
        seen
    }

    /// The object at a path given as text to `require`: `./Ids`, `../Ids`, `@self/Ids`,
    /// `@game/ReplicatedStorage/Ids`.
    fn module_at(&self, script: InstanceId, path: &str) -> Option<InstanceId> {
        let mut parts = path.split('/');
        let parent = |id| self.model.parent(id).ok().flatten();
        let mut at = match parts.next()? {
            "." => parent(script)?,
            ".." => parent(parent(script)?)?,
            "@self" => script,
            "@game" => self.model.root(),
            _ => return None,
        };
        for part in parts {
            at = match part {
                ".." => parent(at)?,
                name => self.child(at, name)?,
            };
        }
        Some(at)
    }

    // ----- Calls -----

    /// The result at a place of a call. Anything else has one, itself.
    fn result(&mut self, at: At, n: usize, env: &Env) -> Seen {
        let tree = self.tree(at);
        let of = |expr| At { expr, ..at };
        let first = |this: &mut Self, args: &[ExprId]| match args.first() {
            Some(&expr) => (*this.eval(of(expr), env)).clone(),
            None => Seen::default(),
        };
        let everything = |this: &mut Self, args: &[ExprId]| {
            let list = first(this, args);
            let mut seen = Seen::default();
            seen.why.extend(list.why.iter().cloned());
            for table in list.tables() {
                seen.add(&this.all_of(table));
            }
            seen
        };
        match tree.node(at.expr) {
            Node::Call(callee, args) => {
                let all = |args: &[ExprId]| args.iter().map(|&expr| of(expr)).collect::<Vec<_>>();
                if let Some((from, path)) = imported(tree, at.expr) {
                    return self.import(of(from), &path, env);
                }
                match runtime_call(tree, at.expr, "getModule").as_deref() {
                    Some([scope, name]) => {
                        if let (Some(scope), Some(name)) = (tree.text(*scope), tree.text(*name)) {
                            return self.package(at.script, scope, name);
                        }
                    }
                    // The scope is `@rbxts` when none is given.
                    Some([name]) => {
                        if let Some(name) = tree.text(*name) {
                            return self.package(at.script, "@rbxts", name);
                        }
                    }
                    _ => {}
                }
                match tree.builtin(*callee) {
                    Some("tostring" | "tonumber") => return first(self, args),
                    Some("assert") => return first(self, args.get(n..).unwrap_or_default()),
                    Some("setmetatable") => {
                        // Its methods are in the second.
                        let mut seen = Seen::default();
                        for &arg in args.iter().take(2) {
                            seen.add(&self.eval(of(arg), env));
                        }
                        return seen;
                    }
                    Some("require") => {
                        return match args.first() {
                            Some(&module) => self.module(of(module), env),
                            None => Seen::default(),
                        }
                    }
                    Some("unpack" | "next") => return everything(self, args),
                    Some("type" | "typeof") => return Seen::default(),
                    Some(name @ ("pcall" | "xpcall")) => {
                        let Some(n) = n.checked_sub(1) else {
                            return Seen::default();
                        };
                        let called = first(self, args);
                        let rest = if name == "pcall" { 1 } else { 2 };
                        let given = all(args.get(rest..).unwrap_or_default());
                        return self.results_of(&called, given, n, env, "pcall");
                    }
                    _ => {}
                }
                match tree.library(*callee) {
                    Some(
                        ("table", "freeze" | "clone")
                        | ("math", "floor" | "round" | "ceil" | "abs")
                        | ("string", "gsub" | "match")
                        | ("coroutine", "wrap"),
                    ) => return first(self, args),
                    Some(("table", "unpack" | "remove")) => return everything(self, args),
                    Some(("string", "format")) => {
                        let Some((&text, args)) = args.split_first() else {
                            return Seen::default();
                        };
                        return self.formatted(of(text), &all(args), env);
                    }
                    Some(("math", _)) => return Seen::why(Why::Arithmetic),
                    _ => {}
                }
                let called = self.eval(of(*callee), env);
                let name = self.words_of(of(*callee));
                self.results_of(&called, all(args), n, env, &name)
            }
            Node::Method(on, name, args) => {
                let on = of(*on);
                let called = self.method(on, name, env);
                if called.functions().next().is_some() {
                    let mut given = vec![on];
                    given.extend(args.iter().map(|&expr| of(expr)));
                    return self.results_of(&called, given, n, env, name);
                }
                self.engine_method(on, name, args, env)
            }
            _ if n == 0 => (*self.eval(at, env)).clone(),
            _ => Seen::default(),
        }
    }

    /// The functions a method call may be of.
    fn method(&mut self, on: At, name: &str, env: &Env) -> Seen {
        let tables: Vec<_> = self.eval(on, env).tables().collect();
        self.field(&tables, name)
            .or_else(|| self.own_field(on, name))
            .unwrap_or_default()
    }

    fn results_of(
        &mut self,
        called: &Seen,
        args: Vec<At>,
        n: usize,
        env: &Env,
        name: &str,
    ) -> Seen {
        let mut seen = Seen::default();
        let mut any = false;
        for at in called.functions() {
            any = true;
            let Node::Function(function) = *self.node(at) else {
                continue;
            };
            let mut frame = env.as_ref();
            while let Some(inside) = frame {
                if (inside.script, inside.function) == (at.script, function) {
                    break;
                }
                frame = inside.env.as_ref();
            }
            if frame.is_some() {
                // It calls itself: its other returns are what it gives in the end.
                self.cuts += 1;
                continue;
            }
            let inside = Some(Rc::new(Frame {
                script: at.script,
                function,
                args: args.clone(),
                env: env.clone(),
            }));
            for returned in &self.scripts[at.script].tree.functions[function].returns {
                let of = |expr| At { expr, ..at };
                match (returned.get(n), returned.last()) {
                    (Some(&value), _) => seen.add(&self.eval(of(value), &inside)),
                    (None, Some(&last)) => {
                        let n = n + 1 - returned.len();
                        seen.add(&self.result(of(last), n, &inside));
                    }
                    _ => {}
                }
            }
        }
        if !any {
            let outside = called.why.iter().filter(|why| why.is_outside());
            seen.why.extend(outside.cloned());
            if seen.why.is_empty() {
                seen.why.insert(Why::Result(name.to_owned()));
            }
        }
        seen
    }

    /// `string.format`: a text of one number is that number.
    fn formatted(&mut self, text: At, args: &[At], env: &Env) -> Seen {
        let texts = self.eval(text, env).texts().unwrap_or_default();
        let [text] = &texts[..] else {
            return Seen::why(Why::Parts);
        };
        if references::is_reference(text) {
            return Seen::default();
        }
        match (references::format_mark(text), args.first()) {
            (Some(length), Some(&arg)) if length == text.len() => (*self.eval(arg, env)).clone(),
            _ => Seen::why(Why::Parts),
        }
    }

    fn engine_method(&mut self, on: At, name: &str, args: &[ExprId], env: &Env) -> Seen {
        let given = |this: &mut Self| -> Vec<Rc<str>> {
            let arg = args.first().map(|&expr| this.eval(At { expr, ..on }, env));
            arg.and_then(|arg| arg.texts()).unwrap_or_default()
        };
        match name {
            "format" => {
                let args: Vec<_> = args.iter().map(|&expr| At { expr, ..on }).collect();
                self.formatted(on, &args, env)
            }
            "gsub" | "match" | "Clone" => (*self.eval(on, env)).clone(),
            "GetService" | "FindService" => {
                let mut seen = Seen::default();
                for name in given(self) {
                    match self.model.service(&name) {
                        Some(id) => seen.vals.insert(Val::Object(id)),
                        None => seen.why.insert(Why::NoObject(name.to_string())),
                    };
                }
                seen
            }
            "WaitForChild"
            | "FindFirstChild"
            | "FindFirstAncestor"
            | "FindFirstChildOfClass"
            | "FindFirstChildWhichIsA" => {
                let on = self.eval(on, env);
                let mut seen = Seen::default();
                for wanted in given(self) {
                    let found = |id| match name {
                        "FindFirstAncestor" => {
                            let mut up = self.model.parent(id).ok().flatten();
                            while up.is_some_and(|id| {
                                self.model.name(id).is_ok_and(|name| name != wanted)
                            }) {
                                up = self.model.parent(up?).ok().flatten();
                            }
                            up
                        }
                        "WaitForChild" | "FindFirstChild" => self.child(id, &wanted),
                        _ => {
                            let mut children = self.model.children(id).ok()?.into_iter();
                            children.find(|&id| self.model.is_a(id, &wanted).unwrap_or(false))
                        }
                    };
                    let objects: Vec<_> = on.objects().filter_map(found).collect();
                    if objects.is_empty() {
                        seen.why.insert(Why::NoObject(wanted.to_string()));
                    }
                    seen.vals.extend(objects.into_iter().map(Val::Object));
                }
                if seen.vals.is_empty() && seen.why.is_empty() {
                    seen.why.insert(Why::Result(name.to_owned()));
                }
                seen
            }
            "GetChildren" | "GetDescendants" => {
                let on = self.eval(on, env);
                let mut seen = Seen::default();
                seen.why.extend(on.why.iter().cloned());
                let all = name == "GetDescendants";
                seen.vals
                    .extend(on.objects().map(|id| Val::Children(id, all)));
                seen
            }
            "GetAttribute" => {
                let mut seen = Seen::default();
                let names = given(self);
                if names.is_empty() {
                    seen.why.insert(Why::Result(name.to_owned()));
                }
                for name in names {
                    seen.add(&self.attribute(on, &name, env));
                }
                seen
            }
            "GetAsync" | "UpdateAsync" | "IncrementAsync" | "SetAsync" | "RemoveAsync"
            | "GetSortedAsync" | "GetCurrentPage" | "GetVersionAsync" => {
                let web = self.model.service("HttpService");
                let is_web = self.eval(on, env).objects().any(|id| Some(id) == web);
                Seen::why(if is_web { Why::Web } else { Why::Store })
            }
            "RequestAsync" | "PostAsync" | "JSONDecode" => Seen::why(Why::Web),
            "InvokeServer" | "InvokeClient" | "GetJoinData" | "GetLocalPlayerTeleportData" => {
                Seen::why(Why::Remote)
            }
            _ => {
                let on = self.eval(on, env);
                let outside: BTreeSet<_> =
                    on.why.iter().filter(|w| w.is_outside()).cloned().collect();
                if outside.is_empty() {
                    return Seen::why(Why::Result(name.to_owned()));
                }
                Seen {
                    why: outside,
                    ..Seen::default()
                }
            }
        }
    }

    /// An expression in words, for a message: `Ids.Pick`.
    pub fn words_of(&self, at: At) -> String {
        let tree = self.tree(at);
        match tree.node(at.expr) {
            Node::Name(bind) => tree.bindings[*bind].name.to_owned(),
            Node::Index(base, key) => {
                let base = self.words_of(At { expr: *base, ..at });
                format!("{base}.{}", tree.text(*key).unwrap_or("?"))
            }
            _ => "a function".to_owned(),
        }
    }

    /// The calls of a function: by its variable, or by the name of the field it is in,
    /// from any script that reaches it.
    pub fn sites(&mut self, script: usize, function: FnId) -> Rc<Sites> {
        let key = (script, function);
        if let Some(known) = self.known_sites.get(&key) {
            return known.clone();
        }
        if !self.doing_sites.insert(key) {
            self.cuts += 1;
            return Rc::default();
        }
        let cuts = self.cuts;
        let sites = Rc::new(self.find_sites(script, function));
        self.doing_sites.remove(&key);
        if self.cuts == cuts {
            self.known_sites.insert(key, sites.clone());
        }
        sites
    }

    fn find_sites(&mut self, script: usize, function: FnId) -> Sites {
        let mut found = Sites::default();
        let tree = &self.scripts[script].tree;
        let Some(expr) = tree.functions[function].expr else {
            return found;
        };
        let itself = At { script, expr };
        let mut names = BTreeSet::new();
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();
        let mut ways = vec![expr];
        while let Some(way) = ways.pop() {
            if !seen.insert(way) {
                continue;
            }
            match tree.exprs[way].goes {
                Goes::Into(into) => match tree.node(into) {
                    Node::Call(callee, args) => {
                        let rest = match (tree.builtin(*callee), tree.library(*callee)) {
                            _ if *callee == way => Some(0),
                            (Some("pcall" | "spawn"), _)
                            | (_, Some(("task", "spawn" | "defer") | ("coroutine", "wrap"))) => {
                                Some(1)
                            }
                            (Some("xpcall" | "delay"), _) | (_, Some(("task", "delay"))) => Some(2),
                            _ => None,
                        };
                        if let Some(rest) = rest {
                            let args = args.get(rest..).unwrap_or_default();
                            found.sites.push(Site {
                                call: At { script, expr: into },
                                args: args.iter().map(|&expr| At { script, expr }).collect(),
                                guess: false,
                            });
                        }
                    }
                    Node::Method(on, "Connect" | "Once" | "ConnectParallel", _) => {
                        let remote = matches!(tree.node(*on), Node::Index(_, key)
                            if matches!(tree.text(*key), Some("OnServerEvent" | "OnClientEvent")));
                        found
                            .why
                            .insert(if remote { Why::Remote } else { Why::Event });
                    }
                    Node::Table(items) => {
                        let item = items.iter().find(|(_, value)| *value == way);
                        names.extend(item.and_then(|(key, _)| tree.text((*key)?)));
                    }
                    Node::Either(_) => ways.push(into),
                    _ => {}
                },
                Goes::Bound(bind) => ways.extend(&tree.bindings[bind].reads),
                Goes::Set(set) => match tree.sets[set].key.and_then(|key| tree.text(key)) {
                    Some("OnServerInvoke" | "OnClientInvoke") => {
                        found.why.insert(Why::Remote);
                    }
                    name => names.extend(name),
                },
                Goes::Returned(0) => candidates.extend(&self.module_calls),
                _ => {}
            }
        }
        for name in &names {
            candidates.extend(self.calls.get(name).into_iter().flatten());
        }
        for call in candidates {
            if self.steps > self.most_steps {
                // Nothing more of any of them would be told.
                self.cuts += 1;
                break;
            }
            let tree = self.tree(call);
            let of = |expr| At { expr, ..call };
            let (called, mut args, name) = match tree.node(call.expr) {
                Node::Method(on, name, _) => {
                    let on = of(*on);
                    (Rc::new(self.method(on, name, &None)), vec![on], Some(*name))
                }
                Node::Call(callee, _) => {
                    let name = match tree.node(*callee) {
                        Node::Index(_, key) => tree.text(*key),
                        _ => None,
                    };
                    (self.eval(of(*callee), &None), Vec::new(), name)
                }
                _ => continue,
            };
            let certain = called.functions().any(|at| at == itself);
            // Of something only running tells, as `self.sounds:PlayId(5)`: taken when the
            // place has one function of that name.
            let guess = !certain
                && called.functions().next().is_none()
                && name.is_some_and(|name| self.functions.get(name) == Some(&1));
            if !certain && !guess {
                continue;
            }
            if let Node::Method(_, _, given) | Node::Call(_, given) = tree.node(call.expr) {
                args.extend(given.iter().map(|&expr| of(expr)));
            }
            found.sites.push(Site { call, args, guess });
        }
        found
    }

    /// The frame of looking at a function for one of its calls.
    pub fn frame(&self, script: usize, function: FnId, site: &Site) -> Env {
        Some(Rc::new(Frame {
            script,
            function,
            args: site.args.clone(),
            env: None,
        }))
    }

    /// The function an expression is what is returned by, straight or through a variable.
    pub fn returned_by(&self, at: At) -> Option<FnId> {
        let tree = self.tree(at);
        let mut expr = at.expr;
        for _ in 0..DEEPEST {
            match tree.exprs[expr].goes {
                Goes::Returned(function) => return (function != 0).then_some(function),
                Goes::Into(into) => {
                    let wraps = match tree.node(into) {
                        Node::Either(_) | Node::Join(_) | Node::And(..) => true,
                        Node::Call(callee, _) => {
                            tree.library(*callee) == Some(("string", "format"))
                                || tree.builtin(*callee) == Some("tostring")
                        }
                        Node::Method(_, name, _) => *name == "format",
                        _ => false,
                    };
                    if !wraps {
                        return None;
                    }
                    expr = into;
                }
                Goes::Bound(bind) => match tree.bindings[bind].reads[..] {
                    [read] => expr = read,
                    _ => return None,
                },
                _ => return None,
            }
        }
        None
    }

    /// What kind of asset an expression is, from the property it comes to be set to or the
    /// call it is given to.
    pub fn kind(&mut self, at: At) -> Option<AssetKind> {
        self.steps = 0;
        self.kind_of(at, &mut HashSet::new())
    }

    fn kind_of(&mut self, at: At, seen: &mut HashSet<At>) -> Option<AssetKind> {
        if !seen.insert(at) || seen.len() > MOST_TEXTS {
            return None;
        }
        let tree = self.tree(at);
        let of = |expr| At { expr, ..at };
        match self.goes(at) {
            Goes::Nowhere => None,
            Goes::Set(set) => {
                let name = tree.text(tree.sets[set].key?)?;
                references::kind_of(None, name)
            }
            Goes::Bound(bind) => {
                let reads = &tree.bindings[bind].reads;
                reads.iter().find_map(|&read| self.kind_of(of(read), seen))
            }
            Goes::Returned(function) => {
                let sites = self.sites(at.script, function);
                let mut sites = sites.sites.iter();
                sites.find_map(|site| self.kind_of(site.call, seen))
            }
            Goes::Into(into) => match tree.node(into) {
                Node::Table(items) => {
                    let (key, _) = items.iter().find(|(_, value)| *value == at.expr)?;
                    references::kind_of(None, tree.text((*key)?)?)
                }
                Node::Join(_) | Node::Either(_) | Node::And(..) => self.kind_of(of(into), seen),
                Node::Call(callee, args) => {
                    if let Some(kind) = loaded_by(tree, into) {
                        return kind;
                    }
                    let passes = matches!(tree.builtin(*callee), Some("tostring" | "tonumber"))
                        || matches!(
                            tree.library(*callee),
                            Some(("string", "format") | ("Content", "fromUri"))
                        );
                    if passes {
                        return self.kind_of(of(into), seen);
                    }
                    let n = args.iter().position(|&arg| arg == at.expr)?;
                    let called = self.eval(of(*callee), &None);
                    self.kind_in(&called, n, seen)
                }
                Node::Method(on, name, args) => {
                    if let Some(kind) = loaded_by(tree, into) {
                        return kind;
                    }
                    if *name == "format" {
                        return self.kind_of(of(into), seen);
                    }
                    let n = args.iter().position(|&arg| arg == at.expr)?;
                    let called = self.method(of(*on), name, &None);
                    self.kind_in(&called, n + 1, seen)
                }
                _ => None,
            },
        }
    }

    /// The kind an argument is used as in the functions it is given to.
    fn kind_in(&mut self, called: &Seen, n: usize, seen: &mut HashSet<At>) -> Option<AssetKind> {
        called.functions().find_map(|function| {
            let tree = self.tree(function);
            let Node::Function(id) = tree.node(function.expr) else {
                return None;
            };
            let bind = *tree.functions[*id].params.get(n)?;
            let mut reads = tree.bindings[bind].reads.iter();
            reads.find_map(|&expr| self.kind_of(At { expr, ..function }, seen))
        })
    }

    /// The outermost table a number is written in.
    pub fn root_table(&self, at: At) -> Option<At> {
        let tree = self.tree(at);
        let mut table = None;
        let mut expr = at.expr;
        while let Goes::Into(into) = tree.exprs[expr].goes {
            if matches!(tree.node(into), Node::Table(_)) {
                table = Some(At { expr: into, ..at });
            }
            expr = into;
        }
        table
    }

    /// The names on the way to a value where it is written, the outermost first: of the
    /// variable or module, then of each field.
    pub fn names_to(&self, at: At) -> Vec<String> {
        let tree = self.tree(at);
        let mut names = Vec::new();
        let mut expr = at.expr;
        loop {
            match tree.exprs[expr].goes {
                Goes::Into(into) => {
                    if let Node::Table(items) = tree.node(into) {
                        let item = items.iter().find(|(_, value)| *value == expr);
                        let key = item.and_then(|(key, _)| tree.text((*key)?));
                        names.push(key.unwrap_or_default().to_owned());
                    }
                    expr = into;
                }
                Goes::Bound(bind) => {
                    names.push(tree.bindings[bind].name.to_owned());
                    break;
                }
                Goes::Set(set) => {
                    let set = &tree.sets[set];
                    let key = set.key.and_then(|key| tree.text(key));
                    names.push(key.unwrap_or_default().to_owned());
                    names.push(self.words_of(At {
                        expr: set.base,
                        ..at
                    }));
                    break;
                }
                Goes::Returned(0) => {
                    let name = self.model.name(self.scripts[at.script].id);
                    names.push(name.unwrap_or_default().to_string());
                    break;
                }
                _ => {
                    names.push(String::new());
                    break;
                }
            }
        }
        names.reverse();
        names
    }
}

/// What a call loads, if it loads an asset by the id it is given.
pub fn loaded_by(tree: &Tree<'_>, call: ExprId) -> Option<Option<AssetKind>> {
    let name = match tree.node(call) {
        Node::Method(_, name, _) => name,
        Node::Call(callee, _) => match tree.node(*callee) {
            Node::Index(_, key) => tree.text(*key)?,
            _ => {
                let require = tree.builtin(*callee) == Some("require");
                return require.then_some(Some(AssetKind::Module));
            }
        },
        _ => return None,
    };
    Some(match name {
        "LoadAsset" | "LoadAssetAsync" | "GetObjects" | "GetObjectsAsync" => Some(AssetKind::Model),
        "GetKeyframeSequence"
        | "GetKeyframeSequenceAsync"
        | "GetKeyframeSequenceById"
        | "GetAnimationClip"
        | "GetAnimationClipAsync"
        | "GetAnimationClipById" => Some(AssetKind::Animation),
        "fromAssetId" => None,
        "fromId" => Some(AssetKind::Font),
        _ => return None,
    })
}

/// Whether an expression is what a module returns: `require(module)`, or the same as
/// roblox-ts writes it.
pub fn gives_module(tree: &Tree<'_>, expr: ExprId) -> bool {
    let require = matches!(tree.node(expr), Node::Call(callee, _)
        if tree.builtin(*callee) == Some("require"));
    require || imported(tree, expr).is_some()
}

/// The `require` of roblox-ts, `TS.import(script, from, "Common", "ids")`: the object its
/// path starts from, and the names from there to the module.
fn imported<'t>(tree: &Tree<'t>, call: ExprId) -> Option<(ExprId, Vec<&'t str>)> {
    let args = runtime_call(tree, call, "import")?;
    let (&from, path) = args.split_first()?;
    let path: Option<Vec<_>> = path.iter().map(|&name| tree.text(name)).collect();
    Some((from, path?))
}

/// What a call of a function of roblox-ts's runtime library is given after the script that
/// calls it. The library is told by that first argument, whatever variable it is in.
fn runtime_call(tree: &Tree<'_>, call: ExprId, name: &str) -> Option<Vec<ExprId>> {
    let Node::Call(callee, args) = tree.node(call) else {
        return None;
    };
    let Node::Index(_, key) = tree.node(*callee) else {
        return None;
    };
    let (&script, rest) = args.split_first()?;
    let is_it = tree.text(*key) == Some(name) && tree.builtin(script) == Some("script");
    is_it.then(|| rest.to_vec())
}

/// Whether a text is a number, and not a word that reads as one, as `Infinity`.
fn is_number(text: &str) -> bool {
    text.contains(|c: char| c.is_ascii_digit()) && ids::looks_like_number(text)
}

fn is_value(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, "ValueBase").unwrap_or(false)
}

/// What an object keeps, as a script reads it.
fn kept(value: &Value, origin: Origin) -> Seen {
    let text = match value {
        Value::Int(n) => n.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(text) if !is_number(text) => {
            return Seen::val(Val::Text(text.clone(), None));
        }
        Value::String(text) => text.trim().to_owned(),
        _ => return Seen::default(),
    };
    Seen::val(Val::Number {
        origin,
        text: text.into(),
        guess: false,
    })
}
