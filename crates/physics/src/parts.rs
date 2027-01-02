//! What a part is a member of: its assembly, how heavy that is and how it moves, and
//! the pushes a script gives it.

use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_core::ownership::{Ownership, Wish};
use placewright_core::value::vector::{add, cross, scale, sub};
use placewright_core::value::{CFrame, CustomPhysicalProperties};
use placewright_core::world::{AssemblyView, Impulse, PartContact};
use placewright_core::{DataModel, InstanceId, Value};
use rapier3d::prelude::MassProperties;

use crate::constraint::body_of;
use crate::rapier::{array, vector};
use crate::shape::{CutMesh, Fit, MeshShape};
use crate::solids::joints::{Held, Together};
use crate::solids::{Solid, Solids};
use crate::sync::{Physics, ANGULAR_VELOCITY, LINEAR_VELOCITY};
use crate::world::{BodyId, Motion, PhysicsWorld};

impl<W: PhysicsWorld> Physics<W> {
    /// The mass of one part and where its centre of mass is, as the part sees it.
    pub fn mass_of(&mut self, model: &DataModel, part: InstanceId) -> Option<(f32, [f32; 3])> {
        self.solids.refresh(model);
        let of = |solid: &Solid| {
            let own = solid.mass();
            let centre = array(solid.at * own.local_com);
            (own.mass(), solid.part.desc.cframe.point_to_object(centre))
        };
        match self.solids.get(part) {
            Some(solid) => Some(of(solid)),
            None => self.solids.outside(model, part).as_ref().map(of),
        }
    }

    /// What a part is made of: its own `CustomPhysicalProperties`, or else those of its
    /// material.
    pub fn surface_of(&self, model: &DataModel, part: InstanceId) -> CustomPhysicalProperties {
        crate::solids::surface_of(model, part).0
    }

    fn together(&mut self, model: &DataModel, part: InstanceId) -> Option<Rc<Together>> {
        self.solids.refresh(model);
        let leads = self.leads();
        self.solids.assembly(model, part, &leads)
    }

    /// The parts of characters that have a body: their root parts.
    fn leads(&mut self) -> Rc<BTreeSet<InstanceId>> {
        let kept = self.leads.get_or_insert_with(|| {
            let claimed = self.claimed.iter();
            let led = claimed.filter(|id| self.world.contains(BodyId::Instance(**id)));
            Rc::new(led.copied().collect())
        });
        Rc::clone(kept)
    }

    fn whole(&self, together: &Together) -> MassProperties {
        let mut whole = MassProperties::default();
        for id in &together.members {
            let Some(solid) = self.solids.get(*id) else {
                continue;
            };
            if *id == together.root || !solid.part.massless {
                whole += solid.mass().transform_by(&solid.at);
            }
        }
        whole
    }

    fn is_held(&self, together: &Together) -> bool {
        self.solids
            .part(together.root)
            .is_none_or(|root| root.desc.motion == Motion::Fixed)
    }

    /// The part that stands for the assembly a part is in; none outside `Workspace`.
    pub fn root_of(&mut self, model: &DataModel, part: InstanceId) -> Option<InstanceId> {
        self.solids.refresh(model);
        let leads = self.leads();
        self.solids.root_of(model, part, &leads)
    }

    /// The assembly a part is in; none for a part outside `Workspace`.
    pub fn assembly(&mut self, model: &DataModel, part: InstanceId) -> Option<AssemblyView> {
        let together = self.together(model, part)?;
        let (mass, center) = self.heft(&together);
        Some(AssemblyView {
            root: together.root,
            members: together.members.clone(),
            mass,
            center,
        })
    }

    /// The mass of an assembly and its centre, in the world.
    fn heft(&self, together: &Together) -> (f32, [f32; 3]) {
        let whole = self.whole(together);
        // The mass of one that is held is without end, and all of it is where it is held.
        let held = self.is_held(together);
        let own = self.solids.get(together.root).filter(|_| held);
        let (mass, center) = match own {
            Some(root) => (f32::INFINITY, root.at * root.mass().local_com),
            None => (whole.mass(), whole.local_com),
        };
        (mass, array(center))
    }

    /// The torque that gives a part's assembly an angular acceleration, or with `back`
    /// the acceleration a torque gives it. None for one that is held or outside
    /// `Workspace`.
    pub fn torque(
        &mut self,
        model: &DataModel,
        part: InstanceId,
        of: [f32; 3],
        back: bool,
    ) -> Option<[f32; 3]> {
        let together = self.together(model, part)?;
        if self.is_held(&together) {
            return None;
        }
        let whole = self.whole(&together);
        let inertia = whole.reconstruct_inertia_matrix();
        let of = vector(of);
        Some(array(if back {
            inertia.inverse() * of
        } else {
            inertia * of
        }))
    }

