//! The joints between bodies, and the pairs of parts that pass through each other.

use super::*;

/// The damping of a motor that is to reach its speed at once, if its force allows.
const DRIVEN_DAMPING: f32 = 1.0e12;

impl RapierWorld {
    /// The engine's own joint for a description, if its bodies are there, are two, and
    /// one of them moves.
    pub(super) fn joined(&self, desc: &JointDesc) -> Option<([RigidBodyHandle; 2], GenericJoint)> {
        let second = self.bodies.get(&desc.second)?;
        let (first, offset) = match desc.first {
            Some(first) => {
                let first = self.bodies.get(&first)?;
                (first.body, first.offset)
            }
            None => (self.ground, Pose::IDENTITY),
        };
        let moves = |handle: RigidBodyHandle| {
            self.world
                .bodies
                .get(handle)
                .is_some_and(|body| body.is_dynamic())
        };
        if first == second.body || !(moves(first) || moves(second.body)) {
            return None;
        }
        if !valid(&desc.first_frame) || !valid(&desc.second_frame) {
            return None;
        }
        let mut joint = GenericJoint {
            local_frame1: offset * pose(&desc.first_frame),
            local_frame2: second.offset * pose(&desc.second_frame),
            ..GenericJoint::default()
        };
        for (at, axis) in desc.linear.iter().chain(&desc.angular).enumerate() {
            let bit = JointAxesMask::from_bits_truncate(1 << at);
            let limit = |joint: &mut GenericJoint, min: f32, max: f32| {
                joint.limit_axes |= bit;
                joint.limits[at] = JointLimits::from([min.max(-f32::MAX), max.min(f32::MAX)]);
            };
            match *axis {
                JointAxis::Free => {}
                JointAxis::Locked => joint.locked_axes |= bit,
                JointAxis::Limited { min, max } => limit(&mut joint, min, max),
                JointAxis::Driven {
                    velocity,
                    max_force,
                    limits,
                } => {
                    joint.motor_axes |= bit;
                    joint.motors[at] = JointMotor {
                        target_vel: velocity,
                        damping: DRIVEN_DAMPING,
                        max_force: max_force.clamp(0.0, f32::MAX),
                        model: MotorModel::ForceBased,
                        ..JointMotor::default()
                    };
                    if let Some([min, max]) = limits {
                        limit(&mut joint, min, max);
                    }
                }
                JointAxis::Sprung {
                    frequency,
                    ratio,
                    max_force,
                } => {
                    joint.motor_axes |= bit;
                    joint.motors[at] = JointMotor {
                        stiffness: frequency * frequency,
                        damping: 2.0 * ratio * frequency,
                        max_force: max_force.clamp(0.0, f32::MAX),
                        model: MotorModel::AccelerationBased,
                        ..JointMotor::default()
                    };
                }
            }
        }
        if (joint.locked_axes | joint.motor_axes).is_empty()
            && joint.limit_axes == JointAxesMask::LIN_X
        {
            joint.limits[0].max += chains::BEYOND;
        }
        Some(([first, second.body], joint))
    }

    /// Makes, changes or drops the engine's joint to match what was asked for.
    pub(super) fn renew(&mut self, id: JointId, wake: bool) {
        let Some(asked) = self.joints.get(&id) else {
            return;
        };
        let wanted = self.joined(&asked.desc);
        let made = asked.made.as_ref().map(|made| (made.handle, made.bodies));
        let joints = &mut self.world.impulse_joints;
        let made = match (wanted, made) {
            (Some((bodies, mut joint)), Some((handle, old))) if bodies == old => {
                if let Some(held) = joints.get_mut(handle, wake) {
                    // What each axis pushed with last is where the next step starts from.
                    for at in 0..joint.motors.len() {
                        joint.motors[at].impulse = held.data.motors[at].impulse;
                        joint.limits[at].impulse = held.data.limits[at].impulse;
                    }
                    held.data = joint;
                    return;
                }
                Some((bodies, joint))
            }
            (wanted, Some((handle, _))) => {
                joints.remove(handle, true);
                wanted
            }
            (wanted, None) => wanted,
        };
        let made = made.map(|(bodies, joint)| Made {
            handle: self.world.insert_impulse_joint(bodies[0], bodies[1], joint),
            bodies,
        });
        if let Some(asked) = self.joints.get_mut(&id) {
            asked.made = made;
        }
    }

