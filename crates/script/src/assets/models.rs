//! The game's own models as scripts and descriptions ask for them by asset id. The host
//! reads each from the pack; what needs one waits until it has come.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use mlua::Lua;
use placewright_core::InstanceId;

use crate::runtime::{Runtime, Shared};

/// Goes on with what waited for models.
type Then = Box<dyn FnOnce(&Rc<Shared>, &Lua)>;

/// A model asked for.
enum Model {
    Coming,
    /// A `Model` out of the tree that holds what the file has at its top. It stays as it
    /// is: what is made from it is a copy.
    Here(InstanceId),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct ModelState {
    /// Whether the host brings models.
    fed: Cell<bool>,
    known: RefCell<BTreeMap<i64, Model>>,
    wanted: RefCell<Vec<u64>>,
    /// What waits, with the models it still waits for.
    waiting: RefCell<Vec<(Vec<i64>, Then)>>,
}

/// Why a model that nothing brings cannot be had.
fn none(id: i64) -> String {
    format!("the asset {id} is not among the game's own models")
}

/// Calls `then` once each of the models has come or cannot be had: now, if that is so
/// already.
pub(crate) fn when(
    shared: &Rc<Shared>,
    lua: &Lua,
    mut ids: Vec<i64>,
    then: impl FnOnce(&Rc<Shared>, &Lua) + 'static,
) {
    ids.retain(|id| ask(shared, *id));
    if ids.is_empty() {
        return then(shared, lua);
    }
    let state = &shared.assets.models;
    state.waiting.borrow_mut().push((ids, Box::new(then)));
}

/// Asks for a model unless it was asked for before. Says whether it is still to come.
pub(crate) fn ask(shared: &Shared, id: i64) -> bool {
    let state = &shared.assets.models;
    match state.known.borrow().get(&id) {
        Some(Model::Coming) => return true,
        Some(_) => return false,
        None => {}
    }
    match u64::try_from(id) {
        Ok(number) if state.fed.get() => {
            state.wanted.borrow_mut().push(number);
            state.known.borrow_mut().insert(id, Model::Coming);
            true
        }
        _ => false,
    }
}

/// The model as it came, or why it cannot be had.
pub(crate) fn get(shared: &Shared, id: i64) -> Result<InstanceId, String> {
    match shared.assets.models.known.borrow().get(&id) {
        Some(Model::Here(holder)) => Ok(*holder),
        Some(Model::Failed(why)) => Err(why.clone()),
        _ => Err(none(id)),
    }
}

impl Runtime {
    /// Says that the host brings the game's own models: from then on what a script or a
    /// description names by asset id is told by
    /// [`take_wanted_models`](Self::take_wanted_models) and waited for until
    /// [`model_loaded`](Self::model_loaded). Without it no id has a model but those of
    /// [`add_model`](Self::add_model).
    pub fn feed_models(&self) {
        self.shared.assets.models.fed.set(true);
        self.shared.players.borrow_mut().wait_for_assets();
    }

    /// The models first asked for since this was last called, by asset id.
    pub fn take_wanted_models(&self) -> Vec<u64> {
        // A character that is to spawn names its own.
        let asked = self.shared.players.borrow_mut().take_wanted_assets();
        for id in asked {
            if !ask(&self.shared, id) {
                self.tell_players(id);
            }
        }
        std::mem::take(&mut self.shared.assets.models.wanted.borrow_mut())
    }

    /// Gives a model asked for: a `Model` with no parent that holds all its file does, or
    /// why there is none, in words for a script. What waited for it goes on at the next
    /// resumption point.
    pub fn model_loaded(&self, id: u64, model: Result<InstanceId, String>) {
        let Ok(id) = i64::try_from(id) else {
            return;
        };
        let model = match model {
            Ok(holder) => Model::Here(holder),
            Err(why) => Model::Failed(why),
        };
        let state = &self.shared.assets.models;
        state.known.borrow_mut().insert(id, model);
        self.tell_players(id);
        let mut ready = Vec::new();
        {
            let mut waiting = state.waiting.borrow_mut();
            for (mut left, then) in std::mem::take(&mut *waiting) {
                left.retain(|wanted| *wanted != id);
                if left.is_empty() {
                    ready.push(then);
                } else {
                    waiting.push((left, then));
                }
            }
        }
        for then in ready {
            then(&self.shared, &self.lua);
        }
    }

    /// Tells what dresses characters what became of a model.
    fn tell_players(&self, id: i64) {
        let mut players = self.shared.players.borrow_mut();
        match get(&self.shared, id) {
            Ok(holder) => players.add_asset(id, holder),
            Err(_) => players.no_asset(id),
        }
    }
}
