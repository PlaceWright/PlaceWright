//! What air does to parts, where `Workspace.FluidForces` turns it on.

use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;

const DT: f64 = 1.0 / 60.0;
const BALL: u32 = 0;

struct World {
    model: DataModel,
    physics: Physics,
    workspace: InstanceId,
}

impl World {
    fn new(forces: bool) -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let forces = Value::enum_item("FluidForces", u32::from(forces));
        model
            .set_unchecked(workspace, "FluidForces", forces)
            .unwrap();
        World {
            model,
            physics: Physics::new(),
            workspace,
        }
    }

    fn part(&mut self, at: CFrame, size: [f32; 3]) -> InstanceId {
        let part = self.model.create("Part").unwrap();
        self.set(part, "CFrame", Value::CFrame(at));
        self.set(part, "Size", Value::Vector3(size));
        self.model.set_parent(part, Some(self.workspace)).unwrap();
        part
    }

    fn set(&mut self, id: InstanceId, name: &str, value: Value) {
        self.model.set(id, name, value).unwrap();
    }

    fn velocity(&self, part: InstanceId) -> [f32; 3] {
        let read = self.model.read(part);
        read.vector("AssemblyLinearVelocity").unwrap()
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / DT).round() as usize {
            self.physics.step(&mut self.model, DT);
        }
    }
}

fn high(x: f32) -> CFrame {
    CFrame::from_position([x, 4000.0, 0.0])
}

#[test]
fn a_falling_plate_reaches_a_steady_speed_and_one_without_fluid_forces_does_not() {
    let mut world = World::new(true);
    let flat = world.part(high(0.0), [20.0, 0.2, 20.0]);
    let free = world.part(high(60.0), [20.0, 0.2, 20.0]);
    world.set(free, "EnableFluidForces", Value::Bool(false));
    let ball = world.part(high(120.0), [4.0; 3]);
    world.set(ball, "Shape", Value::enum_item("PartType", BALL));
    world.run(5.0);
    // Half the density, the area and the square of the speed hold up the weight:
    // sqrt(0.7 * 0.2 * 196.2 / (0.0006 * 0.89)), the air a little thinner up there.
    let flat = -world.velocity(flat)[1];
    assert!((flat - 227.0).abs() < 8.0, "{flat}");
    let free = -world.velocity(free)[1];
    assert!((free - 981.0).abs() < 1.0, "{free}");
    let ball = -world.velocity(ball)[1];
    assert!(ball > flat && ball < free, "{ball}");
}

#[test]
fn wind_carries_a_part_only_where_fluid_forces_are_on() {
    for on in [true, false] {
        let mut world = World::new(on);
        let workspace = world.workspace;
        world.set(workspace, "Gravity", Value::Number(0.0));
        world.set(workspace, "GlobalWind", Value::Vector3([50.0, 0.0, 0.0]));
        let part = world.part(high(0.0), [4.0, 4.0, 4.0]);
        world.run(20.0);
        let [x, y, z] = world.velocity(part);
        assert_eq!(x > 5.0, on, "{x}");
        assert!(x < 50.0 && y.abs() < 0.1 && z.abs() < 0.1);
    }
}

#[test]
fn a_tilted_plate_glides() {
    let mut world = World::new(true);
    let mut at = high(0.0);
    // The front, down -Z, dips.
    at.rotation = [[1.0, 0.0, 0.0], [0.0, 0.94, 0.342], [0.0, -0.342, 0.94]];
    let plate = world.part(at, [20.0, 0.2, 20.0]);
    world.run(1.5);
    let velocity = world.velocity(plate);
    assert!(velocity[2] < -20.0, "{velocity:?}");
}

#[test]
fn thick_air_stops_a_light_part_and_never_throws_it_back() {
    let mut world = World::new(true);
    let workspace = world.workspace;
    world.set(workspace, "Gravity", Value::Number(0.0));
    world.set(workspace, "AirDensity", Value::Number(100.0));
    let part = world.part(high(0.0), [20.0, 0.2, 20.0]);
    world.set(
        part,
        "AssemblyLinearVelocity",
        Value::Vector3([0.0, 300.0, 0.0]),
    );
    world.run(DT);
    for _ in 0..60 {
        world.run(DT);
        let speed = world.velocity(part)[1];
        assert!((0.0..300.0).contains(&speed), "{speed}");
    }
}
