//! Reads Luau source into a tree for the asset scan: its words, what each expression
//! is made of, and which variable each name is. Nothing is run.
//!
//! It is not a compiler's parser. It takes everything Luau takes, leaves types out, and
//! where it does not follow the source it skips a word and goes on, so a source cut
//! short is read as far as it goes. Names are tied to their variables as they are read,
//! so two variables of one name are never mixed up.

use std::collections::HashMap;

pub type ExprId = usize;
pub type BindId = usize;
pub type FnId = usize;

/// How deep expressions and blocks may be inside one another. More is skipped: it keeps
/// a source made to be deep from running the reader out of stack.
const DEEPEST: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Word<'s> {
    Name(&'s str),
    /// What a string holds, escapes left as they are: none is used in a reference.
    Text(&'s str),
    /// A number as written.
    Number(&'s str),
    /// Any other sign, two-letter ones whole: `~=` is `==`, every other comparison is `<`, and
    /// one that sets what it works on, as `*=`, is `+=` whatever it works out, but for
    /// `..=`.
    Sign(&'static str),
}

/// An interpolated string with something in it starts and ends so, and each `{ }` in it.
pub(super) const TICK: &str = "`";
pub(super) const TICK_END: &str = "`.";
const HOLE: &str = "`{";
const HOLE_END: &str = "}`";

/// An expression, as far as the scan needs to know it.
#[derive(Clone, Debug)]
pub enum Node<'s> {
    Text(&'s str),
    /// A number as written.
    Number(&'s str),
    /// A number as written after a minus.
    Minus(&'s str),
    /// `nil`, `true` or `false`.
    Plain,
    /// Pieces put end to end, by `..` or in an interpolated string.
    Join(Vec<ExprId>),
    Name(BindId),
    Index(ExprId, ExprId),
    Call(ExprId, Vec<ExprId>),
    Method(ExprId, &'s str, Vec<ExprId>),
    /// Each item with its key, if it is given one.
    Table(Vec<(Option<ExprId>, ExprId)>),
    Function(FnId),
    /// One of these: `a or b`, `if c then a else b`.
    Either(Vec<ExprId>),
    /// The second, when the first holds.
    And(ExprId, ExprId),
    /// Worked out by arithmetic or a comparison.
    Worked(Vec<ExprId>),
    /// Whether these are equal, or are not.
    Equal(Vec<ExprId>),
    /// `...`
    Rest,
}

/// Where an expression's value goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goes {
    Nowhere,
    Into(ExprId),
    Bound(BindId),
    /// To a field: a place in [`Tree::sets`].
    Set(usize),
    Returned(FnId),
}

#[derive(Clone, Debug)]
pub struct Expr<'s> {
    pub node: Node<'s>,
    pub line: usize,
    pub goes: Goes,
}

/// Where a variable's value comes from.
#[derive(Clone, Copy, Debug)]
pub enum Source {
    Expr(ExprId),
    /// The result at a place, from 0, of a call.
    Result(ExprId, usize),
    /// The argument at a place of a function.
    Param(FnId, usize),
    /// `self` in a method of what is named.
    SelfOf(ExprId),
    /// The variable at a place of a `for ... in`.
    Each(ExprId, usize),
    /// A `for i = 1, n`.
    Counter,
}

#[derive(Clone, Debug)]
pub struct Binding<'s> {
    pub name: &'s str,
    pub global: bool,
    pub sources: Vec<Source>,
    pub reads: Vec<ExprId>,
}

/// `base[key] = value`; without a key, one added to the end of a list.
#[derive(Clone, Copy, Debug)]
pub struct Set {
    pub base: ExprId,
    pub key: Option<ExprId>,
    pub value: ExprId,
}

#[derive(Clone, Debug, Default)]
pub struct Function<'s> {
    pub name: Option<&'s str>,
    pub params: Vec<BindId>,
    /// The function's own expression; the script itself has none.
    pub expr: Option<ExprId>,
    /// What each `return` gives.
    pub returns: Vec<Vec<ExprId>>,
}

#[derive(Clone, Debug, Default)]
pub struct Tree<'s> {
    pub exprs: Vec<Expr<'s>>,
    pub bindings: Vec<Binding<'s>>,
    pub sets: Vec<Set>,
    /// The first is the script itself.
    pub functions: Vec<Function<'s>>,
}

impl<'s> Tree<'s> {
    pub fn node(&self, expr: ExprId) -> &Node<'s> {
        &self.exprs[expr].node
    }

    /// The text of a string written out.
    pub fn text(&self, expr: ExprId) -> Option<&'s str> {
        match self.node(expr) {
            Node::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The name of a global nothing in the script sets, as Luau's own are.
    pub fn builtin(&self, expr: ExprId) -> Option<&'s str> {
        let Node::Name(name) = self.node(expr) else {
            return None;
        };
        let binding = &self.bindings[*name];
        (binding.global && binding.sources.is_empty()).then_some(binding.name)
    }

    /// The library and name of one of Luau's own functions, as `string` and `format`.
    pub fn library(&self, expr: ExprId) -> Option<(&'s str, &'s str)> {
        let Node::Index(base, key) = self.node(expr) else {
            return None;
        };
        Some((self.builtin(*base)?, self.text(*key)?))
    }
}

