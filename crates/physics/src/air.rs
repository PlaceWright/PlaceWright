//! How air slows, lifts and blows on parts, where `Workspace.FluidForces` turns it on.
//! The law is our own: see `.claude/docs/design/physics.md`.

use std::collections::BTreeMap;

use placewright_core::sensor::FluidForce;
use placewright_core::value::vector::{add, cross, dot, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::workspace::wind;
use placewright_core::{DataModel, InstanceId};
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::shape::{SharedShape, TypedShape};

use crate::sync::Physics;
use crate::world::{BodyId, Motion, PhysicsWorld};

/// `Enum.FluidForces.Experimental`.
const FORCES_ON: u32 = 1;

/// `Workspace.AirDensity` of a new place, in mass a cubic stud.
const DENSITY: f32 = 0.0012;

/// How far up the air thins to a share of 1/e, in studs: to 5% at 100,000.
const THINS_OVER: f32 = 33_381.0;

/// The push of the air that a part comes to rest in, as a share of its weight.
const HELD_SHARE: f32 = 0.05;

/// How many sides stand for a cylinder.
const SIDES: u32 = 16;

/// How long, in studs, the largest eddy of turbulent air is, and how long one lasts, in
/// seconds. Each next one is [`FINER`] times as small and as short.
const EDDY: (f32, f64) = (60.0, 4.0);
const FINER: f32 = 2.6;

/// How strong each eddy is, the largest first. They add up to 1.
const EDDIES: [f32; 3] = [0.55, 0.3, 0.15];

/// A flat piece of a part's outside, in the frame of the part.
#[derive(Clone, Copy, Debug)]
struct Face {
    middle: [f32; 3],
    out: [f32; 3],
    area: f32,
}

/// What of a part the air meets.
#[derive(Clone, Debug)]
enum Outside {
    /// A ball of this radius.
    Round(f32),
    Faces(Vec<Face>),
}

/// The air of a place.
#[derive(Default)]
pub(crate) struct Air {
    on: bool,
    density: f32,
    wind: [f32; 3],
    turbulence: f32,
    /// How long it has blown.
    time: f64,
    /// The outside of each part it blows on, by the shape it was read from.
    parts: BTreeMap<InstanceId, (SharedShape, Outside)>,
    /// Whether a sensor wants to know what it pushes with.
    asked: bool,
    /// How it pushed each assembly in the last part of a step, by its root part.
    felt: BTreeMap<InstanceId, FluidForce>,
}

impl std::fmt::Debug for Air {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Air")
            .field("on", &self.on)
            .field("parts", &self.parts.len())
            .finish_non_exhaustive()
    }
}

/// What `Workspace` says of the air: its density, the wind and how it gusts.
fn settings(model: &DataModel) -> (f32, [f32; 3], f32) {
    let Some(workspace) = model.service("Workspace") else {
        return (DENSITY, [0.0; 3], 0.0);
    };
    let read = model.read(workspace);
    (
        read.number("AirDensity", DENSITY).max(0.0),
        wind(model),
        read.number("AirTurbulenceIntensity", 0.0).clamp(0.0, 1.0),
    )
}

impl Air {
    /// The air of the place as `Workspace` has it now, whether it pushes on parts or not.
    pub(crate) fn of_place(&self, model: &DataModel) -> Air {
        let (density, wind, turbulence) = settings(model);
        Air {
            density,
            wind,
            turbulence,
            time: self.time,
            ..Air::default()
        }
    }

    /// How it pushed the assembly of that root part last.
    pub(crate) fn felt_by(&self, root: InstanceId) -> FluidForce {
        self.felt.get(&root).copied().unwrap_or_default()
    }

    /// The push of the air on the outside of a body and how it turns it about `at`, and
    /// how strongly it holds the body back. The body moves by `moves`: the speed of its
    /// `middle`, and its spin.
    fn push(
        &self,
        outside: &Outside,
        at: &CFrame,
        middle: [f32; 3],
        [linear, angular]: [[f32; 3]; 2],
    ) -> ([f32; 3], [f32; 3], f32) {
        let density = self.density_at(at.position[1]);
        let wind = self.blows(at.position);
        // The air as a point of the body meets it.
        let meets = |point: [f32; 3]| {
            let moves = add(linear, cross(angular, sub(point, middle)));
            sub(wind, moves)
        };
        let (mut force, mut torque, mut hold) = ([0.0; 3], [0.0; 3], 0.0);
        match outside {
            Outside::Round(radius) => {
                let air = meets(at.position);
                // What the faces of a ball add up to.
                let across = std::f32::consts::PI * radius * radius * 2.0 / 3.0;
                hold = density / 2.0 * across * length(air);
                force = scale(air, hold);
            }
            Outside::Faces(faces) => {
                for face in faces {
                    let point = at.point_to_world(face.middle);
                    let out = at.vector_to_world(face.out);
                    let air = meets(point);
                    let into = -dot(air, out);
                    if into <= 0.0 {
                        continue;
                    }
                    let each = density / 2.0 * face.area * length(air);
                    let push = scale(out, -each * into);
                    hold += each;
                    force = add(force, push);
                    torque = add(torque, cross(sub(point, at.position), push));
                }
            }
        }
        (force, torque, hold)
    }

