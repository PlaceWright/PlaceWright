//! What a call gives, and the calls of a function.

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use crate::asset_refs::references;
use crate::scripts::follow::seen::{Seen, Val, Why};
use crate::scripts::follow::{imported, runtime_call, At, Env, Follower, Frame, Site, Sites};
use crate::scripts::luau::{ExprId, FnId, Goes, Node};

impl<'t> Follower<'t> {
    /// The result at a place of a call. Anything else has one, itself.
    pub(super) fn result(&mut self, at: At, n: usize, env: &Env) -> Seen {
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
    pub(super) fn method(&mut self, on: At, name: &str, env: &Env) -> Seen {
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
}
