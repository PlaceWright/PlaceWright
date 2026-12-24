//! What characters do to the parts they stand and sit on.

use placewright_core::{DataModel, InstanceId};

use crate::sync::Physics;
use crate::world::{BodyId, BoxDesc, PhysicsWorld, Rider};

/// A push at a point of a body through the next step, all of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    /// The body.
    pub on: BodyId,
    /// The push, in mass times studs per second squared.
    pub force: [f32; 3],
    /// Where, in world space.
    pub point: [f32; 3],
}

impl<W: PhysicsWorld> Physics<W> {
    /// Pushes on a body through the next [`step`](Self::step).
    pub fn press(&mut self, load: Load) {
        self.loads.push(load);
    }

    /// Everyone who rides on a part from the next [`sync`](Self::sync) on.
    pub fn set_riders(&mut self, riders: Vec<Rider>) {
        self.riders = riders;
    }

    /// The solid of a part under `Workspace`, whoever moves it.
    pub fn solid_of(&self, part: InstanceId) -> Option<&BoxDesc> {
        self.solids.part(part).map(|part| &part.desc)
    }

    /// What the parts weigh together, those that are `Massless` left out but for the
    /// first.
    pub fn weight_of(&mut self, model: &DataModel, parts: &[InstanceId]) -> f32 {
        self.solids.refresh(model);
        let of = |(at, id): (usize, &InstanceId)| {
            let solid = self.solids.get(*id)?;
            (at == 0 || !solid.part.massless).then(|| solid.mass().mass())
        };
        parts.iter().enumerate().filter_map(of).sum()
    }

    /// Makes each push for one of the parts a step is made of.
    pub(crate) fn press_on(&mut self) {
        for load in &self.loads {
            (self.world).add_force(load.on, load.force, load.point, [0.0; 3]);
        }
    }
}
