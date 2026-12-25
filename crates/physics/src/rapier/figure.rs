//! What a character's body has besides its capsule: the solids it carries, its own
//! mass, and what it weighs on a seat.

use super::*;

impl RapierWorld {
    pub(super) fn set_limbs(&mut self, id: BodyId, limbs: &[LimbDesc]) {
        if limbs.is_empty() && !self.limbs.contains_key(&id) {
            return;
        }
        let Some(handle) = self.bodies.get(&id).map(|entry| entry.body) else {
            return;
        };
        let mut old: BTreeMap<BodyId, Limb> = self
            .limbs
            .remove(&id)
            .unwrap_or_default()
            .into_iter()
            .map(|limb| (limb.desc.id, limb))
            .collect();
        let hulls = Rc::clone(&self.hulls);
        let mut kept = Vec::with_capacity(limbs.len());
        for desc in limbs.iter().filter(|limb| valid(&limb.offset)) {
            let same = |limb: &Limb| {
                LimbDesc {
                    offset: desc.offset,
                    ..limb.desc
                } == *desc
            };
            let made_of = desc.solid.hulls.map(|id| (&*hulls, id));
            let place = |own: Pose| pose(&desc.offset) * own;
            let limb = match old.remove(&desc.id) {
                Some(mut limb) if same(&limb) => {
                    if limb.desc.offset != desc.offset {
                        let (_, turned) = solid(desc.solid.shape, desc.solid.size, made_of);
                        if let Some(collider) = self.world.colliders.get_mut(limb.collider) {
                            collider.set_position_wrt_parent(place(turned));
                        }
                        limb.desc.offset = desc.offset;
                    }
                    limb
                }
                other => {
                    if let Some(limb) = other {
                        self.drop_limb(&limb);
                    }
                    let (shape, turned) = solid(desc.solid.shape, desc.solid.size, made_of);
                    let collider = if desc.grips {
                        with_surface(ColliderBuilder::new(shape), &desc.solid.surface)
                    } else {
                        // The controller alone decides how a character moves along what
                        // it touches, and it never bounces.
                        with_surface(ColliderBuilder::new(shape), &SLIPPERY)
                            .restitution_combine_rule(CoefficientCombineRule::Min)
                            .friction_combine_rule(CoefficientCombineRule::Min)
                    };
                    let groups = self.interaction(desc.solid.group);
                    let mut collider = collider.collision_groups(groups).build();
                    collider.set_position(place(turned));
                    // The mass is the whole character's, given to its own body.
                    collider.set_density(0.0);
                    let collider = self.world.insert_collider(collider, Some(handle));
                    self.by_collider.insert(collider.into_raw_parts(), desc.id);
                    self.carried.insert(desc.id, id);
                    self.hook_passing(desc.id, collider);
                    Limb {
                        desc: *desc,
                        collider,
                    }
                }
            };
            kept.push(limb);
        }
        for limb in old.values() {
            self.drop_limb(limb);
        }
        if !kept.is_empty() {
            self.limbs.insert(id, kept);
        }
    }

    fn drop_limb(&mut self, limb: &Limb) {
        self.by_collider.remove(&limb.collider.into_raw_parts());
        self.carried.remove(&limb.desc.id);
        self.world.remove_collider(limb.collider);
    }

    /// Gives every carried solid its collision group again, once what they meet changed.
    pub(super) fn regroup_limbs(&mut self) {
        for limb in self.limbs.values().flatten() {
            let groups = self.interaction(limb.desc.solid.group);
            if let Some(collider) = self.world.colliders.get_mut(limb.collider) {
                collider.set_collision_groups(groups);
            }
        }
    }

    pub(super) fn set_collides(&mut self, id: BodyId, collides: bool) {
        let collider = self.bodies.get(&id).and_then(|entry| entry.collider);
        if let Some(collider) = collider.and_then(|id| self.world.colliders.get_mut(id)) {
            if collider.is_sensor() == collides {
                collider.set_sensor(!collides);
            }
        }
    }

    pub(super) fn set_mass(&mut self, id: BodyId, mass: f32) {
        if !mass.is_finite() || mass <= 0.0 {
            return;
        }
        let Some(entry) = self.bodies.get(&id) else {
            return;
        };
        let body = entry.body;
        let collider = entry.collider;
        let Some(collider) = collider.and_then(|id| self.world.colliders.get_mut(id)) else {
            return;
        };
        if (collider.mass() - mass).abs() <= mass * 1e-3 {
            return;
        }
        collider.set_mass(mass);
        let RapierWorld { world, .. } = self;
        if let Some(body) = world.bodies.get_mut(body) {
            body.recompute_mass_properties_from_colliders(&world.colliders);
        }
    }

    pub(super) fn set_riders(&mut self, riders: &[Rider]) {
        let mut wanted: BTreeMap<(u32, u32), (RigidBodyHandle, MassProperties)> = BTreeMap::new();
        let mut solids: BTreeMap<BodyId, Vec<LimbDesc>> = BTreeMap::new();
        for rider in riders {
            let Some(entry) = self.bodies.get(&rider.on) else {
                continue;
            };
            if !valid(&rider.offset) {
                continue;
            }
            let at = cframe(&(entry.offset * pose(&rider.offset)));
            let own = rider.solids.iter().map(|solid| LimbDesc {
                offset: at.times(&solid.offset),
                ..*solid
            });
            solids.entry(rider.on).or_default().extend(own);
            if !rider.mass.is_finite() || rider.mass <= 0.0 {
                continue;
            }
            let half = rider.size.map(|n| (n * 0.5).max(MIN_HALF_EXTENT));
            let volume = 8.0 * half[0] * half[1] * half[2];
            let own = MassProperties::from_cuboid(rider.mass / volume, vector(half))
                .transform_by(&(entry.offset * pose(&rider.offset)));
            let (_, whole) = wanted
                .entry(entry.body.into_raw_parts())
                .or_insert((entry.body, MassProperties::default()));
            *whole += own;
        }
        for id in std::mem::take(&mut self.ridden) {
            if !solids.contains_key(&id) {
                self.set_limbs(id, &[]);
            }
        }
        for (id, solids) in solids {
            self.set_limbs(id, &solids);
            self.ridden.insert(id);
        }
        for handle in std::mem::take(&mut self.laden) {
            if !wanted.contains_key(&handle.into_raw_parts()) {
                self.lade(handle, MassProperties::default());
            }
        }
        for (handle, load) in wanted.into_values() {
            self.lade(handle, load);
            self.laden.push(handle);
        }
    }

    fn lade(&mut self, handle: RigidBodyHandle, load: MassProperties) {
        let RapierWorld { world, .. } = self;
        let Some(body) = world
            .bodies
            .get_mut(handle)
            .filter(|body| body.is_dynamic())
        else {
            return;
        };
        let before = body.mass();
        body.set_additional_mass_properties(load, false);
        body.recompute_mass_properties_from_colliders(&world.colliders);
        if (body.mass() - before).abs() > before * 1e-3 {
            body.wake_up(true);
        }
    }
}

/// What a character's limbs are made of: nothing holds them back.
const SLIPPERY: Surface = Surface {
    friction: 0.0,
    elasticity: 0.0,
    ..Surface::PLASTIC
};
