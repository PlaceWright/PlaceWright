//! [`RapierWorld`] as a [`PhysicsWorld`]: most of it is in the files beside this one.

use super::body::made_piece;
use super::*;

impl PhysicsWorld for RapierWorld {
    fn set_gravity(&mut self, gravity: f32) {
        if !gravity.is_finite() || self.gravity() == gravity {
            return;
        }
        self.world.gravity = Vector::new(0.0, -gravity, 0.0);
        // A body at rest would not notice the change.
        self.world.wake_up_all(false);
    }

    fn gravity(&self) -> f32 {
        -self.world.gravity.y
    }

    fn set_box(&mut self, id: BodyId, desc: &BoxDesc) {
        self.set_assembly(&[MemberDesc {
            id,
            desc: *desc,
            massless: false,
        }]);
    }

    fn set_assembly(&mut self, members: &[MemberDesc]) {
        self.set_assembly(members);
    }

    fn set_joint(&mut self, id: JointId, desc: &JointDesc, wake: bool) {
        self.set_joint(id, desc, wake);
    }

    fn remove_joint(&mut self, id: JointId) -> bool {
        self.remove_joint(id)
    }

    fn set_passing(&mut self, pairs: BTreeSet<(BodyId, BodyId)>) {
        self.set_passing(pairs);
    }

    fn share_hulls(&mut self, hulls: Rc<Hulls>) {
        self.hulls = hulls;
    }

    fn set_groups(&mut self, masks: [u32; 32]) {
        if self.groups == masks {
            return;
        }
        self.groups = masks;
        let grouped = self
            .bodies
            .iter()
            .filter(|(_, entry)| entry.group.is_some());
        let grouped: Vec<BodyId> = grouped.map(|(id, _)| *id).collect();
        for id in grouped {
            self.regroup(id);
            self.wake(id);
        }
        self.regroup_limbs();
    }

    fn set_group(&mut self, id: BodyId, group: Option<u8>) {
        let Some(entry) = self.bodies.get_mut(&id) else {
            return;
        };
        if entry.group != group {
            entry.group = group;
            self.regroup(id);
            self.wake(id);
        }
    }

    fn set_belt(&mut self, id: BodyId, linear: [f32; 3], angular: [f32; 3]) {
        let belt = [vector(linear), vector(angular)];
        let moves = finite(linear) && finite(angular) && belt != [Vector::ZERO; 2];
        let before = if moves && self.bodies.contains_key(&id) {
            self.belts.insert(id, belt)
        } else {
            self.belts.remove(&id)
        };
        if before == moves.then_some(belt) {
            return;
        }
        // What rests on it is to notice.
        self.wake_touching(id);
        for handle in self.colliders_of(id) {
            if let Some(collider) = self.world.colliders.get_mut(handle) {
                let mut hooks = collider.active_hooks();
                hooks.set(
                    ActiveHooks::MODIFY_SOLVER_CONTACTS,
                    moves || needs_weighing(collider),
                );
                collider.set_active_hooks(hooks);
            }
        }
    }

    fn glide(&mut self, id: BodyId, from: CFrame, seconds: f32) {
        let Some(body) = self.body_of_mut(id).filter(|body| !body.is_dynamic()) else {
            return;
        };
        if !valid(&from) || seconds.is_nan() || seconds <= 0.0 {
            return;
        }
        let (to, from) = (*body.position(), pose(&from));
        let turn = to.rotation * from.rotation.inverse();
        body.set_body_type(RigidBodyType::KinematicVelocityBased, false);
        body.set_position(from, false);
        body.set_linvel((to.translation - from.translation) / seconds, true);
        body.set_angvel(turn.to_scaled_axis() / seconds, true);
        self.gliding.insert(id, to);
    }

    fn land(&mut self, id: BodyId) {
        let Some(to) = self.gliding.remove(&id) else {
            return;
        };
        if let Some(body) = self.body_of_mut(id) {
            body.set_linvel(Vector::ZERO, false);
            body.set_angvel(Vector::ZERO, false);
            body.set_body_type(RigidBodyType::Fixed, false);
            body.set_position(to, false);
        }
    }

    fn contacts(&self, wanted: &dyn Fn(BodyId) -> bool) -> Vec<Contact> {
        self.contacts(wanted)
    }

    fn add_force(
        &mut self,
        id: BodyId,
        force: [f32; 3],
        point: [f32; 3],
        torque: [f32; 3],
    ) -> bool {
        self.add_force(id, force, point, torque)
    }

    fn center_of_mass(&self, id: BodyId) -> Option<[f32; 3]> {
        Some(array(self.body_of(id)?.center_of_mass()))
    }

    fn turned_by(&self, id: BodyId, axis: [f32; 3]) -> [f32; 3] {
        self.body_of(id)
            .filter(|body| body.is_dynamic())
            .map_or([0.0; 3], |body| {
                array(body.mass_properties().effective_world_inv_inertia * vector(axis))
            })
    }

    fn set_capsule(&mut self, id: BodyId, desc: &CapsuleDesc) {
        self.set_capsule(id, desc);
    }

    fn set_limbs(&mut self, id: BodyId, limbs: &[LimbDesc]) {
        self.set_limbs(id, limbs);
    }

    fn set_collides(&mut self, id: BodyId, collides: bool) {
        self.set_collides(id, collides);
    }

    fn set_mass(&mut self, id: BodyId, mass: f32) {
        self.set_mass(id, mass);
    }