    /// The air's velocity at a point.
    pub(crate) fn blows(&self, at: [f32; 3]) -> [f32; 3] {
        if self.turbulence <= 0.0 {
            return self.wind;
        }
        let steady = length(self.wind);
        let strength = if steady > 0.0 {
            steady * self.turbulence
        } else {
            exp(3.0 * self.turbulence) - 1.0
        };
        let gust = [0, 1, 2].map(|axis| {
            let (mut long, mut lasts) = EDDY;
            let mut sum = 0.0;
            for (n, share) in EDDIES.into_iter().enumerate() {
                // Each axis and eddy is read elsewhere in the same wave.
                let own = (axis * 5 + n * 3) as f32 * 0.37;
                let along = at[(axis + 1) % 3] / long + 0.7 * at[(axis + 2) % 3] / long;
                let turn = (self.time / lasts).fract() as f32;
                sum += share * wave(along + turn + own);
                long /= FINER;
                lasts /= f64::from(FINER);
            }
            sum * strength
        });
        add(self.wind, gust)
    }

    /// The density of the air at a height: as said at 0 and below, thinner above.
    pub(crate) fn density_at(&self, height: f32) -> f32 {
        self.density * exp(-height.max(0.0) / THINS_OVER)
    }
}

/// e to a power, by multiplication alone, so that it is the same number on every machine.
fn exp(power: f32) -> f32 {
    let mut result = (1.0 + power / 256.0).max(0.0);
    for _ in 0..8 {
        result *= result;
    }
    result
}

/// A wave from -1 to 1 that comes round once for each 1 of `turn`, by multiplication
/// alone too.
fn wave(turn: f32) -> f32 {
    let at = turn - turn.floor();
    if at < 0.5 {
        16.0 * at * (0.5 - at)
    } else {
        -16.0 * (at - 0.5) * (1.0 - at)
    }
}

fn outside(shape: &SharedShape, turned: Pose) -> Outside {
    if let TypedShape::Ball(ball) = shape.as_typed_shape() {
        return Outside::Round(ball.radius);
    }
    let mut faces = Vec::new();
    add_faces(shape, turned, &mut faces);
    Outside::Faces(faces)
}

fn add_faces(shape: &SharedShape, at: Pose, faces: &mut Vec<Face>) {
    let (corners, triangles) = match shape.as_typed_shape() {
        TypedShape::Cuboid(cuboid) => cuboid.to_trimesh(),
        TypedShape::Cylinder(cylinder) => cylinder.to_trimesh(SIDES),
        TypedShape::ConvexPolyhedron(hull) => hull.to_trimesh(),
        TypedShape::Compound(compound) => {
            for (own, piece) in compound.shapes() {
                add_faces(piece, at * *own, faces);
            }
            return;
        }
        _ => return,
    };
    for triangle in triangles {
        let [a, b, c] = triangle.map(|n| at * corners[n as usize]);
        let twice: Vector = (b - a).cross(c - a);
        let area = twice.length();
        if area > 0.0 {
            faces.push(Face {
                middle: ((a + b + c) / 3.0).to_array(),
                out: (twice / area).to_array(),
                area: area / 2.0,
            });
        }
    }
}

impl<W: PhysicsWorld> Physics<W> {
    /// Reads what `Workspace` says of the air, and which parts it blows on.
    pub(crate) fn read_air(&mut self, model: &DataModel) {
        let read = (model.service("Workspace")).map(|workspace| model.read(workspace));
        let on = read
            .as_ref()
            .is_some_and(|read| read.item("FluidForces", 0) == FORCES_ON);
        let was = std::mem::replace(&mut self.air.on, on);
        if !on {
            if was {
                self.air = Air::default();
            }
            return;
        }
        let now = settings(model);
        let air = &mut self.air;
        air.asked = model.instances_of("FluidForceSensor").next().is_some();
        let changed = !was || now != (air.density, air.wind, air.turbulence);
        (air.density, air.wind, air.turbulence) = now;
        let mut last = std::mem::take(&mut air.parts);
        for (id, tracked) in &self.tracked {
            if tracked.desc.motion != Motion::Dynamic
                || !model.read(*id).flag("EnableFluidForces", true)
            {
                continue;
            }
            let known = last.remove(id);
            let Some(solid) = self.solids.get(*id) else {
                continue;
            };
            let part = known
                .filter(|(shape, _)| std::sync::Arc::ptr_eq(&shape.0, &solid.shape.0))
                .unwrap_or_else(|| (solid.shape.clone(), outside(&solid.shape, solid.turned)));
            air.parts.insert(*id, part);
            if changed {
                self.world.wake((*id).into());
            }
        }
    }

