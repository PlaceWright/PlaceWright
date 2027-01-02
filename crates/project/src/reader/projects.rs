//! Project files: what holds in one, and the nodes of its tree.

use super::*;

impl Reader {
    /// Reads a project file. `name` is for one that does not state its name.
    pub(super) fn project(
        &mut self,
        parent: Ref,
        path: &Path,
        name: &str,
        outer: Option<&Context>,
    ) -> Result<Ref, Problem> {
        self.enter(path)?;
        let Some(file) = self.json(path)? else {
            let fix = "Give it a `tree`, as Rojo's page on the project format shows";
            return Err(self.problem(path, None, "the project file is empty", fix));
        };
        let dir = path.parent().unwrap_or(Path::new("")).to_owned();
        let mut context = Context {
            ignores: outer.map_or_else(|| [].into(), |outer| outer.ignores.clone()),
            rules: [].into(),
            legacy: true,
            dir,
        };
        let (mut named, mut tree) = (None, None);
        for (field, node) in self.fields(path, &file, "a project file")? {
            match field.as_str() {
                "name" => named = Some(self.string(path, node, "\"name\"")?),
                "tree" => tree = Some(node),
                "globIgnorePaths" => {
                    let more = self.ignores(path, node, &context.dir)?;
                    context.ignores = context.ignores.iter().cloned().chain(more).collect();
                }
                "syncRules" => context.rules = self.rules(path, node)?,
                "emitLegacyScripts" => {
                    context.legacy = self.boolean(path, node, "\"emitLegacyScripts\"")?;
                }
                // Only for syncing into Studio, as the next are: no more is done than to say
                // where it is not the place's id.
                "placeId" if self.open.len() == 1 => {
                    let id = match &node.value {
                        Json::Number(text) => text.parse().ok(),
                        _ => None,
                    };
                    self.place_id = id.map(|id| (id, node.line));
                }
                // And for Rojo's editor settings.
                "$schema" | "servePort" | "servePlaceIds" | "blockedPlaceIds" | "placeId"
                | "gameId" | "serveAddress" | "serveAllowedHosts" | "syncbackRules" => {}
                _ => self.warn_unknown(path, field, node),
            }
        }
        let Some(tree) = tree else {
            let fix = "Add one, such as \"tree\": {\"$className\": \"DataModel\"}";
            return Err(self.problem(path, file.line, "the project has no `tree`", fix));
        };
        // A default project that does not state its name has its folder's.
        let folder = context.dir.file_name().and_then(|name| name.to_str());
        let is_default = DEFAULT_PROJECTS.contains(&file_name(path)?);
        let fallback = folder.filter(|_| is_default).unwrap_or(name);
        let steps = vec!["tree".into()];
        let name = named.unwrap_or(fallback);
        let Some(root) = self.node(parent, None, name, tree, steps, path, &context)? else {
            return Err(self.problem(
                path,
                tree.line,
                "the project's `tree` is nothing: its optional `$path` is not there",
                "Give it a `$className` as well",
            ));
        };
        match named {
            Some(_) => self.source(root).say_from_top("Name", "name"),
            None => self.source(root).say_by_file_name("Name"),
        }
        self.open.pop();
        Ok(root)
    }

    pub(super) fn glob(
        &mut self,
        path: &Path,
        node: &Node,
        pattern: &str,
    ) -> Result<Glob, Problem> {
        Glob::new(pattern).map_err(|why| {
            let what = format!("\"{pattern}\" is not a pattern for paths: {why}");
            self.problem(
                path,
                node.line,
                what,
                "Write one such as \"**/*.spec.luau\"",
            )
        })
    }

    pub(super) fn ignores(
        &mut self,
        path: &Path,
        node: &Node,
        dir: &Path,
    ) -> Result<Vec<Ignore>, Problem> {
        let mut ignores = Vec::new();
        for node in self.items(path, node, "\"globIgnorePaths\"")? {
            let text = self.string(path, node, "a pattern")?;
            let kept = text.strip_prefix('!');
            ignores.push(Ignore {
                base: dir.to_owned(),
                pattern: self.glob(path, node, kept.unwrap_or(text))?,
                keep: kept.is_some(),
            });
        }
        Ok(ignores)
    }

    pub(super) fn rules(&mut self, path: &Path, node: &Node) -> Result<Rc<[Rule]>, Problem> {
        let mut rules = Vec::new();
        for rule in self.items(path, node, "\"syncRules\"")? {
            let (mut pattern, mut exclude, mut kind, mut suffix) = (None, None, None, None);
            for (field, node) in self.fields(path, rule, "a sync rule")? {
                if !["pattern", "exclude", "use", "suffix"].contains(&field.as_str()) {
                    self.warn_unknown(path, field, node);
                    continue;
                }
                let text = self.string(path, node, &format!("\"{field}\""))?;
                match field.as_str() {
                    "pattern" => pattern = Some(self.glob(path, node, text)?),
                    "exclude" => exclude = Some(self.glob(path, node, text)?),
                    "suffix" => suffix = Some(text.to_owned()),
                    _ => {
                        kind = Some(by_use(text).ok_or_else(|| {
                            let what = format!("\"{text}\" is not a `use` a sync rule can have");
                            let fix = "Give one from Rojo's list, such as \"text\" or \"ignore\"";
                            self.problem(path, node.line, what, fix)
                        })?);
                    }
                }
            }
            let (Some(pattern), Some(kind)) = (pattern, kind) else {
                let fix = "Give it both, as in {\"pattern\": \"*.md\", \"use\": \"text\"}";
                let what = "a sync rule has no `pattern` or no `use`";
                return Err(self.problem(path, rule.line, what, fix));
            };
            rules.push(Rule {
                pattern,
                exclude,
                kind,
                suffix,
            });
        }
        Ok(rules.into())
    }