/// Reads a source.
pub fn parse(source: &str) -> Tree<'_> {
    let mut parser = Parser {
        words: words(source),
        at: 0,
        tree: Tree::default(),
        scope: Vec::new(),
        globals: HashMap::new(),
        inside: vec![0],
        depth: 0,
    };
    parser.tree.functions.push(Function::default());
    while parser.at < parser.words.len() {
        parser.block();
        // An `end` with nothing to end.
        parser.at += 1;
    }
    parser.tree
}

struct Parser<'s> {
    words: Vec<(Word<'s>, usize)>,
    at: usize,
    tree: Tree<'s>,
    /// The local variables seen from here, the nearest last.
    scope: Vec<(&'s str, BindId)>,
    globals: HashMap<&'s str, BindId>,
    /// The functions being read, the innermost last.
    inside: Vec<FnId>,
    depth: usize,
}

const KEYWORDS: [&str; 21] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

impl<'s> Parser<'s> {
    fn word(&self, ahead: usize) -> Option<Word<'s>> {
        self.words.get(self.at + ahead).map(|(word, _)| *word)
    }

    fn line(&self) -> usize {
        let at = self.at.min(self.words.len().saturating_sub(1));
        self.words.get(at).map_or(1, |(_, line)| *line)
    }

    fn is_sign(&self, sign: &str) -> bool {
        matches!(self.word(0), Some(Word::Sign(s)) if s == sign)
    }

    fn is_name(&self, name: &str) -> bool {
        matches!(self.word(0), Some(Word::Name(n)) if n == name)
    }

    fn take_sign(&mut self, sign: &str) -> bool {
        let is = self.is_sign(sign);
        self.at += usize::from(is);
        is
    }

    fn take_name(&mut self, name: &str) -> bool {
        let is = self.is_name(name);
        self.at += usize::from(is);
        is
    }

    /// Takes a name that is not one of Luau's own words.
    fn take_any_name(&mut self) -> Option<&'s str> {
        match self.word(0) {
            Some(Word::Name(name)) if !KEYWORDS.contains(&name) => {
                self.at += 1;
                Some(name)
            }
            _ => None,
        }
    }

    // ----- What is made -----

    fn goes(&mut self, expr: ExprId, goes: Goes) {
        self.tree.exprs[expr].goes = goes;
    }

    fn make(&mut self, node: Node<'s>, line: usize) -> ExprId {
        let id = self.tree.exprs.len();
        let mut parts = Vec::new();
        match &node {
            Node::Join(of) | Node::Either(of) | Node::Worked(of) | Node::Equal(of) => {
                parts.extend(of);
            }
            Node::Index(a, b) | Node::And(a, b) => parts.extend([a, b]),
            Node::Call(on, args) | Node::Method(on, _, args) => {
                parts.push(*on);
                parts.extend(args);
            }
            Node::Table(items) => {
                for (key, value) in items {
                    parts.extend(key);
                    parts.push(*value);
                }
            }
            _ => {}
        }
        for part in parts {
            self.goes(part, Goes::Into(id));
        }
        self.tree.exprs.push(Expr {
            node,
            line,
            goes: Goes::Nowhere,
        });
        id
    }

    fn bind(&mut self, name: &'s str, global: bool) -> BindId {
        self.tree.bindings.push(Binding {
            name,
            global,
            sources: Vec::new(),
            reads: Vec::new(),
        });
        self.tree.bindings.len() - 1
    }

    fn local(&mut self, name: &'s str) -> BindId {
        let id = self.bind(name, false);
        self.scope.push((name, id));
        id
    }

    fn find(&mut self, name: &'s str) -> BindId {
        if let Some((_, id)) = self.scope.iter().rev().find(|(n, _)| *n == name) {
            return *id;
        }
        if let Some(id) = self.globals.get(name) {
            return *id;
        }
        let id = self.bind(name, true);
        self.globals.insert(name, id);
        id
    }

    fn read_name(&mut self, name: &'s str, line: usize) -> ExprId {
        let bind = self.find(name);
        let expr = self.make(Node::Name(bind), line);
        self.tree.bindings[bind].reads.push(expr);
        expr
    }

    /// Gives each variable of a list its value from a list of expressions.
    fn give(&mut self, binds: &[BindId], values: &[ExprId]) {
        for (n, &bind) in binds.iter().enumerate() {
            let source = match values.get(n) {
                Some(&value) => {
                    self.goes(value, Goes::Bound(bind));
                    Source::Expr(value)
                }
                None => match values.last() {
                    Some(&last) => Source::Result(last, n + 1 - values.len()),
                    None => continue,
                },
            };
            self.tree.bindings[bind].sources.push(source);
        }
    }

    /// Sets a variable or a field.
    fn assign(&mut self, target: ExprId, value: ExprId) {
        match *self.tree.node(target) {
            Node::Name(bind) => self.give(&[bind], &[value]),
            Node::Index(base, key) => {
                self.goes(value, Goes::Set(self.tree.sets.len()));
                let key = Some(key);
                self.tree.sets.push(Set { base, key, value });
            }
            _ => {}
        }
    }

    // ----- Statements -----

    /// Reads statements up to the word that ends the block, which is left.
    fn block(&mut self) {
        let outer = self.scope.len();
        self.statements();
        self.scope.truncate(outer);
    }

    fn statements(&mut self) {
        while let Some(word) = self.word(0) {
            if matches!(word, Word::Name("end" | "else" | "elseif" | "until")) {
                return;
            }
            let before = self.at;
            if self.depth < DEEPEST {
                self.depth += 1;
                self.statement();
                self.depth -= 1;
            }
            if self.at == before {
                self.skip();
            }
        }
    }

    /// Passes a word that was not expected. A string is kept, as it may be a reference.
    fn skip(&mut self) {
        if let Some(Word::Text(text)) = self.word(0) {
            let line = self.line();
            self.make(Node::Text(text), line);
        }
        self.at += 1;
    }

    fn end(&mut self) {
        self.take_name("end");
    }

    fn statement(&mut self) {
        let Some(word) = self.word(0) else {
            return;
        };
        let next = self.word(1);
        let named = matches!(next, Some(Word::Name(name)) if !KEYWORDS.contains(&name));
        match word {
            Word::Name("local") => {
                self.at += 1;
                self.local_statement();
            }
            Word::Name("const") if named => {
                self.at += 1;
                self.local_statement();
            }
            Word::Name("function") => {
                self.at += 1;
                self.function_statement();
            }
            Word::Name("if") => {
                self.at += 1;
                loop {
                    self.expr();
                    self.take_name("then");
                    self.block();
                    if self.take_name("elseif") {
                        continue;
                    }
                    if self.take_name("else") {
                        self.block();
                    }
                    break;
                }
                self.end();
            }
            Word::Name("while") => {
                self.at += 1;
                self.expr();
                self.take_name("do");
                self.block();
                self.end();
            }
            Word::Name("do") => {
                self.at += 1;
                self.block();
                self.end();
            }
            Word::Name("repeat") => {
                self.at += 1;
                let outer = self.scope.len();
                self.statements();
                // What it ends on sees the block's own variables.
                if self.take_name("until") {
                    self.expr();
                }
                self.scope.truncate(outer);
            }
            Word::Name("for") => {
                self.at += 1;
                self.for_statement();
            }
            Word::Name("return") => {
                self.at += 1;
                let values = self.list();
                let inside = self.inside[self.inside.len() - 1];
                for &value in &values {
                    self.goes(value, Goes::Returned(inside));
                }
                self.tree.functions[inside].returns.push(values);
            }
            Word::Name("break") => self.at += 1,
            Word::Name("continue")
                if !matches!(
                    next,
                    Some(Word::Sign("=" | "." | "[" | "(" | ":" | "," | "+=" | "..="))
                ) =>
            {
                self.at += 1;
            }
            Word::Name("export") if next == Some(Word::Name("type")) => self.at += 1,
            Word::Name("type") if next == Some(Word::Name("function")) => {
                self.at += 2;
                self.function_statement();
            }
            Word::Name("type") if named => {
                self.at += 2;
                self.angles();
                if self.take_sign("=") {
                    self.skip_type();
                }
            }
            Word::Sign("@") => {
                self.at += 1;
                if self.is_sign("[") {
                    self.brackets();
                } else {
                    self.take_any_name();
                }
            }
            _ => self.expression_statement(),
        }
    }

    fn local_statement(&mut self) {
        if self.take_name("function") {
            if let Some(name) = self.take_any_name() {
                let bind = self.local(name);
                let function = self.function(Some(name), None);
                self.give(&[bind], &[function]);
            }
            return;
        }
        let names = self.names();
        let values = if self.take_sign("=") {
            self.list()
        } else {
            Vec::new()
        };
        let binds: Vec<_> = names.into_iter().map(|name| self.local(name)).collect();
        self.give(&binds, &values);
    }

    /// Names, their types left out.
    fn names(&mut self) -> Vec<&'s str> {
        let mut names = Vec::new();
        while let Some(name) = self.take_any_name() {
            names.push(name);
            // `<const>`
            self.angles();
            if self.take_sign(":") {
                self.skip_type();
            }
            if !self.take_sign(",") {
                break;
            }
        }
        names
    }

    fn function_statement(&mut self) {
        let line = self.line();
        let Some(name) = self.take_any_name() else {
            return;
        };
        let mut target = self.read_name(name, line);
        let mut last = name;
        while self.is_sign(".") || self.is_sign(":") {
            let method = self.is_sign(":");
            self.at += 1;
            let line = self.line();
            let Some(name) = self.take_any_name() else {
                break;
            };
            last = name;
            let base = target;
            let key = self.make(Node::Text(name), line);
            target = self.make(Node::Index(base, key), line);
            if method {
                let function = self.function(Some(last), Some(base));
                self.assign(target, function);
                return;
            }
        }
        let function = self.function(Some(last), None);
        self.assign(target, function);
    }

    fn for_statement(&mut self) {
        let names = self.names();
        let outer = self.scope.len();
        if self.take_sign("=") {
            self.list();
            for name in names {
                let bind = self.local(name);
                self.tree.bindings[bind].sources.push(Source::Counter);
            }
        } else {
            self.take_name("in");
            let over = self.list();
            // `for k, v in next, t`
            let next = matches!(over.first().map(|&first| self.tree.node(first)),
                Some(Node::Name(bind)) if self.tree.bindings[*bind].name == "next");
            let over = over.get(usize::from(next)).copied();
            for (n, name) in names.into_iter().enumerate() {
                let bind = self.local(name);
                if let Some(over) = over {
                    self.tree.bindings[bind].sources.push(Source::Each(over, n));
                }
            }
        }
        self.take_name("do");
        self.statements();
        self.scope.truncate(outer);
        self.end();
    }

    fn expression_statement(&mut self) {
        let Some(first) = self.expr() else {
            return;
        };
        let line = self.line();
        let joins = self.is_sign("..=");
        if joins || self.is_sign("+=") {
            self.at += 1;
            if let Some(more) = self.expr() {
                let whole = if joins {
                    self.make(Node::Join(vec![first, more]), line)
                } else {
                    self.make(Node::Worked(vec![more]), line)
                };
                self.assign(first, whole);
            }
            return;
        }
        let mut targets = vec![first];
        while self.take_sign(",") {
            targets.extend(self.expr());
        }
        if self.take_sign("=") {
            let values = self.list();
            for (n, &target) in targets.iter().enumerate() {
                match (values.get(n), self.tree.node(target)) {
                    (Some(&value), _) => self.assign(target, value),
                    (None, &Node::Name(bind)) => {
                        if let Some(&last) = values.last() {
                            let source = Source::Result(last, n + 1 - values.len());
                            self.tree.bindings[bind].sources.push(source);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // ----- Expressions -----

    fn list(&mut self) -> Vec<ExprId> {
        let mut list = Vec::new();
        while let Some(expr) = self.expr() {
            list.push(expr);
            if !self.take_sign(",") {
                break;
            }
        }
        list
    }

    fn expr(&mut self) -> Option<ExprId> {
        self.expr_over(0)
    }

    /// Reads an expression whose operators all bind tighter than `least`.
    fn expr_over(&mut self, least: u8) -> Option<ExprId> {
        if self.depth >= DEEPEST {
            self.skip();
            return None;
        }
        self.depth += 1;
        let expr = self.operators(least);
        self.depth -= 1;
        expr
    }

    fn unary(&mut self) -> Option<ExprId> {
        let line = self.line();
        match (self.word(0), self.word(1)) {
            (Some(Word::Sign("-")), Some(Word::Number(number))) => {
                self.at += 2;
                Some(self.make(Node::Minus(number), line))
            }
            (Some(Word::Name("not") | Word::Sign("-" | "#")), _) => {
                self.at += 1;
                let of = self.expr_over(7)?;
                Some(self.make(Node::Worked(vec![of]), line))
            }
            _ => self.simple(),
        }
    }

    fn operators(&mut self, least: u8) -> Option<ExprId> {
        let line = self.line();
        let mut left = self.unary()?;
        loop {
            let op = self.word(0);
            let binds = match op {
                Some(Word::Name("or")) => 1,
                Some(Word::Name("and")) => 2,
                Some(Word::Sign("<" | ">" | "==")) => 3,
                Some(Word::Sign("..")) => 4,
                Some(Word::Sign("+" | "-")) => 5,
                Some(Word::Sign("*" | "/" | "%")) => 6,
                Some(Word::Sign("^")) => 8,
                _ => return Some(left),
            };
            if binds <= least {
                return Some(left);
            }
            // A run of one operator is one expression, however long.
            let mut parts = vec![left];
            while self.word(0) == op {
                self.at += 1;
                match self.expr_over(if binds == 8 { 6 } else { binds }) {
                    Some(part) => parts.push(part),
                    None => break,
                }
            }
            left = match binds {
                1 => self.make(Node::Either(parts), line),
                2 => {
                    let mut left = parts[0];
                    for &right in &parts[1..] {
                        left = self.make(Node::And(left, right), line);
                    }
                    left
                }
                4 => self.make(Node::Join(parts), line),
                3 if op == Some(Word::Sign("==")) => self.make(Node::Equal(parts), line),
                _ => self.make(Node::Worked(parts), line),
            };
        }
    }

    fn plain(&mut self, node: Node<'s>) -> Option<ExprId> {
        let line = self.line();
        self.at += 1;
        Some(self.make(node, line))
    }

    fn simple(&mut self) -> Option<ExprId> {
        let line = self.line();
        let expr = match self.word(0)? {
            Word::Text(text) => self.plain(Node::Text(text)),
            Word::Number(number) => self.plain(Node::Number(number)),
            Word::Sign("...") => self.plain(Node::Rest),
            Word::Name("nil" | "true" | "false") => self.plain(Node::Plain),
            Word::Name("function") => {
                self.at += 1;
                Some(self.function(None, None))
            }
            Word::Name("if") => Some(self.if_expression(line)),
            Word::Sign("{") => Some(self.table()),
            Word::Sign(TICK) => Some(self.interpolated()),
            Word::Sign("(") => {
                self.at += 1;
                let inner = self.expr()?;
                self.take_sign(")");
                Some(self.suffixes(inner))
            }
            Word::Name(_) => {
                let name = self.take_any_name()?;
                let name = self.read_name(name, line);
                Some(self.suffixes(name))
            }
            Word::Sign(_) => None,
        };
        while self.take_sign("::") {
            self.skip_type();
        }
        expr
    }

    fn if_expression(&mut self, line: usize) -> ExprId {
        let mut values = Vec::new();
        self.at += 1;
        loop {
            self.expr();
            self.take_name("then");
            values.extend(self.expr());
            if !self.take_name("elseif") {
                break;
            }
        }
        if self.take_name("else") {
            values.extend(self.expr());
        }
        self.make(Node::Either(values), line)
    }

    fn interpolated(&mut self) -> ExprId {
        let line = self.line();
        let mut parts = Vec::new();
        self.at += 1;
        while self.at < self.words.len() && !self.take_sign(TICK_END) {
            if self.take_sign(HOLE) {
                parts.extend(self.expr());
                while self.at < self.words.len() && !self.take_sign(HOLE_END) {
                    self.skip();
                }
            } else if let Some(Word::Text(text)) = self.word(0) {
                parts.extend(self.plain(Node::Text(text)));
            } else {
                self.at += 1;
            }
        }
        self.make(Node::Join(parts), line)
    }

    fn suffixes(&mut self, mut on: ExprId) -> ExprId {
        loop {
            let line = self.line();
            on = match self.word(0) {
                Some(Word::Sign(".")) => {
                    let Some(Word::Name(name)) = self.word(1) else {
                        return on;
                    };
                    self.at += 2;
                    let key = self.make(Node::Text(name), line);
                    self.make(Node::Index(on, key), line)
                }
                Some(Word::Sign("[")) => {
                    self.at += 1;
                    let key = self.expr();
                    self.take_sign("]");
                    match key {
                        Some(key) => self.make(Node::Index(on, key), line),
                        None => return on,
                    }
                }
                Some(Word::Sign(":")) => {
                    let Some(Word::Name(name)) = self.word(1) else {
                        return on;
                    };
                    self.at += 2;
                    let args = self.arguments();
                    self.make(Node::Method(on, name, args), line)
                }
                Some(Word::Sign("(" | "{" | TICK) | Word::Text(_)) => {
                    let args = self.arguments();
                    let inserts = self.tree.library(on) == Some(("table", "insert"));
                    if let (true, &[base, ref more @ ..]) = (inserts, args.as_slice()) {
                        if let Some(&value) = more.last() {
                            let key = None;
                            self.tree.sets.push(Set { base, key, value });
                        }
                    }
                    self.make(Node::Call(on, args), line)
                }
                _ => return on,
            };
        }
    }

    fn arguments(&mut self) -> Vec<ExprId> {
        if self.take_sign("(") {
            let args = self.list();
            self.take_sign(")");
            return args;
        }
        match self.word(0) {
            Some(Word::Sign("{" | TICK) | Word::Text(_)) => self.simple().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    fn table(&mut self) -> ExprId {
        let line = self.line();
        let mut items = Vec::new();
        self.at += 1;
        while self.at < self.words.len() && !self.take_sign("}") {
            let before = self.at;
            let key = match (self.word(0), self.word(1)) {
                (Some(Word::Name(name)), Some(Word::Sign("="))) => {
                    let key = self.plain(Node::Text(name));
                    self.at += 1;
                    key
                }
                (Some(Word::Sign("[")), _) => {
                    self.at += 1;
                    let key = self.expr();
                    self.take_sign("]");
                    self.take_sign("=");
                    key
                }
                _ => None,
            };
            if let Some(value) = self.expr() {
                items.push((key, value));
            }
            if !self.take_sign(",") && !self.take_sign(";") && self.at == before {
                // The table was not closed: the block's end is not its own.
                if self.is_name("end") {
                    break;
                }
                self.skip();
            }
        }
        self.make(Node::Table(items), line)
    }

    /// A function from its `(` to its `end`. A method's first argument is `self`, which is
    /// what the method is of.
    fn function(&mut self, name: Option<&'s str>, of: Option<ExprId>) -> ExprId {
        let line = self.line();
        let id = self.tree.functions.len();
        let expr = self.make(Node::Function(id), line);
        self.tree.functions.push(Function {
            name,
            expr: Some(expr),
            ..Function::default()
        });
        let outer = self.scope.len();
        self.angles();
        self.take_sign("(");
        let mut params = Vec::new();
        if let Some(of) = of {
            let bind = self.local("self");
            self.tree.bindings[bind].sources.push(Source::SelfOf(of));
            params.push(bind);
        }
        for name in self.names() {
            let bind = self.local(name);
            let source = Source::Param(id, params.len());
            self.tree.bindings[bind].sources.push(source);
            params.push(bind);
        }
        if self.take_sign("...") && self.take_sign(":") {
            self.skip_type();
        }
        self.take_sign(")");
        if self.take_sign(":") {
            self.skip_type();
        }
        self.tree.functions[id].params = params;
        self.inside.push(id);
        self.statements();
        self.inside.pop();
        self.scope.truncate(outer);
        self.end();
        expr
    }

    // ----- Types, which are passed over -----

    /// Passes over a bracket and all in it.
    fn brackets(&mut self) {
        let mut open = 0usize;
        while let Some(word) = self.word(0) {
            self.at += 1;
            match word {
                Word::Sign("(" | "[" | "{") => open += 1,
                Word::Sign(")" | "]" | "}") => open = open.saturating_sub(1),
                _ => {}
            }
            if open == 0 {
                return;
            }
        }
    }

    /// Passes over `<...>`, if it is next.
    fn angles(&mut self) {
        let mut open = 0usize;
        while let Some(word) = self.word(0) {
            match word {
                Word::Sign("<") => open += 1,
                Word::Sign(">") if open > 0 => open -= 1,
                Word::Sign("(" | "[" | "{") if open > 0 => {
                    self.brackets();
                    continue;
                }
                _ if open == 0 => return,
                _ => {}
            }
            self.at += 1;
            if open == 0 {
                return;
            }
        }
    }

    fn skip_type(&mut self) {
        loop {
            while self.take_sign("|") || self.take_sign("&") || self.take_sign("...") {}
            self.angles();
            match self.word(0) {
                Some(Word::Sign("(" | "{")) => self.brackets(),
                Some(Word::Text(_) | Word::Name("nil" | "true" | "false")) => self.at += 1,
                Some(Word::Name("typeof")) => {
                    self.at += 1;
                    self.brackets();
                }
                Some(Word::Name(name)) if !KEYWORDS.contains(&name) => {
                    self.at += 1;
                    while self.take_sign(".") {
                        self.take_any_name();
                    }
                    self.take_sign("...");
                    self.angles();
                }
                _ => return,
            }
            while self.take_sign("?") {}
            if !(self.take_sign("->") || self.is_sign("|") || self.is_sign("&")) {
                return;
            }
        }
    }
}

/// The signs of more than one letter, the longest first, each with what it is read as.
const LONG_SIGNS: [(&str, &str); 17] = [
    ("...", "..."),
    ("..=", "..="),
    ("//=", "+="),
    ("..", ".."),
    ("//", "/"),
    ("::", "::"),
    ("->", "->"),
    ("==", "=="),
    ("~=", "=="),
    ("<=", "<"),
    (">=", "<"),
    ("+=", "+="),
    ("-=", "+="),
    ("*=", "+="),
    ("/=", "+="),
    ("%=", "+="),
    ("^=", "+="),
];
const SIGNS: [&str; 24] = [
    "(", ")", "[", "]", "{", "}", "<", ">", "=", ".", ",", ";", ":", "+", "-", "*", "/", "%", "^",
    "#", "|", "&", "?", "@",
];

/// Splits a source into its words, each with its line.
pub(super) fn words(source: &str) -> Vec<(Word<'_>, usize)> {
    let mut lexer = Lexer {
        source,
        bytes: source.as_bytes(),
        at: 0,
        line: 1,
        counted: 0,
        words: Vec::new(),
        holes: Vec::new(),
    };
    while lexer.at < lexer.bytes.len() {
        lexer.next();
    }
    lexer.words
}

struct Lexer<'s> {
    source: &'s str,
    bytes: &'s [u8],
    at: usize,
    line: usize,
    /// How far the lines are counted.
    counted: usize,
    words: Vec<(Word<'s>, usize)>,
    /// For each `{ }` of an interpolated string being read, the braces open in it.
    holes: Vec<usize>,
}

impl<'s> Lexer<'s> {
    fn push(&mut self, word: Word<'s>, start: usize) {
        let passed = &self.bytes[self.counted..start];
        self.line += passed.iter().filter(|&&b| b == b'\n').count();
        self.counted = start;
        self.words.push((word, self.line));
    }

    fn text(&mut self, from: usize, to: usize, start: usize) {
        if let Some(text) = self.source.get(from..to) {
            self.push(Word::Text(text), start);
        }
    }

    /// Goes on while a byte, given with the one after it, belongs to the word.
    fn take(&mut self, belongs: impl Fn(u8, Option<u8>) -> bool) {
        while self.at < self.bytes.len()
            && belongs(self.bytes[self.at], self.bytes.get(self.at + 1).copied())
        {
            self.at += 1;
        }
    }

    fn next(&mut self) {
        let start = self.at;
        let first = self.bytes[start];
        let next = self.bytes.get(start + 1).copied();
        match first {
            _ if first.is_ascii_whitespace() => self.at += 1,
            b'-' if next == Some(b'-') => match long_bracket(self.bytes, start + 2) {
                Some((_, _, end)) => self.at = end,
                None => self.take(|b, _| b != b'\n'),
            },
            b'"' | b'\'' => {
                self.at += 1;
                while self.at < self.bytes.len()
                    && self.bytes[self.at] != b'\n'
                    && self.bytes[self.at] != first
                {
                    // An escaped end of line does not end the string.
                    self.at += match self.bytes[self.at..] {
                        [b'\\', b'\r', b'\n', ..] => 3,
                        [b'\\', ..] => 2,
                        _ => 1,
                    };
                }
                let end = self.at.min(self.bytes.len());
                self.at = (end + 1).min(self.bytes.len());
                self.text(start + 1, end, start);
            }
            b'`' => {
                self.at += 1;
                self.interpolated(start, true);
            }
            b'0'..=b'9' => {
                self.take(|b, next| {
                    b.is_ascii_alphanumeric() || b == b'_' || (b == b'.' && next != Some(b'.'))
                });
                // The sign of an exponent, as in `1e-5`.
                let number = &self.bytes[start..self.at];
                if matches!(number, [.., b'e' | b'E'])
                    && !number.starts_with(b"0x")
                    && matches!(self.bytes.get(self.at), Some(b'+' | b'-'))
                {
                    self.at += 1;
                    self.take(|b, _| b.is_ascii_digit());
                }
                self.push(Word::Number(&self.source[start..self.at]), start);
            }
            _ if first.is_ascii_alphabetic() || first == b'_' => {
                self.take(|b, _| b.is_ascii_alphanumeric() || b == b'_');
                self.push(Word::Name(&self.source[start..self.at]), start);
            }
            b'}' if self.holes.last() == Some(&0) => {
                self.holes.pop();
                self.at += 1;
                self.push(Word::Sign(HOLE_END), start);
                self.interpolated(start + 1, false);
            }
            _ => {
                if let Some((from, to, end)) = long_bracket(self.bytes, start) {
                    self.at = end;
                    self.text(from, to, start);
                    return;
                }
                let rest = &self.bytes[start..];
                let mut signs = LONG_SIGNS
                    .iter()
                    .copied()
                    .chain(SIGNS.iter().map(|&sign| (sign, sign)));
                let Some((sign, read_as)) = signs.find(|(s, _)| rest.starts_with(s.as_bytes()))
                else {
                    self.at += 1;
                    return;
                };
                self.at += sign.len();
                if let Some(open) = self.holes.last_mut() {
                    match sign {
                        "{" => *open += 1,
                        "}" => *open -= 1,
                        _ => {}
                    }
                }
                self.push(Word::Sign(read_as), start);
            }
        }
    }

    /// The text of an interpolated string from here to its end or its next `{`. One with
    /// nothing in it is a string like any other.
    fn interpolated(&mut self, start: usize, opens: bool) {
        let from = self.at;
        while self.at < self.bytes.len() && !matches!(self.bytes[self.at], b'`' | b'{') {
            self.at += match self.bytes[self.at..] {
                // `\u{...}` opens nothing.
                [b'\\', b'u', b'{', ..] => 3,
                [b'\\', ..] => 2,
                _ => 1,
            };
        }
        let to = self.at.min(self.bytes.len());
        let hole = self.bytes.get(to) == Some(&b'{');
        self.at = (to + 1).min(self.bytes.len());
        if opens && hole {
            self.push(Word::Sign(TICK), start);
        }
        if to > from || (opens && !hole) {
            self.text(from, to, start);
        }
        if hole {
            self.push(Word::Sign(HOLE), to);
            self.holes.push(0);
        } else if !opens {
            self.push(Word::Sign(TICK_END), to);
        }
    }
}

/// A long bracket at `at`, as `[[ ]]` or `[=[ ]=]`: where what it holds starts and ends,
/// and where it ends itself.
fn long_bracket(bytes: &[u8], at: usize) -> Option<(usize, usize, usize)> {
    if bytes.get(at) != Some(&b'[') {
        return None;
    }
    let level = bytes[at + 1..].iter().take_while(|&&b| b == b'=').count();
    if bytes.get(at + 1 + level) != Some(&b'[') {
        return None;
    }
    let from = at + level + 2;
    let mut close = vec![b'='; level + 2];
    close[0] = b']';
    close[level + 1] = b']';
    let to = bytes[from..]
        .windows(close.len())
        .position(|run| run == close)
        .map(|n| from + n);
    Some(match to {
        Some(to) => (from, to, to + close.len()),
        None => (from, bytes.len(), bytes.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The variables of a name, in order, each with how many sources and reads it has.
    fn variables(source: &str, name: &str) -> Vec<(usize, usize)> {
        let tree = parse(source);
        let named = tree.bindings.iter().filter(|b| b.name == name);
        named.map(|b| (b.sources.len(), b.reads.len())).collect()
    }

    #[test]
    fn each_name_is_its_own_variable() {
        let source = "local id = 1\n\
                      do local id = id print(id) end\n\
                      local function f(id) return id end\n\
                      for _, id in {} do print(id) end\n\
                      repeat local id = 5 until id == 5\n\
                      print(id)";
        assert_eq!(
            variables(source, "id"),
            [(1, 2), (1, 1), (1, 1), (1, 1), (1, 1)]
        );
    }

    #[test]
    fn types_and_newer_syntax_are_passed_over() {
        let source = "--!strict\n\
            export type Kind<T> = { [string]: T, read x: number } | \"a\" | (T, ...any) -> (T?)\n\
            type function f(t) return t end\n\
            local a: { [string]: number }, b: Foo.Bar<number, { T }>? = {}, nil\n\
            @native local function g<T>(x: T, ...: number): (T, ...T) return x end\n\
            local c = (a :: any).b :: number\n\
            local d = if a then 1 elseif b then 2 else 3\n\
            a.x += 1; a.y //= 2 continue\n\
            local e = `x{ { y = `n{a}` }.y }z\\{\\u{48}`\n\
            local last = 1e-7";
        let tree = parse(source);
        let last = tree.bindings.last().unwrap();
        assert_eq!(last.name, "last");
        let Source::Expr(value) = last.sources[0] else {
            panic!("{last:?}");
        };
        assert!(matches!(tree.node(value), Node::Number("1e-7")));
        assert_eq!(tree.exprs[value].line, 10);
        assert_eq!(variables(source, "a"), [(1, 5)]);
        // Everything was in the script itself, with nothing left open.
        assert_eq!(tree.functions.len(), 3);
        assert!(tree.functions[0].returns.is_empty());
    }

    #[test]
    fn what_is_cut_short_or_deep_is_read_as_far_as_it_goes() {
        let deep = [
            "(",
            "{",
            "do ",
            "function() ",
            "-",
            "f(",
            "`{",
            "a[",
            "x = {{",
            "if a then ",
        ];
        // As little stack as a program's main thread has on Windows.
        let read = move || {
            for text in deep {
                parse(&text.repeat(20_000));
            }
            parse(&("x = 1".to_owned() + &" .. a".repeat(50_000)));
        };
        let thread = std::thread::Builder::new().stack_size(1 << 20);
        thread.spawn(read).unwrap().join().unwrap();
        for text in [
            "x = \"a",
            "[[ a",
            "--[[",
            "'\\",
            "[=",
            "é = 'é\\é",
            "",
            "`{",
            "`a{b",
            "a.",
            "end",
        ] {
            parse(text);
        }
    }
}