    /// Whether a part is joined to an anchored one, straight or through others, so as to
    /// go where that goes.
    pub fn is_joined_to_anchored(&mut self, model: &DataModel, part: InstanceId) -> bool {
        self.solids.refresh(model);
        self.solids.joints(model).is_held(part)
    }

    /// Whether something anchored holds a part where it is.
    pub fn is_grounded(&mut self, model: &DataModel, part: InstanceId) -> bool {
        self.solids.refresh(model);
        let joints = self.solids.joints(model);
        if joints.is_held(part) {
            return true;
        }
        self.solids
            .part(part)
            .is_some_and(|part| part.desc.motion == Motion::Fixed)
    }

    /// The parts rigidly joined to a part: straight to it, or `through` others too.
    pub fn connected(
        &mut self,
        model: &DataModel,
        part: InstanceId,
        through: bool,
    ) -> Vec<InstanceId> {
        self.solids.refresh(model);
        let joints = self.solids.joints(model);
        let mut found = if through {
            joints.joined(part)
        } else {
            joints.neighbours(part).collect()
        };
        found.retain(|id| *id != part);
        let mut seen = std::collections::BTreeSet::new();
        found.retain(|id| seen.insert(*id));
        found
    }

    /// The joints and constraints of a part that work, and whether each only lets it
    /// pass through the other.
    pub fn joints_of(&mut self, model: &DataModel, part: InstanceId) -> Vec<(InstanceId, bool)> {
        self.solids.refresh(model);
        let joints = self.solids.joints(model);
        joints
            .of(part)
            .map(|joint| (joint.id, joint.parts_only))
            .collect()
    }

    /// Whether this side has a say in how an assembly moves: a client has none in how one
    /// of its server's does, nor a server in a player's character or in what a script
    /// gave to a player. It has in what is a player's only for being near.
    fn may_push(&self, model: &DataModel, together: &Together) -> bool {
        let root = together.root;
        let lent = |given: bool| {
            given
                && !self.follows.leaves_the_rest()
                && Ownership::of(model).is_some_and(|owners| {
                    !matches!(owners.wish(&together.members), Wish::Player(_))
                })
        };
        if !self.claimed.contains(&root) {
            // One made just now is not yet known to be local.
            let ours = self.locals.is_own(model, root) && !self.is_still(root);
            return ours || !self.is_theirs(root) || lent(true);
        }
        let character = model.parent(root).ok().flatten();
        let given = character.is_some_and(|character| {
            Ownership::of(model).is_some_and(|owners| owners.is_given(character))
        });
        body_of(model, &self.world, &self.claimed, root)
            .is_some_and(|body| self.world.motion(body) == Some(Motion::Dynamic))
            || lent(given)
    }

    /// Pushes a part's assembly once, by what the push changes of its velocities, which
    /// the tree has at once. It does nothing to one that is held or another side's.
    pub fn push(&mut self, model: &mut DataModel, part: InstanceId, impulse: Impulse) {
        let Some(together) = self.together(model, part) else {
            return;
        };
        if self.is_held(&together) || !self.may_push(model, &together) {
            return;
        }
        let whole = self.whole(&together);
        let (push, turn) = match impulse {
            Impulse::Middle(push) => (push, [0.0; 3]),
            Impulse::At(push, point) => (push, cross(sub(point, array(whole.local_com)), push)),
            Impulse::Turn(turn) => ([0.0; 3], turn),
        };
        let faster = scale(push, whole.inv_mass);
        let inertia = whole.reconstruct_inertia_matrix();
        let spin = if turn == [0.0; 3] {
            turn
        } else {
            array(inertia.inverse() * vector(turn))
        };
        for (name, by) in [(LINEAR_VELOCITY, faster), (ANGULAR_VELOCITY, spin)] {
            if by == [0.0; 3] || !by.iter().all(|n| n.is_finite()) {
                continue;
            }
            let now = model.read(together.root).finite_vector(name);
            let next = Value::Vector3(add(now.unwrap_or_default(), by));
            for id in &together.members {
                // Fails only for a part already gone, which needs nothing more.
                let _ = model.set_unchecked_quietly(*id, name, next.clone());
            }
        }
    }

    /// How a point fixed to a part moves.
    pub fn velocity_at(
        &mut self,
        model: &DataModel,
        part: InstanceId,
        point: [f32; 3],
    ) -> [f32; 3] {
        let (root, centre) = match self.together(model, part) {
            Some(together) => (together.root, self.heft(&together).1),
            None => {
                let at = model.read(part).finite_vector("Position");
                (part, at.unwrap_or_default())
            }
        };
        let read = |name: &str| model.read(root).finite_vector(name).unwrap_or_default();
        let turning = cross(read(ANGULAR_VELOCITY), sub(point, centre));
        add(read(LINEAR_VELOCITY), turning)
    }

