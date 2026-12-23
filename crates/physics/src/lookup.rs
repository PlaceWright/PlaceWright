//! What a script asks of where parts are: rays, shapes cast, and what is in a place.
//!
//! Parts are where the tree has them now, which [`Physics::look`] brings up to date;
//! the terrain and its water are as the last [`Physics::sync`] built them.

use placewright_core::part::PartShape;
use placewright_core::value::vector::{direction as unit, length, scale};
use placewright_core::value::CFrame;
use placewright_core::world::{Filter, Overlap, PartHit, Probe, Sending};
use placewright_core::{DataModel, InstanceId};
use placewright_terrain::Material;
use rapier3d::parry::shape::SharedShape;

use crate::rapier::{array, pose, vector};
use crate::shape::{self, half};
use crate::solids::query::{first_meeting, Met, Swept};
use crate::solids::{Sieve, Solids};
use crate::sync::Physics;
use crate::terrain::water;
use crate::world::{BodyId, Form, PhysicsWorld};

/// How many syncs the parts of a `WorldModel` are kept after a query.
const KEPT: u64 = 120;

impl<W: PhysicsWorld> Physics<W> {
    /// Brings the parts queries see up to date with the tree, those of a `WorldModel`
    /// too if one is asked about. It costs by what changed since the last time.
    pub fn look(&mut self, model: &DataModel, world: Option<InstanceId>) {
        self.solids.refresh(model);
        if let Some(world) = world {
            let pass = self.pass;
            let (solids, asked) = self
                .models
                .entry(world)
                .or_insert_with(|| (Solids::of_model(world), pass));
            solids.refresh(model);
            *asked = pass;
        }
    }

    /// Lets go of each `WorldModel` nobody has asked about for a while.
    pub(crate) fn leave_models(&mut self, model: &DataModel) {
        let pass = self.pass;
        self.models.retain(|_, (solids, asked)| {
            let keep = *asked + KEPT > pass;
            if !keep {
                solids.leave(model);
            }
            keep
        });
    }

    /// The parts a query sees, if there are any.
    fn seen(&self, filter: &Filter) -> &Solids {
        filter
            .world
            .and_then(|world| self.models.get(&world))
            .map_or(&self.solids, |(solids, _)| solids)
    }

    /// Casts a ray as `Workspace:Raycast` does with no parameters: from `origin` along
    /// `direction`, whose length is how far it reaches. `skip` says yes for a part it
    /// passes through.
    pub fn cast_ray(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        skip: &dyn Fn(InstanceId) -> bool,
    ) -> Option<PartHit> {
        self.cast_ray_with(origin, direction, skip, false)
    }

    /// As [`cast_ray`](Self::cast_ray), with `RaycastParams.IgnoreWater`.
    pub fn cast_ray_with(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        skip: &dyn Fn(InstanceId) -> bool,
        ignore_water: bool,
    ) -> Option<PartHit> {
        self.cast(origin, direction, &Filter::past(skip, ignore_water))
    }

    /// Casts a ray. It passes through a part it starts in. Unless told to pass through
    /// water it stops where it enters the terrain's and names the `Terrain` and
    /// `Enum.Material.Water`; one that starts in water meets it only where it enters
    /// it again.
    pub fn cast(&self, origin: [f32; 3], direction: [f32; 3], filter: &Filter) -> Option<PartHit> {
        let way = way(origin, direction)?;
        let reach = length(direction);
        let sieve = self.sieve(filter);
        let part = self
            .seen(filter)
            .cast_ray(vector(origin), vector(way), reach, &sieve);
        let mut best = part.map(PartHit::from);
        if let Some(ground) = self.ground_for(filter) {
            let short = best.map_or(reach, |hit| hit.distance);
            let others = |body: BodyId| body != ground;
            let hit = self.world.cast_ray_where(origin, way, short, &others);
            best = hit.and_then(|hit| self.of_ground(hit)).or(best);
        }
        let short = best.map_or(reach, |hit| hit.distance);
        self.water_hit(origin, way, short, filter).or(best)
    }

