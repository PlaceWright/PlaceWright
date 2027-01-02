//! References, which a file states by an id and not as a property.

use super::*;

impl Reader {
    /// Sets the references that attributes state by the id of what they refer to.
    pub(super) fn link(&mut self) {
        let text = |value: &Variant| match value {
            Variant::String(text) => Some(text.clone()),
            Variant::BinaryString(bytes) => String::from_utf8(bytes.clone().into_vec()).ok(),
            _ => None,
        };
        let mut owners: BTreeMap<String, Vec<Ref>> = BTreeMap::new();
        let mut wanted = Vec::new();
        let mut wrong = Vec::new();
        for instance in self.dom.descendants() {
            let id = instance.referent();
            let mut named = self.ids.get(&id).cloned();
            if let Some(Variant::Attributes(attributes)) =
                instance.properties.get(&"Attributes".into())
            {
                for (attribute, value) in attributes.iter() {
                    let property = attribute.strip_prefix(TARGET);
                    if attribute != ID && property.is_none() {
                        continue;
                    }
                    match (property, text(value)) {
                        (None, Some(text)) => named = Some(text),
                        (Some(property), Some(text)) => {
                            wanted.push((id, property.to_owned(), text));
                        }
                        (_, None) => wrong.push((id, attribute.clone())),
                    }
                }
            }
            if let Some(named) = named {
                owners.entry(named).or_default().push(id);
            }
        }
        for (id, attribute) in wrong {
            let what =
                format!("the attribute \"{attribute}\" is not text, and nothing is done with it");
            self.warn_of(id, what, "Give it an id, in quotes");
        }
        let shared = owners.iter().filter(|(_, of)| of.len() > 1);
        let shared: Vec<_> = shared.map(|(id, of)| (id.clone(), of.clone())).collect();
        for (named, of) in shared {
            let others: Vec<String> = of[1..].iter().map(|id| self.describe(*id)).collect();
            let what = format!(
                "the id \"{named}\" is also that of {}, so no reference to it is made",
                others.join(" and ")
            );
            self.warn_of(of[0], what, "Give each instance an id of its own");
        }
        for (id, property, named) in wanted {
            let target = match owners.get(&named).map(Vec::as_slice) {
                Some([target]) => *target,
                // Said already, of the instances that share it.
                Some(_) => continue,
                None => {
                    let what = format!("nothing has the id \"{named}\" that its {property} names");
                    self.warn_of(id, what, "Give the instance it refers to that id");
                    continue;
                }
            };
            self.set(id, &property, target.into());
            let class = self.instance(id).class;
            let stated = script_name(&class, &property).unwrap_or(&property);
            self.source(id)
                .say_by_attribute(stated, &format!("{TARGET}{property}"));
        }
    }

    /// The instance's place in the tree and its file, for a message.
    pub(super) fn describe(&self, id: Ref) -> String {
        let origins = self
            .sources
            .get(&id)
            .map(Source::origins)
            .unwrap_or_default();
        let file = origins
            .last()
            .map(|origin| origin.file.display().to_string());
        let path = self.dom.full_path_of(id, ".");
        format!("{path} in {}", file.unwrap_or_default())
    }

    pub(super) fn warn_of(&mut self, id: Ref, what: String, fix: &str) {
        let path = self.dom.full_path_of(id, ".");
        let origins = self.source(id).origins();
        let file = origins.last().map(|origin| origin.file.to_path_buf());
        let what = format!("{path}: {what}");
        let warning = Problem::new(&file.unwrap_or_default(), None, what, fix);
        self.warnings.push(warning);
    }
}
