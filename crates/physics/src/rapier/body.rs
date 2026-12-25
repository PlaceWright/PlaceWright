//! Making bodies of parts, capsules and surfaces of triangles, and taking them away.

use super::*;

impl RapierWorld {
    /// Moves a body whose parts are the ones asked for and differ in where they are
    /// alone, in place of making it again. False if they differ in more.
    pub(super) fn move_assembly(&mut self, members: &[MemberDesc]) -> bool {
        let handle = members.first().and_then(|first| self.bodies.get(&first.id));
        let Some(handle) = handle.map(|first| first.body) else {
            return false;
        };
        let same = |(at, member): (usize, &MemberDesc)| {
            let Some(entry) = self.bodies.get(&member.id) else {
                return false;
            };
            let Some((mut made, _)) = entry.made else {
                return false;
            };
            made.desc.cframe = member.desc.cframe;
            entry.body == handle
                && made == *member
                && valid(&member.desc.cframe)
                && (at > 0 || entry.offset == Pose::IDENTITY)
        };
        let whole = self.world.bodies.get(handle);
        let limbs = members
            .iter()
            .filter_map(|member| self.limbs.get(&member.id));
        let solids = members.len() + limbs.map(Vec::len).sum::<usize>();
        if !whole.is_some_and(|body| body.colliders().len() == solids)
            || !members.iter().enumerate().all(same)
        {
            return false;
        }
        for member in members {
            self.wake_touching(member.id);
        }
        let origin = pose(&members[0].desc.cframe);
        let mut reshaped = false;
        for member in &members[1..] {
            let offset = origin.inverse() * pose(&member.desc.cframe);
            let Some(entry) = self.bodies.get_mut(&member.id) else {
                continue;
            };
            entry.offset = offset;
            let turned = entry.made.map_or(Pose::IDENTITY, |(_, turned)| turned);
            let collider = entry.collider;
            if let Some(collider) = collider.and_then(|id| self.world.colliders.get_mut(id)) {
                collider.set_position_wrt_parent(offset * turned);
                reshaped = true;
            }
        }
        let RapierWorld { world, .. } = self;
        if let Some(body) = world.bodies.get_mut(handle) {
            body.set_position(origin, true);
            if reshaped {
                body.recompute_mass_properties_from_colliders(&world.colliders);
            }
        }
        // A joint is held to frames on the body itself.
        if reshaped {
            let of_it = |id: BodyId| members.iter().any(|member| member.id == id);
            let joints = self.joints.iter();
            let held: Vec<JointId> = joints
                .filter(|(_, joint)| {
                    of_it(joint.desc.second) || joint.desc.first.is_some_and(of_it)
                })
                .map(|(id, _)| *id)
                .collect();
            for id in held {
                self.renew(id, false);
            }
        }
        true
    }