    /// Casts a shape. It passes through what it starts in. The water it meets is what
    /// is in the way of the foremost point of its middle.
    pub fn cast_shape(
        &self,
        probe: Probe,
        at: &CFrame,
        sending: &Sending,
        filter: &Filter,
    ) -> Option<PartHit> {
        let way = way(at.position, sending.direction)?;
        let reach = length(sending.direction);
        let (form, _) = self.form(probe, at, 1.0)?;
        let swept = Swept {
            shape: &*form.shape,
            at: form.at,
            way: vector(way),
            reach,
            margin: sending.margin,
        };
        let sieve = self.sieve(filter);
        let grows = sending.gradient != 0.0;
        let grown = |share: f32| {
            self.form(probe, at, 1.0 + sending.gradient * share)
                .map_or_else(|| form.shape.clone(), |(form, _)| form.shape)
        };
        let part = if grows {
            self.seen(filter).cast_growing(&swept, &grown, &sieve)
        } else {
            self.seen(filter).cast_shape(&swept, &sieve)
        };
        let mut best = part.map(PartHit::from);
        if let Some(ground) = self.ground_for(filter) {
            let short = best.map_or(reach, |hit| hit.distance);
            let hit = if grows {
                self.grown_onto(ground, &swept, &grown, short)
            } else {
                let margin = sending.margin;
                self.world.meets(ground, &form, way, short, margin)
            };
            best = hit.and_then(|hit| self.of_ground(hit)).or(best);
        }
        let short = best.map_or(reach, |hit| hit.distance);
        let bounds = form.shape.compute_aabb(&form.at);
        let ahead = (0..3)
            .map(|axis| bounds.half_extents()[axis] / way[axis].abs().max(1e-6))
            .fold(f32::INFINITY, f32::min);
        let foremost = [0, 1, 2].map(|axis| at.position[axis] + way[axis] * ahead);
        self.water_hit(foremost, way, short, filter).or(best)
    }

    /// Where a shape that grows on its way first meets the terrain.
    fn grown_onto(
        &self,
        ground: BodyId,
        swept: &Swept,
        grown: &dyn Fn(f32) -> SharedShape,
        reach: f32,
    ) -> Option<crate::world::RayHit> {
        let form = |share: f32| Form {
            shape: grown(share),
            at: swept.placed(share),
        };
        let meets = |share: f32| self.world.is_near(ground, &form(share), swept.margin);
        if meets(0.0) {
            return None;
        }
        let [clear, met] = first_meeting(reach / swept.reach, &meets)?;
        // A last small way at the size it is then tells which surface it is.
        let little = swept.reach * (met - clear) + swept.margin + 0.05;
        let way = array(swept.way);
        let hit = self
            .world
            .meets(ground, &form(clear), way, little, swept.margin);
        let mut hit = hit.unwrap_or(crate::world::RayHit {
            body: ground,
            distance: 0.0,
            point: array(form(met).at.translation),
            normal: scale(way, -1.0),
        });
        hit.distance = swept.reach * met;
        Some(hit)
    }

    /// The parts in a place, the `Terrain` among them where its ground is: those whose
    /// solid shares space with the shape, or with `boxes` whose box does. A `margin`
    /// above zero counts those that come so near.
    pub fn overlapping(
        &self,
        probe: Probe,
        at: &CFrame,
        of: Overlap,
        filter: &Filter,
    ) -> Vec<InstanceId> {
        let Overlap {
            margin,
            boxes,
            most,
        } = of;
        let Some((form, _)) = self.form(probe, at, 1.0) else {
            return Vec::new();
        };
        let sieve = self.sieve(filter);
        let mut found =
            self.seen(filter)
                .overlaps(&*form.shape, &form.at, margin, boxes, &sieve, most);
        if found.len() < most {
            if let Some(BodyId::Instance(ground)) = self
                .ground_for(filter)
                .filter(|ground| self.world.is_near(*ground, &form, margin))
            {
                found.push(ground);
            }
        }
        found
    }

    /// The point of a part's surface or inside nearest to another point.
    pub fn nearest_point(&self, part: InstanceId, point: [f32; 3]) -> Option<[f32; 3]> {
        self.solids.nearest_point(part, vector(point)).map(array)
    }

