//! The [`Replicator`]: the names the server's instances have on the wire, and noting what
//! each client is still to be told of the server's tree.
//!
//! The tree keeps a journal of its changes. Once a turn the [`Replicator`] takes the
//! journal and notes, for each client, which instances moved and which properties
//! were set; a client's changes are then made from its notes and the tree as it is
//! by then. Only a client that has been told nothing is given the tree by walking it.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::datamodel::Follower;
use placewright_core::humanoid;
use placewright_core::{DataModel, InstanceId, TreeChange};

use crate::messages::message::ToClient;
use crate::messages::terrain::{Streaming, TerrainSends, Unwritten};
use crate::messages::wire::{EncodeOther, NetId};
use crate::server_end::bodies::Bodies;
use crate::server_end::distant::Distant;
use crate::server_end::remote::Streams;
use crate::server_end::shared::Shared;
use crate::server_end::units::Units;

pub use crate::server_end::movement::{MovementLimits, Verdict};
pub use crate::server_end::view::ClientView;

/// The services a client is never told of. `CoreGuiConfiguration` is each side's own.
const SERVER_ONLY: [&str; 3] = [
    "ServerScriptService",
    "ServerStorage",
    "CoreGuiConfiguration",
];

/// The children of a `Player` that only that player's client is told of.
const PLAYER_CONTAINERS: [&str; 3] = ["PlayerGui", "PlayerScripts", "Backpack"];

/// The properties of a part of a character that whoever simulates the character
/// writes, and that its owner is therefore not told.
pub(super) const SIMULATED: [&str; 2] = ["CFrame", humanoid::ROOT_VELOCITY];

/// The property that holds the pose animation gives a joint. Each side poses its
/// own joints from the tracks it plays, so it is never told.
pub(super) const POSE: &str = "Transform";

/// Says an instance is never told to any client, nor anything under it. The host
/// gives one for what every client has a copy of from its own build.
pub type Skip = fn(&DataModel, InstanceId) -> bool;

/// The wire names of the server's instances. One for the whole server, so every
/// client knows an instance by the same name.
#[derive(Debug, Default)]
pub struct Replicator {
    names: HashMap<InstanceId, NetId>,
    instances: HashMap<NetId, InstanceId>,
    given: u64,
    skip: Option<Skip>,
    /// The script of those skipped that is told of once it is changed.
    pub(super) shared: Shared,
    pub(super) encode_other: Option<EncodeOther>,
    /// The players' characters, which are streamed rather than told as changes.
    pub(crate) streams: Streams,
    /// What streams as one, while the place streams.
    pub(super) units: Option<Units>,
    /// What stands for models a client does not have.
    pub(super) distant: Distant,
    /// What has been sent of the terrain's changed chunks.
    pub(super) terrain: TerrainSends,
    /// Whether the terrain has been written to since its `SmoothGrid` was set.
    pub(super) unwritten: Unwritten,
    /// Which parts move as one.
    pub(super) bodies: Bodies,
    /// The journal it reads, where that is one of its own.
    follower: Option<Follower>,
    /// Whether it fell so far behind that journal that some of it is lost.
    lost: bool,
}

/// Whether a child of the root is a service clients are told of.
pub(super) fn replicates(model: &DataModel, service: InstanceId) -> bool {
    model
        .class_name(service)
        .is_ok_and(|class| !SERVER_ONLY.contains(&&*class))
}

pub(super) fn class_is(model: &DataModel, id: InstanceId, class: &str) -> bool {
    model.class_name(id).ok().as_deref() == Some(class)
}

impl Replicator {
    /// A replicator for a tree, which keeps a journal of its changes from now on.
    /// The replicator must be the only one to take that journal.
    pub fn attach(model: &mut DataModel) -> Self {
        model.record_changes();
        Replicator::default()
    }

    /// A replicator beside the host's own, for a tool that tells of the tree as it changes. It
    /// has a journal of its own, so nobody else is kept from theirs, and its names are its own
    /// too.
    pub fn beside(model: &DataModel) -> Self {
        Replicator {
            follower: Some(model.follow()),
            ..Replicator::default()
        }
    }