    /// Pushes each part the air blows on for one of the parts a step is made of.
    ///
    /// A face pushes back at the air that comes at it: half the density, by the speed of
    /// the air, by the share of it that comes straight at the face. Nothing pulls on the
    /// faces turned away.
    pub(crate) fn blow(&mut self, dt: f32) {
        if !self.air.on {
            return;
        }
        self.air.time += f64::from(dt);
        self.air.felt.clear();
        for (id, (_, outside)) in &self.air.parts {
            let body = BodyId::Instance(*id);
            let world = &self.world;
            let (Some(at), Some(middle), Some(linear), Some(angular), Some(mass)) = (
                world.transform(body),
                world.center_of_mass(body),
                world.linear_velocity(body),
                world.angular_velocity(body),
                world.mass(body),
            ) else {
                continue;
            };
            let (force, torque, hold) = (self.air).push(outside, &at, middle, [linear, angular]);
            // Thick air could turn a light part back within one step. It may only stop it.
            let share = 1.0 / (1.0 + 3.0 * hold * dt / mass.max(1e-6));
            let (force, torque) = (scale(force, share), scale(torque, share));
            if length(force) > HELD_SHARE * mass * self.world.gravity() {
                self.world.wake(body);
            }
            if force.iter().chain(&torque).all(|n| n.is_finite()) {
                (self.world).add_force(body, force, at.position, torque);
                if self.air.asked {
                    let root = self.body_of(*id).unwrap_or(*id);
                    let felt = self.air.felt.entry(root).or_default();
                    let about = add(torque, cross(sub(at.position, middle), force));
                    felt.force = add(felt.force, force);
                    felt.torque = add(felt.torque, about);
                    felt.center = through(felt.force, felt.torque);
                }
            }
        }
    }
}

/// Where a push goes through that turns a body so, from the middle it turns about: the
/// nearest such point.
fn through(force: [f32; 3], torque: [f32; 3]) -> [f32; 3] {
    let strong = dot(force, force);
    if strong > 0.0 {
        scale(cross(force, torque), 1.0 / strong)
    } else {
        [0.0; 3]
    }
}

impl<W: PhysicsWorld> Physics<W> {
    /// How the air of the place would push one part that was at `at` and moved so, as
    /// `FluidForceSensor:EvaluateAsync` tells.
    pub fn fluid_force(
        &mut self,
        model: &DataModel,
        part: InstanceId,
        moves: [[f32; 3]; 2],
        at: &CFrame,
    ) -> FluidForce {
        let Some((_, middle)) = self.mass_of(model, part) else {
            return FluidForce::default();
        };
        let Some(solid) = self.solids.get(part) else {
            return FluidForce::default();
        };
        let middle = at.point_to_world(middle);
        let outside = outside(&solid.shape, solid.turned);
        let (force, torque, _) = self.air.of_place(model).push(&outside, at, middle, moves);
        let torque = add(torque, cross(sub(at.position, middle), force));
        FluidForce {
            force,
            torque,
            center: through(force, torque),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_air_thins_to_a_twentieth_at_a_hundred_thousand_studs() {
        let air = Air {
            density: 2.0,
            ..Air::default()
        };
        assert_eq!(air.density_at(-500.0), 2.0);
        assert!((air.density_at(100_000.0) - 0.1).abs() < 0.005);
        assert!(air.density_at(1e9) < 1e-6);
    }

    #[test]
    fn a_gust_grows_with_the_wind_and_stays_within_it() {
        let strongest = |wind: f32, turbulence| {
            let mut air = Air {
                wind: [wind, 0.0, 0.0],
                turbulence,
                ..Air::default()
            };
            let mut most = 0.0f32;
            for step in 0..600 {
                air.time = f64::from(step) / 60.0;
                let gust = sub(air.blows([3.0, 5.0, 7.0]), air.wind);
                most = gust.iter().fold(most, |most, n| most.max(n.abs()));
            }
            most
        };
        assert_eq!(strongest(20.0, 0.0), 0.0);
        let (some, more) = (strongest(20.0, 0.5), strongest(40.0, 0.5));
        assert!(some > 3.0 && some <= 10.0, "{some}");
        assert!((more - 2.0 * some).abs() < 0.01);
        let (low, high) = (strongest(0.0, 0.3), strongest(0.0, 0.9));
        assert!(low > 0.3 && high > 4.0 * low, "{low} {high}");
    }

    #[test]
    fn a_box_has_its_faces() {
        let shape = SharedShape::cuboid(1.0, 2.0, 3.0);
        let Outside::Faces(faces) = outside(&shape, Pose::IDENTITY) else {
            panic!("a box is not round");
        };
        let area: f32 = faces.iter().map(|face| face.area).sum();
        assert!((area - 88.0).abs() < 0.001);
        assert!(faces.iter().all(|face| dot(face.middle, face.out) > 0.0));
    }
}
