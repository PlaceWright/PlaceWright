//! Making bodies of parts, capsules and surfaces of triangles, and taking them away.

use super::ground::is_ground;
use super::triangles::shape_of;
use super::*;

/// Makes the colliders of one piece's surfaces, not yet in a world.
pub(super) fn made_piece(meshes: Vec<MeshDesc>) -> MadePiece {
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
            let shape = ColliderBuilder::new(shape_of(positions, mesh.triangles)?);
            // A body of pieces is fixed, so its mass is never used; given none,
            // its colliders' masses are not worked out from every triangle.
            let massless = MassProperties::new(Vector::ZERO, 0.0, Vector::ZERO);
            Some(
                with_surface(shape, &mesh.surface)
                    .mass_properties(massless)
                    .build(),
            )
        })
        .collect();
    MadePiece(colliders)
}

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
        let with_solid = members.iter().filter(|member| {
            let entry = self.bodies.get(&member.id);
            entry.is_some_and(|entry| entry.collider.is_some())
        });
        let solids = with_solid.count() + limbs.map(Vec::len).sum::<usize>();
        let borne = self.borne.get(&handle.into_raw_parts());
        let borne = borne.map_or(0, |borne| borne.parts.len());
        let without = members.iter().filter(|member| {
            let entry = self.bodies.get(&member.id);
            entry.is_some_and(|entry| entry.collider.is_none())
        });
        if !whole.is_some_and(|body| body.colliders().len() == solids)
            || (members.len() > 1 && without.count() != borne)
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
            reshaped |= entry.collider.is_none() && entry.offset != offset;
            entry.offset = offset;
            let turned = entry.made.map_or(Pose::IDENTITY, |(_, turned)| turned);
            let collider = entry.collider;
            if let Some(collider) = collider.and_then(|id| self.world.colliders.get_mut(id)) {
                collider.set_position_wrt_parent(offset * turned);
                reshaped = true;
            }
        }
        if let Some(body) = self.world.bodies.get_mut(handle) {
            body.set_position(origin, true);
        }
        if reshaped {
            self.weigh(handle);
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
        if first.desc.motion != Motion::Fixed {
            self.before
                .insert(handle.into_raw_parts(), [Vector::ZERO; 2]);
        }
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
            // Nothing ever meets a part that does not collide, and most of a large world's
            // leaves and grass are such, as is most of a car: the engine is given what it
            // weighs and where, and has no solid to look past at every step.
            let collider = if !desc.collides {
                let bulk = collider.mass_properties();
                if members.len() == 1 && desc.motion == Motion::Fixed {
                    let bulk = bulk.transform_by(collider.position());
                    if let Some(body) = self.world.bodies.get_mut(handle) {
                        body.set_additional_mass_properties(bulk, false);
                    }
                } else {
                    let borne = self.borne.entry(handle.into_raw_parts()).or_default();
                    borne.parts.insert(member.id, bulk.transform_by(&own));
                }
                None
            } else {
                Some(self.world.insert_collider(collider, Some(handle)))
            };
            self.enter(member.id, handle, offset, collider);
            if let Some(entry) = self.bodies.get_mut(&member.id) {
                entry.group = desc.group;
                entry.made = Some((*member, turned));
            }
        }
        let settled = first.desc.motion == Motion::Fixed || moving.iter().all(Option::is_none);
        if !settled || self.borne.contains_key(&handle.into_raw_parts()) {
            self.weigh(handle);
        }
        if settled {
            return;
        }
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return;
        };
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

    pub(super) fn put_piece(&mut self, id: BodyId, piece: [i32; 3], made: MadePiece) {
        let MadePiece(colliders) = made;
        // A body of one shape is replaced.
        if self
            .bodies
            .get(&id)
            .is_some_and(|entry| entry.collider.is_some() || entry.made.is_some())
        {
            self.remove(id);
        }
        // Removing the old colliders first wakes whatever rested on them.
        if let Some(old) = self
            .bodies
            .get_mut(&id)
            .and_then(|entry| entry.pieces.remove(&piece))
        {
            self.remove_piece(old);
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
        let body = self.world.insert_body(RigidBodyBuilder::fixed());
        let colliders = colliders
            .into_iter()
            .map(|collider| {
                let collider = self.world.insert_collider(collider, Some(body));
                self.by_collider.insert(collider.into_raw_parts(), id);
                if let Some(ground) = self.world.colliders.get(collider).filter(|c| is_ground(c)) {
                    self.grounds
                        .put(collider.into_raw_parts().0, ground.compute_aabb());
                }
                collider
            })
            .collect();
        let made = Piece { body, colliders };
        let entry = self.bodies.entry(id).or_insert_with(|| Entry {
            body: self.world.insert_body(RigidBodyBuilder::fixed()),
            offset: Pose::IDENTITY,
            push: None,
            collider: None,
            pieces: BTreeMap::new(),
            group: None,
            made: None,
        });
        entry.pieces.insert(piece, made);
    }

    fn remove_piece(&mut self, piece: Piece) {
        for collider in piece.colliders {
            self.grounds.remove(collider.into_raw_parts().0);
            self.by_collider.remove(&collider.into_raw_parts());
            self.world.remove_collider(collider);
        }
        self.world.remove_body(piece.body);
    }

    pub(super) fn remove(&mut self, id: BodyId) -> bool {
        self.set_limbs(id, &[]);
        let Some(entry) = self.bodies.remove(&id) else {
            return false;
        };
        // Removing the colliders first wakes whatever rested on them.
        for piece in entry.pieces.into_values() {
            self.remove_piece(piece);
        }
        if let Some(collider) = entry.collider {
            self.by_collider.remove(&collider.into_raw_parts());
            self.world.remove_collider(collider);
        }
        self.pushed.remove(&id);
        self.belts.remove(&id);
        self.gliding.remove(&id);
        self.bodies_changed = true;
        let key = entry.body.into_raw_parts();
        let borne = self.borne.get_mut(&key);
        let lighter = borne.is_some_and(|borne| borne.parts.remove(&id).is_some());
        let bears = self
            .borne
            .get(&key)
            .is_some_and(|borne| !borne.parts.is_empty());
        // The body stays for as long as another part is welded into it.
        let empty = self
            .world
            .bodies
            .get(entry.body)
            .is_some_and(|body| body.colliders().is_empty());
        if empty && !bears {
            self.world.remove_body(entry.body);
            self.borne.remove(&key);
        } else if lighter {
            // At the next step, so that taking away many weighs it once.
            self.lighter.push(entry.body);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body of many pieces, as a large terrain is, has no mass to work out from every
    /// triangle: its colliders carry none.
    #[test]
    fn the_pieces_of_a_body_carry_no_mass_and_stand_alone() {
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
        let colliders: Vec<_> = (entry.pieces.values())
            .flat_map(|piece| &piece.colliders)
            .collect();
        assert_eq!(colliders.len(), 4);
        // Nor is any gone over again as another is added.
        for piece in entry.pieces.values() {
            assert_eq!(world.world.bodies[piece.body].colliders().len(), 1);
        }
        assert!(world.world.bodies[entry.body].colliders().is_empty());
        for handle in colliders {
            let collider = &world.world.colliders[*handle];
            assert_eq!(collider.mass(), 0.0);
        }
    }

    /// A part that does not collide weighs what it would and is no solid to the engine.
    #[test]
    fn a_part_that_does_not_collide_is_mass_and_no_more() {
        let part = |at: f32, collides: bool| MemberDesc {
            id: BodyId::Free(at as u64),
            desc: BoxDesc {
                cframe: CFrame::from_position([at, 10.0, 0.0]),
                size: [2.0, 1.0, 3.0],
                shape: placewright_core::part::PartShape::Block,
                motion: Motion::Dynamic,
                collides,
                surface: Surface::PLASTIC,
                hulls: None,
                bulk: None,
                group: None,
            },
            massless: false,
        };
        let made = |collides: bool| {
            let mut world = RapierWorld::new();
            world.set_assembly(&[part(1.0, true), part(4.0, collides), part(8.0, collides)]);
            world
        };
        let look = |world: &RapierWorld| {
            let body = world.body_of(BodyId::Free(1)).unwrap();
            let turn = body.mass_properties().effective_world_inv_inertia;
            let turn = turn * Vector::new(1.0, 2.0, 3.0);
            let solids = body.colliders().len();
            (
                solids,
                [Vector::splat(body.mass()), body.center_of_mass(), turn],
            )
        };
        let near = |one: [Vector; 3], two: [Vector; 3]| {
            for (one, two) in one.into_iter().zip(two) {
                assert!((one - two).length() < 1e-3, "{one} {two}");
            }
        };
        let (all, solid) = look(&made(true));
        let mut world = made(false);
        let (one, open) = look(&world);
        assert_eq!((all, one), (3, 1));
        near(solid, open);

        // Moved within the body.
        let mut other = made(true);
        for (world, collides) in [(&mut other, true), (&mut world, false)] {
            let far = MemberDesc {
                id: BodyId::Free(8),
                ..part(12.0, collides)
            };
            world.set_assembly(&[part(1.0, true), part(4.0, collides), far]);
        }
        near(look(&other).1, look(&world).1);

        // Taken away, all but one that does not collide: the body stays until it goes.
        for id in [1, 8] {
            assert!(world.remove(BodyId::Free(id)));
            assert!(other.remove(BodyId::Free(id)));
        }
        world.step(1.0 / 240.0);
        other.step(1.0 / 240.0);
        let left = |world: &RapierWorld| world.body_of(BodyId::Free(4)).unwrap().mass();
        assert!((left(&world) - left(&other)).abs() < 1e-3);
        assert!(world.remove(BodyId::Free(4)));
        assert!(world.borne.is_empty() && world.world.bodies.len() == 1);
    }

    #[test]
    fn a_ray_onto_ground_meets_it_as_it_now_is_and_nothing_else() {
        let mut world = RapierWorld::new();
        let square = |height: f32| MeshDesc {
            positions: vec![
                [0.0, height, 0.0],
                [0.0, height, 8.0],
                [8.0, height, 8.0],
                [8.0, height, 0.0],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            surface: Surface::PLASTIC,
        };
        let [low, high] = [1, 2].map(BodyId::Free);
        let down = |world: &RapierWorld, id| {
            let hit = world.cast_ray_onto(id, [2.0, 10.0, 3.0], [0.0, -4.0, 0.0], 20.0)?;
            assert_eq!((hit.body, hit.normal), (id, [0.0, 1.0, 0.0]));
            assert_eq!(hit.point, [2.0, 10.0 - hit.distance, 3.0]);
            Some(hit.distance)
        };
        world.set_piece(low, [0; 3], vec![square(1.0)]);
        world.set_piece(high, [0; 3], vec![square(4.0)]);
        world.set_box(
            BodyId::Free(3),
            &BoxDesc {
                cframe: CFrame::from_position([4.0, 6.0, 4.0]),
                size: [8.0, 1.0, 8.0],
                shape: placewright_core::part::PartShape::Block,
                motion: Motion::Fixed,
                collides: true,
                surface: Surface::PLASTIC,
                hulls: None,
                bulk: None,
                group: None,
            },
        );
        assert_eq!(down(&world, low), Some(9.0));
        assert_eq!(down(&world, high), Some(6.0));
        assert_eq!(down(&world, BodyId::Free(3)), None);
        // One built again is met where it now is, and one that is gone is not.
        world.set_piece(low, [0; 3], vec![square(2.0)]);
        assert_eq!(down(&world, low), Some(8.0));
        world.remove(low);
        assert_eq!(down(&world, low), None);
        assert_eq!(down(&world, high), Some(6.0));
    }
}