    /// Ends the journal of one that is [beside](Self::beside) the host's.
    pub fn leave(&mut self, model: &DataModel) {
        if let Some(follower) = self.follower.take() {
            model.unfollow(follower);
        }
    }

    /// Whether changes were lost, as [`gather`](Self::gather) was not called for too long. A
    /// view is then right only if it begins anew.
    pub fn is_lost(&self) -> bool {
        self.lost
    }

    /// Reads which chunks of the terrain's grid changed since the last turn; see
    /// [`terrain`](crate::messages::terrain). The host calls it once a turn, after
    /// [`gather`](Self::gather), and then [`terrain_for`](Self::terrain_for) for each
    /// client after its [`changes`](Self::changes). A new value of `SmoothGrid`
    /// crosses as a change instead, with every chunk changed before it.
    pub fn terrain(&mut self, model: &DataModel) {
        let mut sends = std::mem::take(&mut self.terrain);
        sends.turn(model, |terrain| self.name(terrain));
        self.terrain = sends;
    }

    /// The terrain messages for one client this turn, sent after its changes. While
    /// `Workspace.StreamingEnabled` is off, every client is sent the same: this
    /// turn's share of the chunks changed and still waiting. While it is on, the
    /// chunks in this client's range that it lacks or that changed, nearest its focus
    /// first, and under `Opportunistic` the chunks that left its range, as empty.
    /// `now` is the server's clock.
    pub fn terrain_for(
        &mut self,
        model: &DataModel,
        view: &mut ClientView,
        now: f64,
    ) -> Vec<ToClient> {
        if view.whole {
            return Vec::new();
        }
        if let Some(streaming) = Streaming::of(model) {
            view.foci.step(model, view.player, &streaming, now);
        }
        let foci = view.foci.all(model, view.player);
        let mut sends = std::mem::take(&mut self.terrain);
        let messages = sends.for_view(model, &mut view.terrain, &foci, view.limit, |terrain| {
            self.name(terrain)
        });
        self.terrain = sends;
        messages
    }

    /// Gives the test for instances no client is told of.
    pub fn set_skip(&mut self, skip: Skip) {
        self.skip = Some(skip);
    }

    /// Says that a script the [skip test](Self::set_skip) names is, as it is now, what
    /// every client puts into each player's character from its own build. Once the server's
    /// scripts change a copy in a character, the clients are told of it all the same:
    /// [which of its own instances](crate::Change::Own) those are, and what is another in them.
    pub fn share(&mut self, model: &DataModel, script: InstanceId) {
        self.shared.share(model, script);
    }

    /// Gives the coder for values the core does not decode. Without one, a property
    /// holding such a value is not told.
    pub fn set_other_coder(&mut self, encode: EncodeOther) {
        self.encode_other = Some(encode);
    }

    /// The wire name of an instance, given out on first use and never given twice.
    pub fn name(&mut self, id: InstanceId) -> NetId {
        if let Some(name) = self.names.get(&id) {
            return *name;
        }
        self.given += 1;
        let name = NetId(self.given);
        self.names.insert(id, name);
        self.instances.insert(name, id);
        name
    }

    /// The wire name an instance was given, if it was given one.
    pub fn known_name(&self, id: InstanceId) -> Option<NetId> {
        self.names.get(&id).copied()
    }

    /// A wire name for what the client has and the server no longer does.
    pub(super) fn name_of_gone(&mut self) -> NetId {
        self.given += 1;
        NetId(self.given)
    }

    /// The instance a wire name stands for, if it was given out and the instance
    /// has not been destroyed.
    pub fn instance(&self, name: NetId) -> Option<InstanceId> {
        self.instances.get(&name).copied()
    }

