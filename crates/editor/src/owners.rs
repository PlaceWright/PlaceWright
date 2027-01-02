//! Who owns each instance: which file it is in, and who changes that. Code is changed in VS
//! Code, the world of a place file in Studio, and all else here.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId};
use placewright_project::{Origin, Place, Source};

/// The class of everything that holds code.
pub const SCRIPT: &str = "LuaSourceContainer";

/// The ending of a model file that is JSON.
const MODEL: [&str; 2] = [".model.json", ".model.jsonc"];

/// Who changes an instance, and the file it is in, which is not there yet for a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The editor, which writes the file.
    Editor(Option<Rc<Path>>),
    /// Whoever writes the code, in VS Code.
    Code(Option<Rc<Path>>),
    /// Studio, for the world of a place file.
    PlaceFile(Rc<Path>),
}

/// Where what is in a place came from, as far as it takes to tell.
#[derive(Default)]
pub(crate) struct Owners {
    /// Of a place that cannot be saved. Of one that can, what saves it has them.
    pub sources: HashMap<InstanceId, Source>,
    /// The place file, for a place that is one.
    pub place_file: Option<Rc<Path>>,
    /// The place file that the place takes its world from.
    pub world: Option<Rc<Path>>,
    /// The folders of code.
    code: HashSet<InstanceId>,
}

fn is_model(origin: &Origin) -> bool {
    let name = origin.file.to_string_lossy();
    matches!(origin.place, Place::Model(_)) || MODEL.iter().any(|ending| name.ends_with(ending))
}

/// The file an instance is in: a script's text, the model file, or whatever made it first.
fn file_of(source: &Source) -> Option<Rc<Path>> {
    if let Some(text) = source.of("Source") {
        return Some(text.file);
    }
    let origins = source.origins();
    let origin = origins.iter().find(|origin| is_model(origin));
    origin.or(origins.first()).map(|at| at.file.clone())
}

impl Owners {
    /// Finds the folders of code of a place that was just opened: each folder of files that
    /// has a script right in it, but for what is in the world.
    pub fn find_code(&mut self, model: &DataModel, sources: &HashMap<InstanceId, Source>) {
        let is = |id: InstanceId, class: &str| model.is_a(id, class) == Ok(true);
        let world = model.service("Workspace");
        let folders = sources.iter().filter(|(id, source)| {
            source.folder.is_some() && (is(**id, "Folder") || is(**id, SCRIPT))
        });
        let code = folders.filter(|(id, _)| {
            let inside = model.children(**id).unwrap_or_default();
            let in_world =
                world.is_some_and(|world| model.is_descendant_of(**id, world) == Ok(true));
            !in_world && inside.iter().any(|child| is(*child, SCRIPT))
        });
        self.code = code.map(|(id, _)| *id).collect();
    }

    /// Who owns an instance. `source` tells where each came from.
    pub fn of<'s>(
        &self,
        model: &DataModel,
        id: InstanceId,
        source: impl Fn(InstanceId) -> Option<&'s Source>,
    ) -> Owner {
        if let Some(file) = &self.place_file {
            return Owner::PlaceFile(file.clone());
        }
        let own = source(id);
        let file = own.and_then(file_of);
        // One in a model file has no text that another program could open.
        let in_model = own.is_some_and(|own| {
            let text = own.of("Source");
            text.is_some_and(|text| matches!(text.place, Place::Model(_)))
        });
        if model.is_a(id, SCRIPT) == Ok(true) && !in_model {
            return Owner::Code(file);
        }
        if let (Some(own), Some(world)) = (own, &self.world) {
            if own.origins().iter().any(|origin| origin.file == *world) {
                return Owner::PlaceFile(world.clone());
            }
        }
        let mut around = None;
        let mut at = Some(id);
        while let Some(id) = at {
            let of = source(id);
            if of.is_some_and(|of| of.origins().iter().any(is_model)) {
                // What is new in a model goes into its file.
                around = around.or(of.and_then(file_of));
                break;
            }
            if self.code.contains(&id) {
                return Owner::Code(file);
            }
            at = model.parent(id).ok().flatten();
        }
        Owner::Editor(file.or(around))
    }
}

/// A file as it is called within its project.
pub(crate) fn within(file: &Path, root: Option<&Path>) -> String {
    let inside = root.and_then(|root| file.strip_prefix(root).ok());
    let inside = inside.filter(|inside| !inside.as_os_str().is_empty());
    let shown: PathBuf = inside.unwrap_or(file).components().collect();
    shown.to_string_lossy().replace('\\', "/")
}
