//! What a path leads to: folders, files of text, and the meta files beside them.

use super::*;

/// The columns of a table of words that are no language's, and what each is called in a
/// `LocalizationTable`, in the order it has them.
const HEADS: [(&str, &str); 4] = [
    ("Key", "key"),
    ("Context", "context"),
    ("Example", "example"),
    ("Source", "source"),
];

impl Reader {
    /// Makes the instance of a file or folder. None where there is nothing, or a file that
    /// makes none.
    pub(super) fn path(
        &mut self,
        parent: Ref,
        path: &Path,
        context: &Context,
    ) -> Result<Option<Ref>, Problem> {
        match fs::metadata(path) {
            Ok(about) if about.is_dir() => self.directory(parent, path, context).map(Some),
            Ok(_) => self.file(parent, path, context),
            Err(why) if why.kind() == ErrorKind::NotFound => {
                let real = self.real(path);
                self.files.insert(real);
                Ok(None)
            }
            Err(why) => Err(unreadable(&self.real(path), &why)),
        }
    }

    pub(super) fn directory(
        &mut self,
        parent: Ref,
        path: &Path,
        context: &Context,
    ) -> Result<Ref, Problem> {
        let real = self.real(path);
        let name = real.file_name().and_then(|name| name.to_str());
        let name = name.unwrap_or_default().to_owned();
        let listing = self.listing(path)?;
        if let Some(file) = DEFAULT_PROJECTS.iter().find(|name| is_file(&listing, name)) {
            return self.project(parent, &path.join(file), &name, Some(context));
        }
        self.enter(&real)?;
        let id = self.create(parent, "Folder", &name);
        self.add_origin(id, &real, Place::File);
        self.source(id).say_by_file_name("Name");
        self.source(id).folder = Some(real);
        if let Some(init) = INITS.iter().find(|name| is_file(&listing, name)) {
            if let Some((kind, _)) = by_ending(init) {
                self.fill(id, &path.join(init), kind, context)?;
            }
        }
        for name in ["init.meta.json", "init.meta.jsonc"] {
            if is_file(&listing, name) {
                self.meta(id, &path.join(name), true)?;
            }
        }
        for (name, is_folder) in listing.iter() {
            let path = path.join(name);
            if is_ignored(&path, &context.ignores) {
                continue;
            }
            if *is_folder {
                self.directory(id, &path, context)?;
            } else if !INITS.contains(&name.as_str()) {
                self.file(id, &path, context)?;
            }
        }
        self.open.pop();
        Ok(id)
    }

    pub(super) fn file(
        &mut self,
        parent: Ref,
        path: &Path,
        context: &Context,
    ) -> Result<Option<Ref>, Problem> {
        let full = file_name(path)?;
        let Some((kind, name)) = kind_of(path, full, &context.dir, &context.rules) else {
            return Ok(None);
        };
        let has_own = match kind {
            Kind::Ignore => return Ok(None),
            Kind::Yaml => {
                let fix = "Write it as JSON or TOML, or leave it out with `globIgnorePaths`";
                self.warn(path, None, "YAML files are not read", fix);
                return Ok(None);
            }
            Kind::Project => return self.project(parent, path, &name, Some(context)).map(Some),
            Kind::JsonModel | Kind::Model => true,
            _ => false,
        };
        let id = match kind {
            Kind::JsonModel => match self.json(path)? {
                // An empty file is a model that is not written yet.
                None => return Ok(None),
                Some(node) => self.json_model(parent, &node, Some(&name), Vec::new(), path)?,
            },
            Kind::Model => self.model(parent, path, &name)?,
            _ => {
                let id = self.create(parent, "Folder", &name);
                self.fill(id, path, kind, context)?;
                self.source(id).say_by_file_name("Name");
                id
            }
        };
        let folder = path.parent().unwrap_or(Path::new(""));
        let listing = self.listing(folder)?;
        for ending in [".meta.json", ".meta.jsonc"] {
            let meta = format!("{name}{ending}");
            if !is_file(&listing, &meta) {
                continue;
            }
            let meta = folder.join(meta);
            if has_own {
                let what = format!("Rojo does not read a meta file beside a model, {full}");
                let fix = "Put what it says in the model, or in the project file";
                self.warn(&meta, None, what, fix);
            } else {
                self.meta(id, &meta, false)?;
            }
        }
        Ok(Some(id))
    }