    pub(super) fn set_assembly(&mut self, members: &[MemberDesc]) {
        if self.move_assembly(members) {
            return;
        }
        // How each part that moved was moving, about its own centre.
        let moving: Vec<Option<[Vector; 2]>> = members
            .iter()
            .map(|member| {
                let entry = self.bodies.get(&member.id)?;
                let body = self.world.bodies.get(entry.body)?;
                body.is_dynamic().then(|| {
                    let at = body.position() * entry.offset.translation;
                    [body.velocity_at_point(at), body.angvel()]
                })
            })
            .collect();
        for member in members {
            self.remove(member.id);
        }
        let Some(first) = members.first().filter(|first| valid(&first.desc.cframe)) else {
            return;
        };
        let origin = pose(&first.desc.cframe);
        let body = match first.desc.motion {
            Motion::Fixed => RigidBodyBuilder::fixed(),
            Motion::Dynamic => RigidBodyBuilder::dynamic().angular_damping(TURN_DRAG),
        };
        let handle = self.world.insert_body(body.pose(origin));
        let mut masses = Vec::with_capacity(members.len());
        for member in members {
            let desc = &member.desc;
            if !valid(&desc.cframe) {
                masses.push(0.0);
                continue;
            }
            let hulls = desc.hulls.map(|id| (&*self.hulls, id));
            let (shape, turned) = solid(desc.shape, desc.size, hulls);
            let mut collider = with_surface(ColliderBuilder::new(shape), &desc.surface)
                .position(turned)
                .sensor(!desc.collides)
                .collision_groups(self.interaction(desc.group))
                .build();
            let offset = if member.id == first.id {
                Pose::IDENTITY
            } else {
                origin.inverse() * pose(&desc.cframe)
            };
            let density = collider.density();
            if let Some(bulk) = self.hulls.mass(desc, density) {
                collider.set_mass_properties(bulk);
            }
            // A cylinder's collider has a turn of its own.
            let own = *collider.position();
            collider.set_position(offset * own);
            if member.massless {
                collider.set_density(0.0);
            }
            masses.push(collider.mass());
            let collider = self.world.insert_collider(collider, Some(handle));
            self.enter(member.id, handle, offset, collider);
            if let Some(entry) = self.bodies.get_mut(&member.id) {
                entry.group = desc.group;
                entry.made = Some((*member, turned));
            }
        }
        if first.desc.motion == Motion::Fixed || moving.iter().all(Option::is_none) {
            return;
        }
        let RapierWorld { world, .. } = self;
        let Some(body) = world.bodies.get_mut(handle) else {
            return;
        };
        body.recompute_mass_properties_from_colliders(&world.colliders);
        if let [Some([linear, angular])] = moving[..] {
            body.set_linvel(linear, true);
            body.set_angvel(angular, true);
            return;
        }
        // The parts' momentum becomes the whole's. A part that did not move before
        // brings none.
        let total: f32 = masses.iter().sum();
        let centre = body.center_of_mass();
        let mut linear = Vector::ZERO;
        for (mass, moved) in masses.iter().zip(&moving) {
            linear += moved.map_or(Vector::ZERO, |[linear, _]| linear) * *mass;
        }
        linear /= total.max(f32::EPSILON);
        let mut turning = Vector::ZERO;
        let mut same = moving[0].map(|[_, angular]| angular);
        for ((member, mass), moved) in members.iter().zip(&masses).zip(&moving) {
            let [velocity, angular] = moved.unwrap_or([Vector::ZERO; 2]);
            if same.is_some_and(|same| (same - angular).length() > 1e-3) {
                same = None;
            }
            let lever = vector(member.desc.cframe.position) - centre;
            turning += lever.cross(velocity - linear) * *mass;
            // Its own turning, about its centre, as a box's.
            let r = pose(&member.desc.cframe).rotation;
            let [x, y, z] = member.desc.shape.extent(member.desc.size);
            let own = r.inverse() * angular;
            turning +=
                r * Vector::new(
                    own.x * (y * y + z * z),
                    own.y * (x * x + z * z),
                    own.z * (x * x + y * y),
                ) * (*mass / 12.0);
        }
        let inverse = body.mass_properties().effective_world_inv_inertia;
        body.set_linvel(linear, true);
        // Parts that already moved as one go on so.
        body.set_angvel(same.unwrap_or(inverse * turning), true);
    }

    pub(super) fn set_capsule(&mut self, id: BodyId, desc: &CapsuleDesc) {
        self.remove(id);
        if !finite(desc.position) {
            return;
        }
        let radius = if desc.radius.is_finite() {
            desc.radius.max(MIN_HALF_EXTENT)
        } else {
            MIN_HALF_EXTENT
        };
        let half_height = if desc.height.is_finite() {
            (desc.height * 0.5 - radius).max(0.0)
        } else {
            0.0
        };
        let collider = with_surface(
            ColliderBuilder::capsule_y(half_height, radius),
            &desc.surface,
        )
        // The capsule's own elasticity decides the bounce, whatever it lands on, and a
        // capsule without friction slides on anything.
        .restitution_combine_rule(CoefficientCombineRule::Min)
        .friction_combine_rule(CoefficientCombineRule::Min)
        .build();
        let body = match desc.motion {
            Motion::Dynamic => RigidBodyBuilder::dynamic()
                .locked_axes(LockedAxes::ROTATION_LOCKED)
                // A falling character moves far in one step; do not let it pass
                // through.
                .ccd_enabled(true),
            Motion::Fixed => RigidBodyBuilder::kinematic_position_based(),
        }
        .translation(vector(desc.position));
        self.insert(id, body, collider);
    }

