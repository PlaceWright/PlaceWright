//! How a value is used and named: the asset it is the id of, and the words it is told in.

use std::collections::HashSet;

use crate::asset_refs::references::{self, AssetKind};
use crate::scripts::follow::seen::Seen;
use crate::scripts::follow::{At, Follower, DEEPEST, MOST_TEXTS};
use crate::scripts::luau::{ExprId, FnId, Goes, Node, Tree};

impl<'t> Follower<'t> {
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
