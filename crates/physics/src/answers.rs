//! What a [`Physics`] answers the scripts of its side, brought up to date with the tree
//! before each answer.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::sensor::{FluidForce, Sensed};
use placewright_core::value::{CFrame, CustomPhysicalProperties};
use placewright_core::world::{
    AssemblyView, Faces, Filter, Impulse, Overlap, PartContact, PartHit, PartWorld, Probe, Sending,
};
use placewright_core::{DataModel, InstanceId};

use crate::rapier::RapierWorld;
use crate::sync::Physics;
use crate::world::PhysicsWorld;

/// A [`Physics`] its host shares with its scripts.
#[derive(Debug)]
pub struct Answers<W: PhysicsWorld = RapierWorld>(pub Rc<RefCell<Physics<W>>>);

impl<W: PhysicsWorld> PartWorld for Answers<W> {
    fn cast(
        &self,
        model: &DataModel,
        origin: [f32; 3],
        direction: [f32; 3],
        filter: &Filter,
    ) -> Option<PartHit> {
        self.0.borrow_mut().look(model, filter.world);
        self.0.borrow().cast(origin, direction, filter)
    }

    fn cast_as_last_seen(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        filter: &Filter,
    ) -> Option<PartHit> {
        self.0.borrow().cast(origin, direction, filter)
    }

    fn cast_shape(
        &self,
        model: &DataModel,
        probe: Probe,
        at: &CFrame,
        sending: &Sending,
        filter: &Filter,
    ) -> Option<PartHit> {
        self.0.borrow_mut().look(model, filter.world);
        self.0.borrow().cast_shape(probe, at, sending, filter)
    }

    fn overlapping(
        &self,
        model: &DataModel,
        probe: Probe,
        at: &CFrame,
        of: Overlap,
        filter: &Filter,
    ) -> Vec<InstanceId> {
        self.0.borrow_mut().look(model, filter.world);
        let physics = self.0.borrow();
        physics.overlapping(probe, at, of, filter)
    }

    fn solids_between(
        &self,
        model: &DataModel,
        low: [f32; 3],
        high: [f32; 3],
        each: &mut dyn FnMut(InstanceId, Faces<'_>),
    ) {
        self.0.borrow_mut().look(model, None);
        self.0.borrow().solids.faces_between(low, high, each);
    }

    fn shapes_given(&self) -> u64 {
        self.0.borrow().solids.given
    }

    fn touching(&self, model: &DataModel, part: InstanceId) -> Vec<InstanceId> {
        self.0.borrow_mut().touching(model, part)
    }

    fn nearest_point(
        &self,
        model: &DataModel,
        part: InstanceId,
        point: [f32; 3],
    ) -> Option<[f32; 3]> {
        self.0.borrow_mut().look(model, None);
        self.0.borrow().nearest_point(part, point)
    }

    fn mass_of(&self, model: &DataModel, part: InstanceId) -> Option<(f32, [f32; 3])> {
        self.0.borrow_mut().mass_of(model, part)
    }

    fn surface_of(&self, model: &DataModel, part: InstanceId) -> Option<CustomPhysicalProperties> {
        Some(self.0.borrow().surface_of(model, part))
    }

    fn assembly(&self, model: &DataModel, part: InstanceId) -> Option<AssemblyView> {
        self.0.borrow_mut().assembly(model, part)
    }

    fn torque(
        &self,
        model: &DataModel,
        part: InstanceId,
        of: [f32; 3],
        back: bool,
    ) -> Option<[f32; 3]> {
        self.0.borrow_mut().torque(model, part, of, back)
    }

    fn sense(&self, model: &DataModel, sensor: InstanceId) -> Option<Sensed> {
        self.0.borrow_mut().sense(model, sensor)
    }

    fn fluid_force(
        &self,
        model: &DataModel,
        part: InstanceId,
        moves: [[f32; 3]; 2],
        at: &CFrame,
    ) -> FluidForce {
        self.0.borrow_mut().fluid_force(model, part, moves, at)
    }

    fn hinges(&self, model: &DataModel, seat: InstanceId) -> usize {
        self.0.borrow_mut().hinges(model, seat).len()
    }

    fn is_grounded(&self, model: &DataModel, part: InstanceId) -> bool {
        self.0.borrow_mut().is_grounded(model, part)
    }

    fn connected(&self, model: &DataModel, part: InstanceId, through: bool) -> Vec<InstanceId> {
        self.0.borrow_mut().connected(model, part, through)
    }

    fn joints_of(&self, model: &DataModel, part: InstanceId) -> Vec<(InstanceId, bool)> {
        self.0.borrow_mut().joints_of(model, part)
    }

    fn push(&self, model: &mut DataModel, part: InstanceId, impulse: Impulse) {
        self.0.borrow_mut().push(model, part, impulse);
    }

    fn velocity_at(&self, model: &DataModel, part: InstanceId, point: [f32; 3]) -> [f32; 3] {
        self.0.borrow_mut().velocity_at(model, part, point)
    }

    fn moved_along(
        &self,
        model: &DataModel,
        part: InstanceId,
        to: &CFrame,
    ) -> Vec<(InstanceId, CFrame)> {
        self.0.borrow_mut().moved_along(model, part, to)
    }

    fn reseat(&self, part: InstanceId) {
        self.0.borrow_mut().reseat(part);
    }

    fn awake(&self) -> usize {
        self.0.borrow().awake()
    }

    fn watch(&self, part: InstanceId, wanted: bool) {
        self.0.borrow_mut().watch(part, wanted);
    }

    fn contacts(&self) -> Vec<PartContact> {
        self.0.borrow().seen_contacts().to_vec()
    }
}
