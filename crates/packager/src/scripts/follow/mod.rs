//! Works out what an expression in a script can be, from the scripts and the place as
//! they are written. Nothing is run.
//!
//! It goes backwards from the expression: a variable is each thing it is set to, a field
//! is what its table holds, a function's argument is what its calls give it, a module is
//! what its script returns, an object is the one at that path in the place. What only
//! running the game would tell is given as a [`Why`] instead. Which branch is taken, and
//! in which order things are set, is not looked at, so an answer is everything a value
//! may be at any time.

mod calls;
mod objects;
mod seen;
mod tables;
mod uses;

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};

use crate::asset_refs::{ids, references};
use crate::scripts::follow::seen::is_number;
pub use crate::scripts::follow::seen::{Origin, Seen, Val, Why};
pub use crate::scripts::follow::uses::loaded_by;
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