    /// The parts in contact with a part, as `BasePart:GetTouchingParts` has them.
    pub fn touching(&mut self, model: &DataModel, part: InstanceId) -> Vec<InstanceId> {
        self.solids.refresh(model);
        self.solids.touching(model, part)
    }

    fn sieve<'a>(&self, filter: &Filter<'a>) -> Sieve<'a> {
        Sieve {
            skip: filter.skip,
            group: self.group_of(filter),
            by_can_collide: filter.by_can_collide,
        }
    }

    fn group_of(&self, filter: &Filter) -> Option<u8> {
        self.solids.groups.number(filter.group?)
    }

    /// The solid of a probe and how it is turned in its place.
    fn form(&self, probe: Probe, at: &CFrame, by: f32) -> Option<(Form, PartShape)> {
        let by = by.max(0.0);
        let (shape, turned, kind) = match probe {
            Probe::Block(size) => {
                let [x, y, z] = size.map(|n| half(n * by));
                let shape = SharedShape::cuboid(x, y, z);
                (shape, Default::default(), PartShape::Block)
            }
            Probe::Ball(radius) => {
                let shape = SharedShape::ball(half(radius * 2.0 * by));
                (shape, Default::default(), PartShape::Ball)
            }
            Probe::Part(part, size) => {
                let all = self.models.values().map(|(solids, _)| solids);
                let solids = std::iter::once(&self.solids)
                    .chain(all)
                    .find(|solids| solids.part(part).is_some())?;
                let desc = solids.part(part)?.desc;
                let size = size.unwrap_or(desc.size).map(|n| n * by);
                let hulls = desc.hulls.map(|id| (&**solids.hulls(), id));
                let (shape, turned) = shape::solid(desc.shape, size, hulls);
                (shape, turned, desc.shape)
            }
        };
        let at = pose(at) * turned;
        Some((Form { shape, at }, kind))
    }

    /// The terrain's body, if it has one and the query sees it.
    fn ground_for(&self, filter: &Filter) -> Option<BodyId> {
        if filter.world.is_some() {
            return None;
        }
        let id = self.terrain.as_ref()?.id;
        let met = match (self.group_of(filter), self.ground_group) {
            (Some(one), Some(two)) => self.solids.groups.collide(one, two),
            _ => true,
        };
        let body = BodyId::Instance(id);
        (met && !(filter.skip)(id) && self.world.contains(body)).then_some(body)
    }

    fn of_ground(&self, hit: crate::world::RayHit) -> Option<PartHit> {
        let BodyId::Instance(part) = hit.body else {
            return None;
        };
        let terrain = self.terrain_materials();
        Some(PartHit {
            part,
            material: terrain.and_then(|terrain| terrain.material(hit.body, hit.point)),
            distance: hit.distance,
            point: hit.point,
            normal: hit.normal,
        })
    }

    /// Where a ray along `way`, of length 1, enters the terrain's water within `reach`
    /// studs, if it does.
    fn water_hit(
        &self,
        origin: [f32; 3],
        way: [f32; 3],
        reach: f32,
        filter: &Filter,
    ) -> Option<PartHit> {
        let terrain = self.terrain.as_ref()?;
        if filter.world.is_some()
            || filter.ignore_water
            || terrain.water.is_empty()
            || (filter.skip)(terrain.id)
        {
            return None;
        }
        let live = terrain.live.try_borrow().ok()?;
        let (distance, normal) = water::cast(live.grid(), &terrain.water, origin, way, reach)?;
        Some(PartHit {
            part: terrain.id,
            material: Some(Material::WATER.enum_value()),
            distance,
            point: [0, 1, 2].map(|axis| origin[axis] + way[axis] * distance),
            normal,
        })
    }
}

/// The direction of a way of any length above zero, from a place that is one.
fn way(origin: [f32; 3], direction: [f32; 3]) -> Option<[f32; 3]> {
    let there = origin.iter().chain(&direction).all(|n| n.is_finite());
    there.then(|| unit(direction)).flatten()
}

impl From<Met> for PartHit {
    fn from(met: Met) -> PartHit {
        PartHit {
            part: met.part,
            material: None,
            distance: met.distance,
            point: array(met.point),
            normal: array(met.normal),
        }
    }
}