    /// Makes again the joints whose bodies were made anew.
    pub(super) fn renew_lost(&mut self) {
        let lost: Vec<JointId> = self
            .joints
            .iter()
            .filter(|(_, joint)| match &joint.made {
                None => true,
                Some(made) => {
                    self.world.impulse_joints.get(made.handle).is_none()
                        || self.bodies.get(&joint.desc.second).map(|entry| entry.body)
                            != Some(made.bodies[1])
                        || joint.desc.first.is_some_and(|first| {
                            self.bodies.get(&first).map(|entry| entry.body) != Some(made.bodies[0])
                        })
                }
            })
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.renew(id, true);
        }
    }

    /// Every joint the engine has, with its bodies.
    pub(super) fn held_joints(
        &self,
    ) -> impl Iterator<Item = ([RigidBodyHandle; 2], &GenericJoint)> {
        self.joints.values().filter_map(|joint| {
            let made = joint.made.as_ref()?;
            let held = self.world.impulse_joints.get(made.handle)?;
            Some((made.bodies, &held.data))
        })
    }

    /// Takes out of the bodies' motion what would part the ends of their joints.
    pub(super) fn settle_joints(&mut self) {
        for (handle, push, turn) in chains::mend(&self.world.bodies, self.held_joints()) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                let mass = body.mass_properties();
                let shift = push * mass.local_mprops.inv_mass;
                let turn = mass.effective_world_inv_inertia * turn;
                let centre = body.center_of_mass();
                let mut at = *body.position();
                let rotation = Rotation::from_scaled_axis(turn);
                at.translation = centre + shift + rotation * (at.translation - centre);
                at.rotation = (rotation * at.rotation).normalize();
                body.set_position(at, false);
            }
        }
        for (handle, push, turn) in chains::settle(&self.world.bodies, self.held_joints()) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                body.apply_impulse(push, false);
                if !body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
                    body.apply_torque_impulse(turn, false);
                }
            }
        }
    }

    pub(super) fn set_joint(&mut self, id: JointId, desc: &JointDesc, wake: bool) {
        match self.joints.get_mut(&id) {
            Some(joint) if joint.desc == *desc => {
                if wake {
                    self.wake(desc.second);
                    if let Some(first) = desc.first {
                        self.wake(first);
                    }
                }
                return;
            }
            Some(joint) => joint.desc = *desc,
            None => {
                self.joints.insert(
                    id,
                    Joint {
                        desc: *desc,
                        made: None,
                    },
                );
            }
        }
        self.renew(id, wake);
    }

    pub(super) fn remove_joint(&mut self, id: JointId) -> bool {
        let Some(joint) = self.joints.remove(&id) else {
            return false;
        };
        if let Some(made) = joint.made {
            self.world.impulse_joints.remove(made.handle, true);
        }
        true
    }

    pub(super) fn set_passing(&mut self, pairs: BTreeSet<(BodyId, BodyId)>) {
        let both: BTreeSet<(BodyId, BodyId)> = pairs
            .into_iter()
            .flat_map(|(one, two)| [(one, two), (two, one)])
            .collect();
        if both == self.passing {
            return;
        }
        let old = std::mem::replace(&mut self.passing, both);
        let changed: BTreeSet<BodyId> = old
            .symmetric_difference(&self.passing)
            .map(|(one, _)| *one)
            .collect();
        self.passers = self.passing.iter().map(|(one, _)| *one).collect();
        for id in changed {
            if let Some(collider) = self.bodies.get(&id).and_then(|entry| entry.collider) {
                self.hook_passing(id, collider);
            }
            let limbs = self.carried.get(&id).and_then(|on| self.limbs.get(on));
            let limb = limbs.and_then(|limbs| limbs.iter().find(|limb| limb.desc.id == id));
            if let Some(collider) = limb.map(|limb| limb.collider) {
                self.hook_passing(id, collider);
            }
            self.wake(id);
        }
    }
}