    fn set_riders(&mut self, riders: &[Rider]) {
        self.set_riders(riders);
    }

    fn set_meshes(&mut self, id: BodyId, meshes: Vec<MeshDesc>) {
        self.remove(id);
        self.set_piece(id, [0; 3], meshes);
    }

    fn piece_maker(&self) -> fn(Vec<MeshDesc>) -> MadePiece {
        made_piece
    }

    fn put_piece(&mut self, id: BodyId, piece: [i32; 3], made: MadePiece) {
        self.put_piece(id, piece, made);
    }

    fn remove(&mut self, id: BodyId) -> bool {
        self.remove(id)
    }

    fn contains(&self, id: BodyId) -> bool {
        self.bodies.contains_key(&id)
    }

    fn len(&self) -> usize {
        self.bodies.len()
    }

    fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.world.integration_parameters.dt = dt;
        // A body made anew has lost its joints.
        if std::mem::take(&mut self.bodies_changed) {
            self.renew_lost();
        }
        self.lighter.dedup();
        for handle in std::mem::take(&mut self.lighter) {
            self.weigh(handle);
        }
        self.apply_forces();
        self.lift_sunk();
        let bodies = &self.world.bodies;
        self.before.retain(|(index, generation), moving| {
            let body = bodies.get(RigidBodyHandle::from_raw_parts(*index, *generation));
            if let Some(body) = body {
                *moving = [body.linvel(), body.angvel()];
            }
            body.is_some()
        });
        let hooks = Weighted {
            by_collider: &self.by_collider,
            sunk: &self.sunk,
            passing: &self.passing,
            belts: &self.belts,
        };
        self.world.step_with_events(&hooks, &());
        self.settle_joints();
        self.bounce();
    }

    fn transform(&self, id: BodyId) -> Option<CFrame> {
        let entry = self.bodies.get(&id)?;
        let body = self.world.bodies.get(entry.body)?;
        Some(cframe(&(body.position() * entry.offset)))
    }

    fn set_transform(&mut self, id: BodyId, cframe: CFrame) -> bool {
        if !valid(&cframe) {
            return false;
        }
        let Some(offset) = self.bodies.get(&id).map(|entry| entry.offset) else {
            return false;
        };
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        let place = pose(&cframe) * offset.inverse();
        if body.is_kinematic() {
            // Moved over the step, so what it meets is pushed as by a moving body.
            body.set_next_kinematic_position(place);
        } else {
            body.set_position(place, true);
        }
        true
    }

    fn linear_velocity(&self, id: BodyId) -> Option<[f32; 3]> {
        let body = self.body_of(id)?;
        Some(array(body.linvel()))
    }

    fn set_linear_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool {
        if !finite(velocity) {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        body.set_linvel(vector(velocity), true);
        true
    }

    fn angular_velocity(&self, id: BodyId) -> Option<[f32; 3]> {
        let body = self.body_of(id)?;
        Some(array(body.angvel()))
    }

    fn set_angular_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool {
        if !finite(velocity) {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() || body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
            return false;
        }
        body.set_angvel(vector(velocity), true);
        true
    }

    fn motion(&self, id: BodyId) -> Option<Motion> {
        let body = self.body_of(id)?;
        Some(if body.is_dynamic() {
            Motion::Dynamic
        } else {
            Motion::Fixed
        })
    }

    fn mass(&self, id: BodyId) -> Option<f32> {
        let body = self.body_of(id)?;
        body.is_dynamic().then(|| body.mass())
    }

    fn set_gravity_scale(&mut self, id: BodyId, scale: f32) -> bool {
        if !scale.is_finite() {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        if body.gravity_scale() != scale {
            body.set_gravity_scale(scale, true);
        }
        true
    }

    fn set_push(&mut self, id: BodyId, force: [f32; 3], torque: [f32; 3], drag: f32) -> bool {
        self.set_push(id, force, torque, drag)
    }

    fn wake(&mut self, id: BodyId) {
        let handle = self.entry_of(id).map(|entry| entry.body);
        if let Some(body) = handle.and_then(|handle| self.world.bodies.get_mut(handle)) {
            body.wake_up(true);
        }
    }

    fn is_asleep(&self, id: BodyId) -> bool {
        self.bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get(entry.body))
            .is_some_and(|body| body.is_sleeping())
    }

    fn cast_ray(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        ignore: Option<BodyId>,
    ) -> Option<RayHit> {
        self.cast_ray(origin, direction, max_distance, ignore)
    }

    fn cast_ray_onto(
        &self,
        id: BodyId,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Option<RayHit> {
        self.cast_ray_onto(id, origin, direction, max_distance)
    }

    fn ground(&self, id: BodyId, max_distance: f32) -> Option<GroundHit> {
        self.ground(id, max_distance)
    }

    fn sweep(
        &self,
        id: BodyId,
        offset: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: &dyn Fn(BodyId) -> bool,
    ) -> Option<GroundHit> {
        self.sweep(id, offset, direction, max_distance, skip)
    }

    fn is_near(&self, id: BodyId, form: &Form, within: f32) -> bool {
        self.is_near(id, form, within)
    }

    fn meets(
        &self,
        id: BodyId,
        form: &Form,
        direction: [f32; 3],
        reach: f32,
        margin: f32,
    ) -> Option<RayHit> {
        self.meets(id, form, direction, reach, margin)
    }
}
