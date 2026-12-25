//! The models of a game's own, by asset id: read from its pack as something asks for one,
//! on a game server.
//!
//! A pack holds a model as the instances of its file in a tree of their own, which
//! `placewright_place::ModelFile::write` writes, under `placewright_pack::ids::model`. Only
//! a server's pack has any, as only a server loads one.
//!
//! ```ignore
//! runtime.feed_models();
//! let mut models = ModelFeed::new(loader);
//! // Each step:
//! models.run(&runtime, now);
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, Error, InstanceId};
use placewright_pack::{ids, LoadError, Loader};
use placewright_replication::snapshot;
use placewright_script::Runtime;

/// A model as the pack holds it. Copies of it go into a game's tree.
#[derive(Debug)]
pub struct GameModel {
    tree: DataModel,
    top: Vec<InstanceId>,
}

impl GameModel {
    /// Reads a model as a pack holds it.
    pub fn read(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<GameModel, String> {
        let decode_other = Some(placewright_classdata::wire::decode_other as _);
        let tree = snapshot::read_place(bytes, classes, decode_other)?;
        // The folder that holds what the file did is alone in the one service with
        // anything in it.
        let services = tree.children(tree.root()).unwrap_or_default().into_iter();
        let holder = services
            .flat_map(|service| tree.children(service).unwrap_or_default())
            .next();
        let holder = holder.ok_or("it holds no model".to_owned())?;
        let top = tree.children(holder).unwrap_or_default();
        Ok(GameModel { tree, top })
    }

    /// The tree it was read into, to look at before it is copied.
    pub fn tree(&self) -> &DataModel {
        &self.tree
    }

    /// The instances at the top of its file, in [`tree`](Self::tree).
    pub fn top(&self) -> &[InstanceId] {
        &self.top
    }

    /// Copies what is at the top of its file, and all in it, into a game's tree, in the
    /// file's order. The copies have no parent. A reference between two of them is kept
    /// only within one.
    pub fn copy_into(&self, tree: &mut DataModel) -> Result<Vec<InstanceId>, Error> {
        self.top
            .iter()
            .map(|&id| tree.copy_from(&self.tree, id))
            .collect()
    }

    /// Copies it into a new `Model` with no parent, named `name`: what a script that loads
    /// an asset is given.
    pub fn copy_as_model(&self, tree: &mut DataModel, name: &str) -> Result<InstanceId, Error> {
        let holder = tree.create("Model")?;
        tree.set(holder, "Name", placewright_core::Value::string(name))?;
        for copy in self.copy_into(tree)? {
            tree.set_parent(copy, Some(holder))?;
        }
        Ok(holder)
    }
}

/// Brings a game server the models it asks for by asset id. Each is read once and kept,
/// as it may be asked for again.
#[derive(Default)]
pub struct ModelFeed {
    loader: Option<Loader>,
    held: BTreeMap<u64, Result<Rc<GameModel>, String>>,
    waiting: BTreeSet<u64>,
    /// Asked for again after it had come, and not yet handed over.
    again: BTreeSet<u64>,
}

impl ModelFeed {
    /// Takes models from a loader over the server's side of the game's pack. The default
    /// feed has none, and gives a failure for each asked for.
    pub fn new(loader: Loader) -> ModelFeed {
        ModelFeed {
            loader: Some(loader),
            ..ModelFeed::default()
        }
    }

    /// Asks for a model. [`poll`](Self::poll) hands it over, at the next call where it has
    /// come before. It never waits.
    pub fn request(&mut self, id: u64) {
        if self.held.contains_key(&id) {
            self.again.insert(id);
        } else if self.waiting.insert(id) {
            if let Some(loader) = &mut self.loader {
                loader.request(&ids::model(id));
            }
        }
    }

    /// Asks for the models a runtime first named since the last call and hands over those
    /// that have come. `now` is the host's clock in seconds.
    pub fn run(&mut self, runtime: &Runtime, now: f64) {
        for id in runtime.take_wanted_models() {
            self.request(id);
        }
        let classes = Rc::clone(runtime.model().borrow().class_db());
        for (id, model) in self.poll(&classes, now) {
            let holder = model.and_then(|model| {
                let mut tree = runtime.model().borrow_mut();
                let copied = model.copy_as_model(&mut tree, "Model");
                copied.map_err(|error| error.to_string())
            });
            runtime.model_loaded(id, holder);
        }
    }

    /// A model that has come, with no asking.
    pub fn get(&self, id: u64) -> Option<&Rc<GameModel>> {
        self.held.get(&id)?.as_ref().ok()
    }

    /// Hands over each model asked for since the last call that has come, or why it cannot
    /// be had. `now` is the host's clock in seconds, and `classes` the game's own.
    pub fn poll(
        &mut self,
        classes: &Rc<ClassDb>,
        now: f64,
    ) -> Vec<(u64, Result<Rc<GameModel>, String>)> {
        let mut came = std::mem::take(&mut self.again);
        if let Some(loader) = &mut self.loader {
            for loaded in loader.poll(now) {
                let id = self.waiting.iter().find(|id| ids::model(**id) == loaded.id);
                let Some(id) = id.copied() else {
                    continue;
                };
                let model = match loaded.result {
                    Ok(bytes) => GameModel::read(&bytes, classes).map(Rc::new),
                    Err(LoadError::Unknown) => Err(none(id)),
                    Err(why) => Err(why.to_string()),
                };
                self.waiting.remove(&id);
                self.held.insert(id, model);
                came.insert(id);
            }
        } else {
            for id in std::mem::take(&mut self.waiting) {
                self.held.insert(id, Err(none(id)));
                came.insert(id);
            }
        }
        came.into_iter()
            .filter_map(|id| Some((id, self.held.get(&id)?.clone())))
            .collect()
    }

    /// Whether any asked for is still to come.
    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }
}

fn none(id: u64) -> String {
    format!("the asset {id} is not among the game's own models")
}
