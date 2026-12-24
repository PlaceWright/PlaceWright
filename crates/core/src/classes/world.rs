//! What scripts ask of the simulated world about its parts, as the simulation answers
//! it. The binding of scripts knows no physics: the host hands it one of these.

use crate::classes::sensor::{FluidForce, Sensed};
use crate::value::{CFrame, CustomPhysicalProperties};
use crate::{DataModel, InstanceId};

/// The part a ray or a shape hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartHit {
    /// The part, or the `Terrain`.
    pub part: InstanceId,
    /// For the terrain, the number of the `Enum.Material` item of the voxel hit; for
    /// a part, nothing: its own `Material` tells.
    pub material: Option<u32>,
    /// How far along the way, in studs.
    pub distance: f32,
    /// Where.
    pub point: [f32; 3],
    /// The surface's outward direction there, of length 1.
    pub normal: [f32; 3],
}

/// What a query sees.
#[derive(Clone, Copy)]
pub struct Filter<'a> {
    /// The `WorldModel` whose parts it sees; none for those of `Workspace`.
    pub world: Option<InstanceId>,
    /// Says yes for a part it passes by.
    pub skip: &'a dyn Fn(InstanceId) -> bool,
    /// The collision group it asks as; one that is not registered meets every group.
    pub group: Option<&'a str>,
    /// Whether it sees a part by its `CanCollide` and not by its `CanQuery`.
    pub by_can_collide: bool,
    /// Whether it passes through the terrain's water.
    pub ignore_water: bool,
}

impl<'a> Filter<'a> {
    /// One that sees all but what `skip` says yes to, and the water unless told not to.
    pub fn past(skip: &'a dyn Fn(InstanceId) -> bool, ignore_water: bool) -> Filter<'a> {
        Filter {
            world: None,
            skip,
            group: None,
            by_can_collide: false,
            ignore_water,
        }
    }
}

/// The shape a query asks with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Probe {
    /// A box of a full size.
    Block([f32; 3]),
    /// A ball of a radius.
    Ball(f32),
    /// The solid of a part, stretched to another size if one is given.
    Part(InstanceId, Option<[f32; 3]>),
}

/// How a shape is sent on its way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sending {
    /// Where to, from where it is; its length is how far.
    pub direction: [f32; 3],
    /// How near to a surface counts as hitting it.
    pub margin: f32,
    /// By what share of itself it has grown at the end of the way.
    pub gradient: f32,
}

/// What counts as sharing space with a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlap {
    /// How near to it is near enough.
    pub margin: f32,
    /// Whether a part's box is meant and not its solid.
    pub boxes: bool,
    /// The most parts to find.
    pub most: usize,
}

/// The parts that move as one with a part, and how heavy they are together.
#[derive(Clone, Debug, PartialEq)]
pub struct AssemblyView {
    /// The part that stands for all.
    pub root: InstanceId,
    /// Every part of it, the root first.
    pub members: Vec<InstanceId>,
    /// The sum of its parts' masses; infinite if it is anchored.
    pub mass: f32,
    /// Its centre of mass, in the world.
    pub center: [f32; 3],
}

/// What a script pushes a part with, once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Impulse {
    /// Through the centre of mass.
    Middle([f32; 3]),
    /// Through a point of the world: the push, then the point.
    At([f32; 3], [f32; 3]),
    /// A turn.
    Turn([f32; 3]),
}

/// Two parts whose surfaces met in a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartContact {
    /// The two.
    pub parts: [InstanceId; 2],
    /// Seconds into the step.
    pub time: f64,
    /// The middle of where they touched.
    pub point: [f32; 3],
    /// The direction out of the first and into the second, of length 1.
    pub normal: [f32; 3],
    /// How the second moved there, seen from the first, before they met.
    pub velocity: [f32; 3],
    /// How much of the two surfaces touched, in square studs.
    pub area: f32,
}