    /// Makes an instance what a file of text says it is.
    pub(super) fn fill(
        &mut self,
        id: Ref,
        path: &Path,
        kind: Kind,
        context: &Context,
    ) -> Result<(), Problem> {
        self.add_origin(id, path, Place::File);
        let (class, property, text) = match kind {
            Kind::Script(script) => {
                let (class, run) = match (script, context.legacy) {
                    (Script::Module, _) => ("ModuleScript", None),
                    (Script::Local, _) | (Script::Client, true) => ("LocalScript", None),
                    (Script::Run(run), _) => ("Script", Some(run)),
                    (Script::Server, true) => ("Script", Some("Legacy")),
                    (Script::Server, false) => ("Script", Some("Server")),
                    (Script::Client, false) => ("Script", Some("Client")),
                };
                if let Some(run) = run {
                    const PROPERTY: &str = "RunContext";
                    self.instance(id).class = class.into();
                    let item = match data_type(class, PROPERTY) {
                        Some(DataType::Enum(named)) => database().enums.get(named),
                        _ => None,
                    };
                    let item = item.and_then(|of| of.items.get(run)).copied();
                    self.set(
                        id,
                        PROPERTY,
                        Enum::from_u32(item.unwrap_or_default()).into(),
                    );
                    self.source(id).say_by_file_name(PROPERTY);
                }
                (class, "Source", self.text(path)?.replace("\r\n", "\n"))
            }
            Kind::Csv => ("LocalizationTable", "Contents", self.table(path)?),
            Kind::Json => match self.json(path)? {
                Some(node) => ("ModuleScript", "Source", Luau::from(&node).module()),
                None => {
                    let fix = "Put a value in it, such as {}";
                    return Err(self.problem(path, None, "the JSON file is empty", fix));
                }
            },
            Kind::Toml => ("ModuleScript", "Source", self.toml(path)?),
            _ => ("StringValue", "Value", self.text(path)?),
        };
        self.instance(id).class = class.into();
        self.set(id, property, text.into());
        self.source(id).say_by_file_name("ClassName");
        self.source(id).say_here(property);
        Ok(())
    }

    pub(super) fn toml(&mut self, path: &Path) -> Result<String, Problem> {
        let text = self.text(path)?;
        let document = text.parse::<toml_edit::DocumentMut>().map_err(|why| {
            let before = why.span().and_then(|span| text.get(..span.start));
            let line = before.map(|before| before.matches('\n').count() + 1);
            let what = format!("it is not TOML: {}", why.message().trim_end());
            self.problem(path, line, what, "Correct the TOML there")
        })?;
        Ok(Luau::from(document.as_table()).module())
    }

    /// The contents of a `LocalizationTable`, from a table as Roblox exports one.
    pub(super) fn table(&mut self, path: &Path) -> Result<String, Problem> {
        let bytes = self.bytes(path)?;
        let mut reader = csv::Reader::from_reader(bytes.as_slice());
        let mut entries = Vec::new();
        let failed = |reader: &mut Self, why: csv::Error| {
            let line = why.position().map(|at| at.line() as usize);
            let fix = "Give every row as many cells as the first, in UTF-8";
            reader.problem(path, line, format!("it is not a CSV table: {why}"), fix)
        };
        let heads = reader.headers().map_err(|why| failed(self, why))?.clone();
        for row in reader.records() {
            let row = row.map_err(|why| failed(self, why))?;
            let mut words: BTreeMap<&str, &str> = BTreeMap::new();
            let mut stated: [Option<&str>; HEADS.len()] = [None; HEADS.len()];
            let cells = heads.iter().zip(row.iter());
            for (head, cell) in cells.filter(|(head, cell)| !head.is_empty() && !cell.is_empty()) {
                match HEADS.iter().position(|(known, _)| *known == head) {
                    Some(at) => stated[at] = Some(cell),
                    None => {
                        words.insert(head, cell);
                    }
                }
            }
            // A row that says neither a key nor a source is of no use.
            if stated[0].is_none() && stated[3].is_none() {
                continue;
            }
            let fields = HEADS.iter().zip(stated);
            let fields = fields.filter_map(|((_, field), cell)| {
                Some(format!("\"{field}\":{}", serde_json::json!(cell?)))
            });
            let words = format!("\"values\":{}", serde_json::json!(words));
            let fields: Vec<String> = fields.chain([words]).collect();
            entries.push(format!("{{{}}}", fields.join(",")));
        }
        Ok(format!("[{}]", entries.join(",")))
    }

    /// Lays a meta file over an instance: `init.meta.json` over its folder's, and any
    /// other over that of the file beside it.
    pub(super) fn meta(&mut self, id: Ref, path: &Path, init: bool) -> Result<(), Problem> {
        let Some(node) = self.json(path)? else {
            let fix = "Remove it, or write {} in it";
            return Err(self.problem(path, None, "the meta file is empty", fix));
        };
        self.add_origin(id, path, Place::Json(Vec::new()));
        let mut fields: Vec<_> = self.fields(path, &node, "a meta file")?.iter().collect();
        // The class first, which says what the properties are, and the attributes last.
        fields.sort_by_key(|(field, _)| match field.as_str() {
            "className" => 0,
            "attributes" => 2,
            _ => 1,
        });
        for (field, node) in fields {
            match field.as_str() {
                "className" if init => {
                    let class = self.string(path, node, "\"className\"")?;
                    let now = self.instance(id).class;
                    if now.as_str() != "Folder" {
                        let what = format!("its folder is a {now}, and cannot be a {class} too");
                        let fix = "Remove the `className`, or the init script beside it";
                        return Err(self.problem(path, node.line, what, fix));
                    }
                    self.instance(id).class = class.into();
                    self.source(id).say_under("ClassName", &[field]);
                }
                "className" => {
                    let what = "a `className` counts only in an `init.meta.json`";
                    self.warn(path, node.line, what, "Remove it");
                }
                "properties" => self.properties(id, path, field, node)?,
                "attributes" => self.attributes(id, path, field, node)?,
                "id" => self.identify(id, path, node)?,
                "ignoreUnknownInstances" => {
                    let keep = self.boolean(path, node, field)?;
                    self.source(id).keeps_unknown = Some(keep);
                }
                "$schema" => {}
                _ => self.warn_unknown(path, field, node),
            }
        }
        Ok(())
    }
}