    /// Says a script moved a part and not what it is joined to: a `WeldConstraint` holds
    /// it where it now is.
    pub fn reseat(&mut self, part: InstanceId) {
        self.reseated.insert(part);
    }

    /// How many moving parts have not come to rest.
    pub fn awake(&self) -> usize {
        let moving = self.moving.iter();
        moving
            .filter(|id| !self.world.is_asleep(BodyId::Instance(**id)))
            .count()
    }

    /// Has the contacts of a part kept at each step, or no longer.
    pub fn watch(&mut self, part: InstanceId, wanted: bool) {
        if wanted {
            self.watched.insert(part);
        } else {
            self.watched.remove(&part);
        }
    }

    /// The contacts of the parts that are watched in the last step.
    pub fn seen_contacts(&self) -> &[PartContact] {
        &self.seen_contacts
    }

    /// The names of the meshes parts are to collide as that nobody has given yet.
    pub fn wanted_meshes(&self) -> impl Iterator<Item = std::rc::Rc<str>> {
        let all = self.models.values().map(|(solids, _)| solids);
        let mut wanted = self.solids.wanted_meshes();
        wanted.extend(all.flat_map(Solids::wanted_meshes));
        wanted.into_iter()
    }

    /// Gives the mesh of a content name, or none for one that cannot be had. A part made from it is a box until it is given, and stays
    /// one if there is none.
    pub fn give_mesh(&mut self, model: &DataModel, content: &str, mesh: Option<MeshShape<'_>>) {
        let cuts = mesh.map(|mesh| {
            let fits = self.wanted_fits(content).into_iter();
            fits.map(|fit| (fit, CutMesh::new(mesh, fit)))
                .collect::<Vec<_>>()
        });
        self.give_hulls(model, content, cuts.as_deref());
    }

    /// How closely parts are to collide as a mesh that nobody has given yet, for a host
    /// that has its [hulls](CutMesh) made elsewhere.
    pub fn wanted_fits(&self, content: &str) -> BTreeSet<Fit> {
        let all = self.models.values().map(|(solids, _)| solids);
        std::iter::once(&self.solids)
            .chain(all)
            .flat_map(|solids| solids.wanted_fits(content))
            .collect()
    }

    /// As [`give_mesh`](Self::give_mesh), with the mesh cut already, at each of the fits
    /// given.
    pub fn give_hulls(
        &mut self,
        model: &DataModel,
        content: &str,
        cuts: Option<&[(Fit, CutMesh)]>,
    ) {
        self.solids.give_hulls(model, content, cuts);
        for (solids, _) in self.models.values_mut() {
            solids.give_hulls(model, content, cuts);
        }
    }

    /// The parts that move as one with each of `moved`, those themselves too, an assembly
    /// at a time: its root first, and every other after the part that holds it.
    pub fn held(
        &mut self,
        model: &DataModel,
        moved: impl IntoIterator<Item = InstanceId>,
    ) -> Vec<Held> {
        let mut moved = moved.into_iter().peekable();
        if moved.peek().is_none() {
            return Vec::new();
        }
        self.solids.refresh(model);
        let leads = self.leads();
        self.solids.held(model, moved, &leads)
    }

    /// Where the parts of an assembly go when one of them is put somewhere: each other
    /// part and its new place.
    pub fn moved_along(
        &mut self,
        model: &DataModel,
        part: InstanceId,
        to: &CFrame,
    ) -> Vec<(InstanceId, CFrame)> {
        let Some(together) = self.together(model, part) else {
            return Vec::new();
        };
        let Some(from) = self
            .solids
            .part(part)
            .map(|part| part.desc.cframe.inverse())
        else {
            return Vec::new();
        };
        let others = together.members.iter().filter(|id| **id != part);
        others
            .filter_map(|id| {
                let at = self.solids.part(*id)?.desc.cframe;
                Some((*id, to.times(&from.times(&at))))
            })
            .collect()
    }
}

impl Solid {
    /// The mass of the part, about its own solid.
    pub(crate) fn mass(&self) -> MassProperties {
        let density = self.part.desc.surface.density;
        let density = if density.is_finite() { density } else { 0.0 };
        let density = density.max(0.0001);
        match self.bulk {
            Some(mut bulk) => {
                bulk.set_mass(bulk.mass() * density, true);
                bulk
            }
            None => self.shape.mass_properties(density),
        }
    }
}