    /// Makes the instance a node of a project's tree describes, and those in it. None for
    /// one that is only an optional path to something that is not there.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn node(
        &mut self,
        parent: Ref,
        parent_class: Option<&str>,
        name: &str,
        node: &Node,
        steps: Vec<Step>,
        file: &Path,
        context: &Context,
    ) -> Result<Option<Ref>, Problem> {
        let (mut class, mut from) = (None, None);
        let mut children: BTreeMap<&str, &Node> = BTreeMap::new();
        let fields = self.fields(file, node, &format!("\"{name}\""))?;
        for (field, node) in fields {
            match field.as_str() {
                "$className" => class = Some((self.string(file, node, "\"$className\"")?, node)),
                "$path" => from = Some(self.node_path(file, node)?),
                "$properties" | "$attributes" | "$id" | "$ignoreUnknownInstances" => {}
                _ if field.starts_with('$') => {
                    let what = format!("\"{field}\" is not a field an instance can have here");
                    let fix = "Correct it or remove it; only Rojo's own fields begin with `$`";
                    return Err(self.problem(file, node.line, what, fix));
                }
                _ => {
                    if children.insert(field, node).is_some() {
                        let what = format!("\"{field}\" is here twice, and only this one counts");
                        self.warn(file, node.line, what, "Rename or remove one of them");
                    }
                }
            }
        }

        let mut made = None;
        if let Some((path, optional, line)) = from {
            let full = context.dir.join(path.replace('\\', "/"));
            made = self.path(parent, &full, context)?;
            if made.is_none() && !optional {
                let there = full.exists();
                let full = self.real(&full);
                let (what, fix) = if there {
                    (
                        format!(
                            "the `$path` \"{path}\" leads to {}, of which no instance is made",
                            full.display()
                        ),
                        "Name a folder, or a script, model, project, JSON, TOML, CSV or text file",
                    )
                } else {
                    (
                        format!(
                            "the `$path` \"{path}\" leads to {}, which is not there",
                            full.display()
                        ),
                        "Correct it, or write {\"optional\": \"...\"} if it may be missing",
                    )
                };
                return Err(self.problem(file, line, what, fix));
            }
        }
        let found = made.map(|id| self.instance(id).class);
        let guess = inferred(name, parent_class);
        let class = match (class, found.as_deref()) {
            (Some((class, _)), None | Some("Folder")) => class,
            (Some((class, node)), Some(found)) => {
                let what = format!(
                    "\"{name}\" is a {class} by its `$className` and a {found} by its `$path`"
                );
                let fix = "Remove the `$className`: only a plain folder can be given another";
                return Err(self.problem(file, node.line, what, fix));
            }
            (None, Some("Folder")) => guess.unwrap_or("Folder"),
            (None, Some(found)) => found,
            (None, None) => match guess {
                Some(guess) => guess,
                None if from.is_some() => return Ok(None),
                None => {
                    let what = format!("nothing says what class \"{name}\" is of");
                    let fix = "Give it a `$className` or a `$path`; only a service goes without";
                    return Err(self.problem(file, node.line, what, fix));
                }
            },
        };
        let id = match made {
            Some(id) => {
                let instance = self.instance(id);
                instance.class = class.into();
                instance.name = name.to_owned();
                id
            }
            None => self.create(parent, class, name),
        };
        self.add_origin(id, file, Place::Json(steps.clone()));
        self.source(id).say_by_name("Name");
        // With a `$path` to another project, that one's answer stands.
        self.source(id).without_path |= from.is_none();

        // Properties before attributes, which have the last word on `Attributes`.
        let mut fields: Vec<_> = fields.iter().collect();
        fields.sort_by_key(|(field, _)| field == "$attributes");
        for (field, node) in fields {
            match field.as_str() {
                "$className" => self.source(id).say_under("ClassName", &[field]),
                "$properties" => self.properties(id, file, field, node)?,
                "$attributes" => self.attributes(id, file, field, node)?,
                "$id" => self.identify(id, file, node)?,
                "$ignoreUnknownInstances" => {
                    let keep = self.boolean(file, node, field)?;
                    self.source(id).keeps_unknown = Some(keep);
                }
                _ => {}
            }
        }
        for (name, node) in children {
            let steps = [steps.as_slice(), &[name.into()]].concat();
            self.node(id, Some(class), name, node, steps, file, context)?;
        }
        Ok(Some(id))
    }

    /// A `$path`: the path, whether it may be missing, and its line.
    pub(super) fn node_path<'n>(
        &mut self,
        file: &Path,
        node: &'n Node,
    ) -> Result<(&'n str, bool, usize), Problem> {
        if let Some(path) = node.text() {
            return Ok((path, false, node.line));
        }
        if let Json::Object(fields) = &node.value {
            if let [(name, path)] = fields.as_slice() {
                if let (true, Some(path)) = (name == "optional", path.text()) {
                    return Ok((path, true, node.line));
                }
            }
        }
        let fix = "Give a path in quotes, or {\"optional\": \"...\"}";
        Err(self.problem(file, node.line, "a `$path` is not a path", fix))
    }
}