    /// Whether the instance itself is kept from this client, wherever it is: the
    /// place's camera, another player's container, or what the host skips.
    pub(super) fn hidden(&self, model: &DataModel, view: &ClientView, id: InstanceId) -> bool {
        let Ok(Some(parent)) = model.parent(id) else {
            return true;
        };
        let class = model.class_name(id).unwrap_or_else(|_| Rc::from(""));
        // Each client has a camera of its own.
        if &*class == "Camera"
            && model.parent(parent) == Ok(Some(model.root()))
            && class_is(model, parent, "Workspace")
        {
            return true;
        }
        if PLAYER_CONTAINERS.contains(&&*class)
            && class_is(model, parent, "Player")
            && view.player != Some(parent)
        {
            return true;
        }
        self.skip.is_some_and(|skip| skip(model, id)) && self.shared.told(model, id).is_none()
    }

    /// Whether this client is told of the instance: it is under a service clients
    /// are told of, and neither it nor anything above it is kept from the client.
    pub(super) fn visible(&self, model: &DataModel, view: &ClientView, id: InstanceId) -> bool {
        self.is_there(model, view, id, false)
    }

    /// The same, or with `anywhere` what it would be if the client were near everything.
    pub(super) fn is_there(
        &self,
        model: &DataModel,
        view: &ClientView,
        id: InstanceId,
        anywhere: bool,
    ) -> bool {
        let root = model.root();
        if view.whole {
            return model.is_destroyed(id) == Ok(false)
                && model.is_descendant_of(id, root) == Ok(true);
        }
        let mut at = id;
        loop {
            if model.is_destroyed(at) != Ok(false)
                || self.hidden(model, view, at)
                || (!anywhere && self.is_out(view, at))
            {
                return false;
            }
            match model.parent(at) {
                Ok(Some(parent)) if parent == root => return replicates(model, at),
                Ok(Some(parent)) => at = parent,
                _ => return false,
            }
        }
    }

    /// Takes the tree's journal and notes for each client what it is still to be
    /// told. The host calls it once a turn with every client's view, and then
    /// [`changes`](Self::changes) for each client. A view that has not been given the
    /// tree notes nothing: it is given the tree as it is when it asks.
    pub fn gather<'a>(
        &mut self,
        model: &mut DataModel,
        views: impl IntoIterator<Item = &'a mut ClientView>,
    ) {
        let journal = match self.follower {
            None => model.take_changes(),
            Some(follower) => model.changes_for(follower).unwrap_or_else(|| {
                self.lost = true;
                Vec::new()
            }),
        };
        self.streams.refresh(model);
        if Streaming::of(model).is_none() {
            self.units = None;
        } else if let Some(units) = &mut self.units {
            units.begin();
            for change in &journal {
                match change {
                    TreeChange::Parent { id, from } => units.parented(model, *id, *from),
                    TreeChange::Property { id, property } => units.set(model, *id, property),
                }
            }
            units.settle(model);
        } else {
            self.units = Some(Units::of(model));
        }
        if journal.is_empty() {
            return;
        }
        let mut views: Vec<&mut ClientView> =
            views.into_iter().filter(|view| view.joined).collect();
        (self.shared).gather(model, self.skip, &journal, &mut views);
        for change in journal {
            match change {
                TreeChange::Parent { id, .. } => {
                    // An instance that is gone for good needs no name. Each view
                    // keeps the name it knows the instance by until it is told.
                    if model.is_destroyed(id) != Ok(false) {
                        if let Some(name) = self.names.remove(&id) {
                            self.instances.remove(&name);
                        }
                    }
                    for view in &mut views {
                        view.note_moved(id);
                    }
                }
                TreeChange::Property { id, property } => {
                    // Where a player's living character is, and its pose, are told
                    // otherwise; see `remote`.
                    let streamed =
                        SIMULATED.contains(&&*property) && self.streams.parts.contains(&id);
                    if &*property == POSE {
                        continue;
                    }
                    for view in views.iter_mut().filter(|view| view.whole || !streamed) {
                        view.note_set(id, &property);
                    }
                }
            }
        }
    }
}
