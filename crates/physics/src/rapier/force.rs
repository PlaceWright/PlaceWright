//! The pushes held on bodies and the forces of one step.

use super::*;

impl RapierWorld {
    /// Gives every body the pushes held on its parts and the forces of the next step.
    pub(super) fn apply_forces(&mut self) {
        for handle in std::mem::take(&mut self.was_forced) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                body.reset_forces(false);
                body.reset_torques(false);
                body.set_linear_damping(0.0);
                body.set_angular_damping(TURN_DRAG);
            }
        }
        let mut drags: BTreeMap<(u32, u32), f32> = BTreeMap::new();
        for id in &self.pushed {
            let Some(entry) = self.bodies.get(id) else {
                continue;
            };
            let (Some(push), Some(body)) = (entry.push, self.world.bodies.get(entry.body)) else {
                continue;
            };
            // The engine pushes through the centre of mass: the turn a force through
            // the part gives about it is added.
            let at = body.position() * entry.offset.translation;
            let torque = push.torque + (at - body.center_of_mass()).cross(push.force);
            let key = entry.body.into_raw_parts();
            let sum = self
                .forces
                .entry(key)
                .or_insert((entry.body, Vector::ZERO, Vector::ZERO));
            sum.1 += push.force;
            sum.2 += torque;
            // Each part slows its share of the body.
            let own = entry
                .collider
                .and_then(|collider| self.world.colliders.get(collider))
                .map_or(0.0, |collider| collider.mass());
            *drags.entry(key).or_insert(0.0) += push.drag * own / body.mass().max(f32::EPSILON);
        }
        for (key, (handle, force, torque)) in std::mem::take(&mut self.forces) {
            let Some(body) = self.world.bodies.get_mut(handle) else {
                continue;
            };
            body.add_force(force, false);
            if !body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
                body.add_torque(torque, false);
            }
            // The engine takes damping out each step without overshooting, however
            // large.
            if let Some(drag) = drags.get(&key) {
                body.set_linear_damping(*drag);
                body.set_angular_damping(*drag + TURN_DRAG);
            }
            self.was_forced.push(handle);
        }
        let dt = self.world.integration_parameters.dt;
        for (handle, force, torque) in chains::pulls(
            &self.world.bodies,
            self.held_joints(),
            self.world.gravity,
            dt,
        ) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                body.add_force(force, false);
                if !body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
                    body.add_torque(torque, false);
                }
                self.was_forced.push(handle);
            }
        }
    }

    pub(super) fn add_force(
        &mut self,
        id: BodyId,
        force: [f32; 3],
        point: [f32; 3],
        torque: [f32; 3],
    ) -> bool {
        if !finite(force) || !finite(point) || !finite(torque) {
            return false;
        }
        let Some(handle) = self.bodies.get(&id).map(|entry| entry.body) else {
            return false;
        };
        let Some(body) = self
            .world
            .bodies
            .get(handle)
            .filter(|body| body.is_dynamic())
        else {
            return false;
        };
        let force = vector(force);
        let torque = vector(torque) + (vector(point) - body.center_of_mass()).cross(force);
        let sum = self.forces.entry(handle.into_raw_parts()).or_insert((
            handle,
            Vector::ZERO,
            Vector::ZERO,
        ));
        sum.1 += force;
        sum.2 += torque;
        true
    }

    pub(super) fn set_push(
        &mut self,
        id: BodyId,
        force: [f32; 3],
        torque: [f32; 3],
        drag: f32,
    ) -> bool {
        if !finite(force) || !finite(torque) || !drag.is_finite() {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        let push = Push {
            force: vector(force),
            torque: vector(torque),
            drag: drag.max(0.0),
        };
        let none = push.force == Vector::ZERO && push.torque == Vector::ZERO && push.drag == 0.0;
        if none {
            self.pushed.remove(&id);
        } else {
            self.pushed.insert(id);
        }
        if let Some(entry) = self.bodies.get_mut(&id) {
            entry.push = (!none).then_some(push);
        }
        true
    }
}
