//! What moved in a span of time, such as one step, and from where: for whoever shows
//! it on its way.

use std::rc::Rc;

use crate::tree::datamodel::DataModel;
use crate::value::CFrame;
use crate::{InstanceId, Value};

/// A place that changed while they were [recorded](DataModel::record_places).
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// The instance.
    pub id: InstanceId,
    /// The property that says where it is: `CFrame`, or the `Transform` of a `Bone`.
    pub property: Rc<str>,
    /// What that was when the recording began.
    pub was: CFrame,
}

/// The places that changed since the recording began.
#[derive(Debug, Default)]
pub(super) struct Places {
    /// The number of the recording, which marks what is in it. The first is 1.
    pass: u32,
    /// Whether it goes on.
    on: bool,
    moved: Vec<Moved>,
}

/// What an instance keeps of the last recording that heard of it.
#[derive(Debug, Default)]
pub(super) struct Marks {
    /// The recording that has its place from before.
    noted: u32,
    /// The recording during which it came into `Workspace`.
    came: u32,
}

impl DataModel {
    /// Starts to note where whatever moves was, until [`take_places`](Self::take_places).
    /// However a move is made, with its events or [quietly](Self::set_quietly), by a
    /// script or the simulation, it is noted.
    pub fn record_places(&mut self) {
        self.places.pass = self.places.pass.wrapping_add(1).max(1);
        self.places.on = true;
        self.places.moved.clear();
    }

    /// Ends the recording. Returns what is elsewhere than when it began, in the order
    /// each first moved, but for what came into `Workspace` meanwhile: that was nowhere
    /// before.
    pub fn take_places(&mut self) -> Vec<Moved> {
        self.places.on = false;
        let mut moved = std::mem::take(&mut self.places.moved);
        let pass = self.places.pass;
        moved.retain(|one| {
            self.inst(one.id)
                .is_ok_and(|instance| !instance.destroyed && instance.marks.came != pass)
                && self.read(one.id).cframe(&one.property) != Some(one.was)
        });
        moved
    }

    /// Notes where an instance is, as a property of it is about to change.
    pub(super) fn note_place(&mut self, id: InstanceId, property: &Rc<str>) {
        if !self.places.on {
            return;
        }
        let Ok(instance) = self.inst(id) else {
            return;
        };
        let places =
            &**property == "CFrame" || &**property == "Transform" && &*instance.class == "Bone";
        if !places || instance.marks.noted == self.places.pass {
            return;
        }
        let Value::CFrame(was) = self.stored(instance, property) else {
            return;
        };
        let pass = self.places.pass;
        if let Ok(instance) = self.inst_mut(id) {
            instance.marks.noted = pass;
        }
        self.places.moved.push(Moved {
            id,
            property: Rc::clone(property),
            was,
        });
    }

    /// Notes that these instances have come under another parent, the old one having
    /// been under `old_chain`.
    pub(super) fn note_coming(&mut self, all: &[InstanceId], old_chain: &[InstanceId]) {
        if !self.places.on {
            return;
        }
        let workspace = self.service("Workspace");
        if workspace.is_some_and(|workspace| old_chain.contains(&workspace)) {
            return;
        }
        let pass = self.places.pass;
        for id in all {
            if let Ok(instance) = self.inst_mut(*id) {
                instance.marks.came = pass;
            }
        }
    }
}
