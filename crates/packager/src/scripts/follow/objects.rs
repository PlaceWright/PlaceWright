//! Objects of the place, and the modules that scripts require.

use std::collections::{HashMap, HashSet};

use placewright_core::{DataModel, InstanceId, Value};

use crate::scripts::follow::seen::{kept, Origin, Seen, Val, Why};
use crate::scripts::follow::{At, Env, Follower};
use crate::scripts::luau::{Node, Source};

impl<'t> Follower<'t> {
    /// A property or child of an object.
    pub(super) fn of_object(&self, id: InstanceId, name: &str) -> Seen {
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

    pub(super) fn child(&self, id: InstanceId, name: &str) -> Option<InstanceId> {
        let child = self.model.find_first_child(id, name).ok().flatten();
        child.or_else(|| {
            let service = || self.model.service(name);
            (id == self.model.root()).then(service).flatten()
        })
    }

    /// The objects of the name an expression ends with, as `player.Folder.Id` with `Id`.
    pub(super) fn named_like(&self, at: At) -> Vec<InstanceId> {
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

    pub(super) fn attribute(&mut self, on: At, name: &str, env: &Env) -> Seen {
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
    pub(super) fn module(&mut self, at: At, env: &Env) -> Seen {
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
    pub(super) fn import(&mut self, from: At, path: &[&str], env: &Env) -> Seen {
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
    pub(super) fn package(&self, script: usize, scope: &str, name: &str) -> Seen {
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
}

pub(super) fn is_value(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, "ValueBase").unwrap_or(false)
}
