//! What each kind of sensor finds: `ControllerPartSensor`, `BuoyancySensor`,
//! `AtmosphereSensor` and `FluidForceSensor`.

use std::collections::BTreeSet;

use placewright_core::sensor::Sensed;
use placewright_core::value::vector::{dot, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::world::{Filter, PartHit, Probe, Sending};
use placewright_core::{DataModel, InstanceId};
use placewright_terrain::VOXEL_STUDS;

use crate::ladder::{climbable, Rung};
use crate::sync::Physics;
use crate::world::PhysicsWorld;

/// The steepest floor a sensor finds where no `Humanoid` says otherwise, in degrees.
const STEEPEST: f32 = 89.0;

/// The flattest floor, as the upward part of its normal, that may be the edge of a ledge
/// and so must also lie under the middle of the part.
const EDGE_NORMAL: f32 = 0.95;

/// How far over the underside of the part a floor may be, in studs.
const SUNK: f32 = 0.25;

const DOWN: [f32; 3] = [0.0, -1.0, 0.0];

impl<W: PhysicsWorld> Physics<W> {
    /// What a sensor finds now, whatever its `UpdateType`; `None` for what is no sensor.
    /// One in no part of `Workspace` finds nothing.
    pub fn sense(&mut self, model: &DataModel, sensor: InstanceId) -> Option<Sensed> {
        self.look(model, None);
        let class = model.class_name(sensor).ok()?;
        let part = model.parent(sensor).ok().flatten();
        let part = part.filter(|part| self.solids.part(*part).is_some());
        Some(match &*class {
            "ControllerPartSensor" => part
                .and_then(|part| self.sense_part(model, sensor, part))
                .unwrap_or(Sensed::NOTHING),
            "BuoyancySensor" => {
                part.and_then(|part| self.sense_water(part))
                    .unwrap_or(Sensed::Water {
                        full: false,
                        touching: false,
                    })
            }
            "AtmosphereSensor" => match part {
                Some(part) => self.sense_air(model, part),
                None => Sensed::Air {
                    density: 0.0,
                    wind: [0.0; 3],
                },
            },
            "FluidForceSensor" => {
                let root = part.and_then(|part| self.body_of(part));
                Sensed::Fluid(root.map(|root| self.air.felt_by(root)).unwrap_or_default())
            }
            _ => return None,
        })
    }

    fn sense_part(
        &mut self,
        model: &DataModel,
        sensor: InstanceId,
        part: InstanceId,
    ) -> Option<Sensed> {
        // It sees neither its own assembly nor the rest of its character.
        let holder = model.parent(part).ok().flatten().filter(|holder| {
            matches!(
                model.find_first_child_of_class(*holder, "Humanoid"),
                Ok(Some(_))
            )
        });
        let own = self.assembly(model, part).map(|own| own.members);
        let own: BTreeSet<InstanceId> = own.unwrap_or_default().into_iter().collect();
        let skip = |id: InstanceId| {
            own.contains(&id)
                || holder.is_some_and(|holder| model.is_descendant_of(id, holder) == Ok(true))
        };
        let read = model.read(part);
        let group = read.text("CollisionGroup");
        let filter = Filter {
            world: None,
            skip: &skip,
            group: group.as_deref(),
            by_can_collide: true,
            ignore_water: true,
        };
        let at = read.cframe("CFrame")?;
        let size = read.finite_vector("Size")?;
        let read = model.read(sensor);
        let reach = read.number("SearchDistance", 0.0).max(0.0);
        // The ladder modes are the odd ones: `Ladder` and `ClassicLadder`.
        let hit = if read.item("SensorMode", 0) % 2 == 1 {
            let offset = read.number("LadderSearchOffset", 5.0).max(0.0);
            let height = read.number("LadderSearchHeight", 6.0).max(0.0);
            let span = [-offset, height - offset];
            self.ladder_before(model, &at, size, reach, span, &filter)
        } else {
            let person = holder
                .and_then(|holder| model.find_first_child_of_class(holder, "Humanoid").ok()?);
            let steepest = person.map_or(STEEPEST, |person| {
                model.read(person).number("MaxSlopeAngle", STEEPEST)
            });
            self.floor_below(&at, size, reach, steepest, &filter)
        }?;
        let material = hit
            .material
            .unwrap_or_else(|| model.read(hit.part).item("Material", 256));
        Some(Sensed::Part {
            part: Some(hit.part),
            frame: CFrame::from_position(hit.point),
            normal: hit.normal,
            material,
        })
    }

    /// The floor within `reach` of the underside of a part, straight down in the world: a
    /// ball as wide as the part is sent down from its middle, as a character's capsule is.
    fn floor_below(
        &self,
        at: &CFrame,
        size: [f32; 3],
        reach: f32,
        steepest: f32,
        filter: &Filter,
    ) -> Option<PartHit> {
        let half = size[1] / 2.0;
        let radius = (size[0] / 2.0).max(0.05);
        let [x, y, z] = at.position;
        let far = half + reach;
        let sending = Sending {
            direction: scale(DOWN, far),
            ..Sending::default()
        };
        let start = CFrame::from_position([x, y + radius, z]);
        let ball = self.cast_shape(Probe::Ball(radius), &start, &sending, filter);
        // What it met beside the part and not under it is a wall.
        let ball = ball.filter(|hit| hit.point[1] <= y - half + SUNK);
        let ray = |far: f32| self.cast(at.position, scale(DOWN, far), filter);
        let Some(mut hit) = ball else {
            return ray(far).filter(|hit| stands(hit, steepest));
        };
        if hit.normal[1] < EDGE_NORMAL {
            let under = ray(far + radius * 3.0)?;
            if dot(under.normal, hit.normal) > 0.98 {
                // A slope, whose height is that under the middle.
                hit = under;
            } else {
                // The edge of a step, which is level.
                hit.normal = [0.0, 1.0, 0.0];
            }
        }
        stands(&hit, steepest).then_some(hit)
    }

    /// The truss or ladder before a part, the way it looks.
    fn ladder_before(
        &self,
        model: &DataModel,
        at: &CFrame,
        size: [f32; 3],
        reach: f32,
        [low, high]: [f32; 2],
        filter: &Filter,
    ) -> Option<PartHit> {
        let ahead = scale(at.look_vector(), size[2] / 2.0 + reach);
        // The ground ahead is no rung.
        let floor = self.cast(at.position, scale(DOWN, (-low).max(0.0)), filter);
        let low = floor.map_or(low, |floor| low.max(-floor.distance + 0.01));
        let found = climbable([low, high], |height| {
            let hit = self.cast(at.point_to_world([0.0, height, 0.0]), ahead, filter)?;
            (hit.normal[1].abs() < 0.7).then(|| Rung {
                distance: hit.distance,
                alone: model.is_a(hit.part, "TrussPart") == Ok(true),
                what: hit,
            })
        });
        found.map(|rung| rung.what)
    }

    fn sense_water(&self, part: InstanceId) -> Option<Sensed> {
        let water = self.terrain_water()?;
        let desc = &self.solids.part(part)?.desc;
        let (at, size) = (desc.cframe, desc.size);
        let half = [0, 1, 2].map(|i| {
            (0..3)
                .map(|j| at.rotation[i][j].abs() * size[j] / 2.0)
                .sum::<f32>()
        });
        let [x, y, z] = at.position;
        let (low, high) = (y - half[1], y + half[1]);
        let (mut full, mut touching) = (true, false);
        for across in [-1.0, 0.0, 1.0] {
            for along in [-1.0, 0.0, 1.0] {
                let wet = water.wet_fraction(x + across * half[0], z + along * half[2], low, high);
                touching |= wet > 0.0;
                full &= wet > 0.999;
            }
        }
        let above = || {
            water
                .surface_over([x, high, z])
                .map_or(0.0, |top| top - high)
        };
        Some(Sensed::Water {
            full: full && above() >= VOXEL_STUDS,
            touching,
        })
    }

    fn sense_air(&mut self, model: &DataModel, part: InstanceId) -> Sensed {
        let read = model.read(part);
        let at = read.finite_vector("Position").unwrap_or_default();
        let moves = self.velocity_at(model, part, at);
        let air = self.air.of_place(model);
        Sensed::Air {
            density: air.density_at(at[1]),
            wind: sub(air.blows(at), moves),
        }
    }
}

/// Whether a floor is no steeper than that.
fn stands(hit: &PartHit, steepest: f32) -> bool {
    hit.normal[1] >= steepest.clamp(0.0, 89.0).to_radians().cos() - 1e-4
}