    pub(super) fn set_piece(&mut self, id: BodyId, piece: [i32; 3], meshes: Vec<MeshDesc>) {
        let colliders: Vec<Collider> = meshes
            .into_iter()
            .filter_map(|mesh| {
                let count = mesh.positions.len();
                if mesh.triangles.is_empty()
                    || !mesh.positions.iter().all(|p| finite(*p))
                    || mesh
                        .triangles
                        .iter()
                        .flatten()
                        .any(|&corner| corner as usize >= count)
                {
                    return None;
                }
                let positions = mesh.positions.into_iter().map(vector).collect();
                let shape = ColliderBuilder::trimesh(positions, mesh.triangles).ok()?;
                // A body of pieces is fixed, so its mass is never used; given none,
                // its colliders' masses are not worked out again from every triangle
                // of every piece each time a piece is added.
                let massless = MassProperties::new(Vector::ZERO, 0.0, Vector::ZERO);
                Some(
                    with_surface(shape, &mesh.surface)
                        .mass_properties(massless)
                        .build(),
                )
            })
            .collect();
        // A body of one shape is replaced.
        if self
            .bodies
            .get(&id)
            .is_some_and(|entry| entry.collider.is_some())
        {
            self.remove(id);
        }
        // Removing the old colliders first wakes whatever rested on them.
        if let Some(old) = self
            .bodies
            .get_mut(&id)
            .and_then(|entry| entry.pieces.remove(&piece))
        {
            for collider in old {
                self.by_collider.remove(&collider.into_raw_parts());
                self.world.remove_collider(collider);
            }
        }
        if colliders.is_empty() {
            if self
                .bodies
                .get(&id)
                .is_some_and(|entry| entry.pieces.is_empty())
            {
                self.remove(id);
            }
            return;
        }
        let body = match self.bodies.get(&id) {
            Some(entry) => entry.body,
            None => {
                let body = self.world.insert_body(RigidBodyBuilder::fixed());
                self.bodies.insert(
                    id,
                    Entry {
                        body,
                        offset: Pose::IDENTITY,
                        push: None,
                        collider: None,
                        pieces: BTreeMap::new(),
                        group: None,
                        made: None,
                    },
                );
                body
            }
        };
        let handles: Vec<ColliderHandle> = colliders
            .into_iter()
            .map(|collider| {
                let collider = self.world.insert_collider(collider, Some(body));
                self.by_collider.insert(collider.into_raw_parts(), id);
                collider
            })
            .collect();
        if let Some(entry) = self.bodies.get_mut(&id) {
            entry.pieces.insert(piece, handles);
        }
    }

    pub(super) fn remove(&mut self, id: BodyId) -> bool {
        self.set_limbs(id, &[]);
        let Some(entry) = self.bodies.remove(&id) else {
            return false;
        };
        // Removing the colliders first wakes whatever rested on them.
        let pieces = entry.pieces.into_values().flatten();
        for collider in entry.collider.into_iter().chain(pieces) {
            self.by_collider.remove(&collider.into_raw_parts());
            self.world.remove_collider(collider);
        }
        self.pushed.remove(&id);
        self.belts.remove(&id);
        self.bodies_changed = true;
        // The body stays for as long as another part is welded into it.
        let empty = self
            .world
            .bodies
            .get(entry.body)
            .is_some_and(|body| body.colliders().is_empty());
        if empty {
            self.world.remove_body(entry.body);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body of many pieces, as a large terrain is, has no mass to work out again
    /// from every triangle each time a piece is added: its colliders carry none.
    #[test]
    fn the_pieces_of_a_body_carry_no_mass() {
        let mut world = RapierWorld::new();
        let id = BodyId::Free(1);
        for x in 0..4 {
            let at = x as f32 * 4.0;
            // A closed solid, which would have a mass.
            let solid = MeshDesc {
                positions: vec![
                    [at, 0.0, 0.0],
                    [at + 4.0, 0.0, 0.0],
                    [at, 0.0, 4.0],
                    [at, 4.0, 0.0],
                ],
                triangles: vec![[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]],
                surface: Surface::PLASTIC,
            };
            world.set_piece(id, [x, 0, 0], vec![solid]);
        }
        let entry = &world.bodies[&id];
        let colliders: Vec<_> = entry.pieces.values().flatten().collect();
        assert_eq!(colliders.len(), 4);
        for handle in colliders {
            let collider = &world.world.colliders[*handle];
            assert_eq!(collider.mass(), 0.0);
        }
    }
}
