//! The clips scripts can play, by the id an `Animation` names.
//!
//! A clip is there from the start (the engine's own, and those the host added), is
//! registered by a script, or is an asset of the game. Where the host says it
//! [feeds](feed) them, an asset is asked for when something first names it, and what
//! waits for it is told when it comes. An asset that is one of the platform's default
//! animations is our own animation of the same thing.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::value::asset::canonical;
use placewright_core::{DataModel, InstanceId};
use placewright_rig::graph::{read_graph, Graph, GRAPH_CLASS};
use placewright_rig::{bundled, read_clip, Clip};

use super::{providers, tracks};
use crate::runtime::{OutputLevel, Shared};

/// Makes the instances an animation asset holds, each time in a tree of their own: the
/// tree and the `KeyframeSequence` or `CurveAnimation` in it.
pub type ClipTree = Rc<dyn Fn() -> Option<(DataModel, InstanceId)>>;

/// An animation the host read for the runtime.
#[derive(Clone)]
pub struct AnimationAsset {
    /// What a track of it plays.
    pub clip: Clip,
    /// The graph a track of it plays in place of the clip, for an animation that is one.
    pub graph: Option<Graph>,
    /// The instances it was read from, for a script that asks for them. A clip that
    /// was never instances has none; they are made from the clip.
    pub tree: Option<ClipTree>,
}

impl AnimationAsset {
    /// What an animation in a tree plays, or why it cannot. `tree` makes its instances
    /// again.
    pub fn read(
        model: &DataModel,
        instance: InstanceId,
        tree: Option<ClipTree>,
    ) -> Result<AnimationAsset, String> {
        let graph = model.read(instance).is(GRAPH_CLASS);
        let read = || read_graph(model, instance, &placewright_classdata::attributes);
        Ok(AnimationAsset {
            clip: read_clip(model, instance).0,
            graph: graph.then(read).transpose()?,
            tree,
        })
    }
}

impl From<Clip> for AnimationAsset {
    fn from(clip: Clip) -> AnimationAsset {
        AnimationAsset {
            clip,
            graph: None,
            tree: None,
        }
    }
}

/// A clip that is there.
#[derive(Clone)]
pub(super) struct Known {
    pub(super) clip: Rc<Clip>,
    pub(super) graph: Option<Rc<Graph>>,
    pub(super) tree: Option<ClipTree>,
}

impl From<AnimationAsset> for Known {
    fn from(asset: AnimationAsset) -> Known {
        Known {
            clip: Rc::new(asset.clip),
            graph: asset.graph.map(Rc::new),
            tree: asset.tree,
        }
    }
}

/// What is known of one id.
#[derive(Clone)]
pub(super) enum Found {
    /// The clip.
    Known(Known),
    /// The host was asked for it.
    Coming,
    /// There is none.
    None,
}

/// What the name of a clip a script registered holds after its scheme.
const REGISTERED: &str = "placewright-animation-";

/// Whether an id is one a script registered: a name that means nothing on another side,
/// where the same number is of another clip or of none.
pub(super) fn is_registered(id: &str) -> bool {
    id.contains(REGISTERED)
}

/// Every clip there is.
pub(super) struct Library {
    known: RefCell<HashMap<String, Known>>,
    /// Asked of the host and not answered.
    coming: RefCell<HashSet<String>>,
    /// Asked for since the host last took the list.
    wanted: RefCell<Vec<String>>,
    /// The host had none.
    missing: RefCell<HashSet<String>>,
    /// Whether the host answers for the ids asked for.
    fed: Cell<bool>,
    /// How many clips scripts have registered.
    registered: Cell<u64>,
}

impl Library {
    /// A library that has the bundled clips.
    pub(super) fn new() -> mlua::Result<Library> {
        let clips = bundled::clips().map_err(|error| {
            mlua::Error::RuntimeError(format!("a bundled animation does not read: {error}"))
        })?;
        let known = clips
            .into_iter()
            .map(|(name, clip)| (name.to_owned(), AnimationAsset::from(clip).into()));
        Ok(Library {
            known: RefCell::new(known.collect()),
            coming: RefCell::default(),
            wanted: RefCell::default(),
            missing: RefCell::default(),
            fed: Cell::new(false),
            registered: Cell::new(0),
        })
    }

    /// Makes a clip loadable under an id, in place of any it had.
    pub(super) fn add(&self, id: &str, asset: AnimationAsset) {
        let known = asset.into();
        self.known.borrow_mut().insert(canonical(id), known);
    }

    /// A name no other clip has, for one a script registers.
    pub(super) fn new_id(&self, scheme: &str) -> String {
        let number = self.registered.get() + 1;
        self.registered.set(number);
        format!("{scheme}{REGISTERED}{number}")
    }

    /// Finds the clip of an id, and asks the host for one it may have.
    pub(super) fn find(&self, id: &str) -> Found {
        let id = canonical(id);
        let known = self.known.borrow();
        if let Some(known) = known.get(&id) {
            return Found::Known(known.clone());
        }
        let ours = bundled::replacement(&id).and_then(|ours| known.get(ours));
        if let Some(ours) = ours {
            return Found::Known(ours.clone());
        }
        if id.is_empty() || !self.fed.get() || self.missing.borrow().contains(&id) {
            return Found::None;
        }
        if self.coming.borrow_mut().insert(id.clone()) {
            self.wanted.borrow_mut().push(id);
        }
        Found::Coming
    }
}

/// Says the host answers for the animations scripts name: from now on
/// [`take_wanted`] gives what to load.
pub(crate) fn feed(shared: &Shared) {
    shared.animation.library.fed.set(true);
}

/// The ids asked for since this was last called.
pub(crate) fn take_wanted(shared: &Shared) -> Vec<String> {
    shared.animation.library.wanted.take()
}

/// Takes the host's answer for an id: its animation, or why there is none. The tracks
/// that wait for it get their clip, and the threads that wait for it go on.
pub(crate) fn loaded(shared: &Rc<Shared>, id: &str, asset: Result<AnimationAsset, String>) {
    let library = &shared.animation.library;
    let id = canonical(id);
    let waited = library.coming.borrow_mut().remove(&id);
    match asset {
        Ok(asset) => library.add(&id, asset),
        Err(why) => {
            if waited {
                let text = format!("Animation \"{id}\" could not be loaded: {why}");
                shared.emit(OutputLevel::Warn, &text);
            }
            library.missing.borrow_mut().insert(id.clone());
        }
    }
    tracks::clip_came(shared, &id);
    providers::answer(shared, &id);
}
