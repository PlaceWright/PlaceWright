//! Model files, in JSON and in Roblox's own two formats.

use super::*;

impl Reader {
    /// Makes the instances of a `.model.json` file. `file` is the name the file gives the
    /// one at its top.
    pub(super) fn json_model(
        &mut self,
        parent: Ref,
        node: &Node,
        file: Option<&str>,
        steps: Vec<Step>,
        path: &Path,
    ) -> Result<Ref, Problem> {
        // Each field that may be written in two ways, with the way it is written.
        let mut known: HashMap<&str, (&str, &Node)> = HashMap::new();
        for (field, node) in self.fields(path, node, "an instance")? {
            let plain = match field.as_str() {
                "Name" => "name",
                "ClassName" => "className",
                "Properties" => "properties",
                "Children" => "children",
                "$schema" => continue,
                same @ ("name"
                | "className"
                | "properties"
                | "children"
                | "attributes"
                | "id"
                | "ignoreUnknownInstances") => same,
                _ => {
                    self.warn_unknown(path, field, node);
                    continue;
                }
            };
            if known.insert(plain, (field, node)).is_some() {
                let what = format!("an instance states its `{plain}` twice");
                return Err(self.problem(path, node.line, what, "Remove one of them"));
            }
        }
        let Some((class_field, class)) = known.get("className").copied() else {
            let fix = "Give it one, such as \"className\": \"Folder\"";
            return Err(self.problem(path, node.line, "an instance has no `className`", fix));
        };
        let class = self.string(path, class, "\"className\"")?;
        let stated = match known.get("name").copied() {
            Some((field, node)) => Some((field, self.string(path, node, "\"name\"")?, node)),
            None => None,
        };
        if let (Some(file), Some((_, name, node))) = (file, stated) {
            if name != file {
                let what =
                    format!("the model is called \"{file}\" after its file, and not \"{name}\"");
                self.warn(
                    path,
                    node.line,
                    what,
                    "Rename the file, and remove the name",
                );
            }
        }
        let name = file.or(stated.map(|(_, name, _)| name)).unwrap_or(class);
        let id = self.create(parent, class, name);
        self.add_origin(id, path, Place::Json(steps.clone()));
        let source = self.source(id);
        source.say_under("ClassName", &[class_field]);
        match (file, stated) {
            (Some(_), _) => source.say_by_file_name("Name"),
            (None, Some((field, ..))) => source.say_under("Name", &[field]),
            // It is called what its class is.
            (None, None) => source.say_under("Name", &[class_field]),
        }
        if let Some((field, node)) = known.get("properties") {
            self.properties(id, path, field, node)?;
        }
        if let Some((field, node)) = known.get("attributes") {
            self.attributes(id, path, field, node)?;
        }
        if let Some((_, node)) = known.get("id") {
            if file.is_some() {
                self.identify(id, path, node)?;
            } else {
                let what = "Rojo reads an `id` only at the top of a model, and not in its children";
                let fix = "Write it as an attribute: \"attributes\": {\"Rojo_Id\": \"...\"}";
                self.warn(path, node.line, what, fix);
            }
        }
        if let Some((field, node)) = known.get("ignoreUnknownInstances") {
            let keep = self.boolean(path, node, field)?;
            self.source(id).keeps_unknown = Some(keep);
        }
        if let Some((field, node)) = known.get("children") {
            for (index, child) in self.items(path, node, "\"children\"")?.iter().enumerate() {
                let to = [(*field).into(), Step::Item(index)];
                let steps = [steps.as_slice(), &to].concat();
                self.json_model(id, child, None, steps, path)?;
            }
        }
        Ok(id)
    }

    /// Takes in the instances of a model file, binary or XML.
    pub(super) fn model(&mut self, parent: Ref, path: &Path, name: &str) -> Result<Ref, Problem> {
        let bytes = self.bytes(path)?;
        let file = read_dom(&bytes).map_err(|why| {
            let what = match why {
                placewright_place::Error::Malformed { message, .. } => {
                    format!("the model in it is damaged: {message}")
                }
                _ => "it is neither a binary model file nor an XML one".to_owned(),
            };
            let fix = "Save the model again from Studio or the tool that made it";
            self.problem(path, None, what, fix)
        })?;
        let [top] = file.root().children() else {
            let count = file.root().children().len();
            let what = format!("it has {count} instances at its top, and must have one");
            let fix = "Group what is in it into one model or folder, and save that";
            return Err(self.problem(path, None, what, fix));
        };
        let id = file.clone_into_external(*top, &mut self.dom);
        self.dom.transfer_within(id, parent);
        self.instance(id).name = name.to_owned();
        let real: Rc<Path> = self.real(path).into();
        let mut left = vec![(id, Vec::new())];
        while let Some((id, way)) = left.pop() {
            let children = self.instance(id).children().iter().enumerate();
            left.extend(children.map(|(index, child)| {
                let way = [way.as_slice(), &[index]].concat();
                (*child, way)
            }));
            self.source(id).add(real.clone(), Place::Model(way));
        }
        self.source(id).say_by_file_name("Name");
        Ok(id)
    }
}
