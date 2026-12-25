//! What a script asks of streaming, kept with the instance it is asked of until the server
//! or the client takes it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::part::PartShape;
use crate::value::CFrame;
use crate::{DataModel, InstanceId};

/// A point a script asked to have streamed round a player.
#[derive(Clone, Debug)]
pub struct StreamRequest {
    pub position: [f32; 3],
    /// Set once the player's client has what is round the point.
    pub done: Rc<Cell<bool>>,
}

/// The points a `Player` asked to have streamed round, with `RequestStreamAroundAsync`.
/// Kept with the `Player` by [`DataModel::attached`](crate::DataModel::attached); whoever
/// runs that side of the game takes them each turn.
#[derive(Debug, Default)]
pub struct StreamRequests(RefCell<Vec<StreamRequest>>);

impl StreamRequests {
    /// Asks for a point. What is given back says when it is there.
    pub fn ask(&self, position: [f32; 3]) -> Rc<Cell<bool>> {
        let done = Rc::new(Cell::new(false));
        self.0.borrow_mut().push(StreamRequest {
            position,
            done: Rc::clone(&done),
        });
        done
    }

    /// The points asked for since they were last taken.
    pub fn take(&self) -> Vec<StreamRequest> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

/// Instances kept with another, each once: the parts a `Player` has beside its
/// `ReplicationFocus`, given with `AddReplicationFocus`; or the players a `Model` is
/// persistent for, given with `AddPersistentPlayer`.
#[derive(Debug)]
pub struct Kept<const WHAT: usize>(RefCell<Vec<InstanceId>>);

/// A player's further foci.
pub type ReplicationFoci = Kept<0>;
/// The players a model is persistent for.
pub type PersistentPlayers = Kept<1>;

impl<const WHAT: usize> Default for Kept<WHAT> {
    fn default() -> Self {
        Kept(RefCell::default())
    }
}

impl<const WHAT: usize> Kept<WHAT> {
    pub fn add(&self, id: InstanceId) {
        let mut all = self.0.borrow_mut();
        if !all.contains(&id) {
            all.push(id);
        }
    }

    pub fn remove(&self, id: InstanceId) {
        self.0.borrow_mut().retain(|kept| *kept != id);
    }

    pub fn has(&self, id: InstanceId) -> bool {
        self.0.borrow().contains(&id)
    }

    pub fn all(&self) -> Vec<InstanceId> {
        self.0.borrow().clone()
    }
}

/// A part that is drawn where the client does not have the real one: only its shape, in its
/// colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistantPart {
    pub cframe: CFrame,
    pub size: [f32; 3],
    pub shape: PartShape,
    pub color: [f32; 3],
}

/// The parts a client draws in place of those it does not have. Kept with `Workspace`;
/// scripts see nothing of them.
#[derive(Debug, Default)]
pub struct Distant(pub RefCell<Vec<DistantPart>>);

/// Where a player may appear next: its `RespawnLocation`, or else every `SpawnLocation` in
/// `Workspace` that is open to it.
pub fn spawns(model: &DataModel, player: InstanceId) -> Vec<InstanceId> {
    const CLASS: &str = "SpawnLocation";
    let read = model.read(player);
    let in_place = |id: InstanceId| {
        let workspace = model.service("Workspace");
        workspace.is_some_and(|workspace| model.is_descendant_of(id, workspace) == Ok(true))
    };
    let neutral = read.flag("Neutral", true);
    let team = read.value("TeamColor");
    let open = |id: InstanceId| {
        let spawn = model.read(id);
        in_place(id)
            && spawn.flag("Enabled", true)
            && (spawn.flag("Neutral", true) || (!neutral && spawn.value("TeamColor") == team))
    };
    match read.instance_of("RespawnLocation", CLASS) {
        Some(own) if open(own) => vec![own],
        _ => model.instances_of(CLASS).filter(|id| open(*id)).collect(),
    }
}