/// What a solid looks like, for whoever goes by its surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Faces<'a> {
    /// A box: where it is and its size.
    Box(&'a CFrame, [f32; 3]),
    /// A solid with no hollows, by the triangles of its surface. A part with hollows is
    /// several of these.
    Hull(&'a [[[f32; 3]; 3]]),
}

/// A simulated world, asked about the parts under `Workspace` as the tree has them now.
/// What it does not answer is as if nothing were there. The tree is borrowed while it
/// is asked, so it must not borrow it itself.
pub trait PartWorld {
    /// Casts a ray from a place along a direction, whose length is how far it reaches.
    fn cast(
        &self,
        _model: &DataModel,
        _origin: [f32; 3],
        _direction: [f32; 3],
        _filter: &Filter,
    ) -> Option<PartHit> {
        None
    }

    /// As [`cast`](Self::cast), among the parts as they were when it was last asked or
    /// stepped, for a caller that is changing the tree meanwhile.
    fn cast_as_last_seen(
        &self,
        _origin: [f32; 3],
        _direction: [f32; 3],
        _filter: &Filter,
    ) -> Option<PartHit> {
        None
    }

    /// Casts a shape from a place.
    fn cast_shape(
        &self,
        _model: &DataModel,
        _probe: Probe,
        _at: &CFrame,
        _sending: &Sending,
        _filter: &Filter,
    ) -> Option<PartHit> {
        None
    }

    /// The parts that share space with a shape.
    fn overlapping(
        &self,
        _model: &DataModel,
        _probe: Probe,
        _at: &CFrame,
        _of: Overlap,
        _filter: &Filter,
    ) -> Vec<InstanceId> {
        Vec::new()
    }

    /// Hands over every part that collides and whose bounds meet a box between two
    /// corners, by its pieces. The terrain is not among them.
    fn solids_between(
        &self,
        _model: &DataModel,
        _low: [f32; 3],
        _high: [f32; 3],
        _each: &mut dyn FnMut(InstanceId, Faces<'_>),
    ) {
    }

    /// A number that grows each time parts take another shape with no change in the tree,
    /// as when the mesh they are made from has come.
    fn shapes_given(&self) -> u64 {
        0
    }

    /// The parts in contact with a part, as `BasePart:GetTouchingParts` has them.
    fn touching(&self, _model: &DataModel, _part: InstanceId) -> Vec<InstanceId> {
        Vec::new()
    }

    /// The point of a part nearest to another point.
    fn nearest_point(
        &self,
        _model: &DataModel,
        _part: InstanceId,
        _point: [f32; 3],
    ) -> Option<[f32; 3]> {
        None
    }

    /// The mass of one part and its centre of mass, as the part sees it.
    fn mass_of(&self, _model: &DataModel, _part: InstanceId) -> Option<(f32, [f32; 3])> {
        None
    }

    /// What a part is made of.
    fn surface_of(
        &self,
        _model: &DataModel,
        _part: InstanceId,
    ) -> Option<CustomPhysicalProperties> {
        None
    }

    /// The assembly a part is in; none outside `Workspace`.
    fn assembly(&self, _model: &DataModel, _part: InstanceId) -> Option<AssemblyView> {
        None
    }

    /// The torque that gives a part's assembly an angular acceleration, or with `back`
    /// the acceleration a torque gives it. None for one that is held.
    fn torque(
        &self,
        _model: &DataModel,
        _part: InstanceId,
        _of: [f32; 3],
        _back: bool,
    ) -> Option<[f32; 3]> {
        None
    }

    /// What a sensor finds; none for what is no sensor.
    fn sense(&self, _model: &DataModel, _sensor: InstanceId) -> Option<Sensed> {
        None
    }

    /// How the air would push a part that moved so, its speed and then its spin, and
    /// was there.
    fn fluid_force(
        &self,
        _model: &DataModel,
        _part: InstanceId,
        _moves: [[f32; 3]; 2],
        _at: &CFrame,
    ) -> FluidForce {
        FluidForce::default()
    }

    /// How many hinges a `VehicleSeat` turns.
    fn hinges(&self, _model: &DataModel, _seat: InstanceId) -> usize {
        0
    }

    /// Whether something anchored holds a part where it is.
    fn is_grounded(&self, _model: &DataModel, _part: InstanceId) -> bool {
        false
    }

    /// The parts rigidly joined to a part, straight or `through` others too.
    fn connected(&self, _model: &DataModel, _part: InstanceId, _through: bool) -> Vec<InstanceId> {
        Vec::new()
    }

    /// The joints and constraints of a part, and whether each only lets it pass through
    /// the other part.
    fn joints_of(&self, _model: &DataModel, _part: InstanceId) -> Vec<(InstanceId, bool)> {
        Vec::new()
    }

    /// Pushes a part's assembly once.
    fn push(&self, _model: &mut DataModel, _part: InstanceId, _impulse: Impulse) {}

    /// How a point fixed to a part moves.
    fn velocity_at(&self, _model: &DataModel, _part: InstanceId, _point: [f32; 3]) -> [f32; 3] {
        [0.0; 3]
    }

    /// Where the other parts of an assembly go when one is put somewhere.
    fn moved_along(
        &self,
        _model: &DataModel,
        _part: InstanceId,
        _to: &CFrame,
    ) -> Vec<(InstanceId, CFrame)> {
        Vec::new()
    }

    /// Says a script moved a part and not what it is joined to.
    fn reseat(&self, _part: InstanceId) {}

    /// How many moving parts have not come to rest.
    fn awake(&self) -> usize {
        0
    }

    /// Has the contacts of a part kept at each step, or no longer.
    fn watch(&self, _part: InstanceId, _wanted: bool) {}

    /// The contacts of the watched parts in the last step.
    fn contacts(&self) -> Vec<PartContact> {
        Vec::new()
    }
}
