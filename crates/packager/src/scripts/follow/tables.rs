//! What a table holds, and what is read from one.

use std::collections::HashMap;
use std::rc::Rc;

use crate::asset_refs::references;
use crate::scripts::follow::objects::is_value;
use crate::scripts::follow::seen::{Seen, Val, Why};
use crate::scripts::follow::{At, Env, Fields, Follower, Path, DEEPEST};
use crate::scripts::luau::{Goes, Node, Source};

impl<'t> Follower<'t> {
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
    pub(super) fn fields(&mut self, table: At) -> Rc<Fields> {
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
    pub(super) fn all_of(&mut self, table: At) -> Seen {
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
    pub(super) fn field(&mut self, tables: &[At], name: &str) -> Option<Seen> {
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
    pub(super) fn own_field(&mut self, on: At, name: &str) -> Option<Seen> {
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

    pub(super) fn index(&mut self, base: At, key: At, env: &Env) -> Seen {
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
}
