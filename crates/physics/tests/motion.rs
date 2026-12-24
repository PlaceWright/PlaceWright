//! How loose parts lose speed and come off what they strike, one rule at a time. The
//! numbers are Studio's, read from the record that `studio_record.rs` plays.

use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;

/// One scheduler step.
const DT: f64 = 1.0 / 60.0;

const BALL: u32 = 0;
const CYLINDER: u32 = 2;

struct World {
    model: DataModel,
    physics: Physics,
    workspace: InstanceId,
}

impl World {
    /// A floor 100 studs square with its top at y = 0.
    fn new() -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let mut world = World {
            model,
            physics: Physics::new(),
            workspace,
        };
        let floor = world.part([0.0, -1.0, 0.0], [100.0, 2.0, 100.0], None);
        world.set(floor, "Anchored", Value::Bool(true));
        world
    }

    fn part(&mut self, at: [f32; 3], size: [f32; 3], shape: Option<u32>) -> InstanceId {
        let part = self.model.create("Part").unwrap();
        self.set(part, "CFrame", Value::CFrame(CFrame::from_position(at)));
        self.set(part, "Size", Value::Vector3(size));
        if let Some(shape) = shape {
            self.set(part, "Shape", Value::enum_item("PartType", shape));
        }
        self.model.set_parent(part, Some(self.workspace)).unwrap();
        part
    }

    fn set(&mut self, part: InstanceId, name: &str, value: Value) {
        self.model.set(part, name, value).unwrap();
    }

    fn vector(&self, part: InstanceId, name: &str) -> [f32; 3] {
        match self.model.get(part, name).unwrap() {
            Value::Vector3(vector) => vector,
            other => panic!("{name} is {other:?}"),
        }
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / DT).round() as usize {
            self.physics.step(&mut self.model, DT);
        }
    }
}

#[test]
fn a_rolling_ball_slows_a_little() {
    let mut world = World::new();
    let ball = world.part([-40.0, 2.0, 0.0], [4.0; 3], Some(BALL));
    world.set(
        ball,
        "AssemblyLinearVelocity",
        Value::Vector3([8.0, 0.0, 0.0]),
    );
    world.set(
        ball,
        "AssemblyAngularVelocity",
        Value::Vector3([0.0, 0.0, -4.0]),
    );
    world.run(1.0);
    let first = world.vector(ball, "AssemblyLinearVelocity")[0];
    world.run(5.0);
    let last = world.vector(ball, "AssemblyLinearVelocity")[0];
    let lost = (first / last).ln() / 5.0;
    assert!((lost - 0.0148).abs() < 0.003, "loses {lost} of it a second");
}

#[test]
fn a_part_in_flight_keeps_its_speed_and_loses_spin() {
    let mut world = World::new();
    world.set(world.workspace, "Gravity", Value::Number(0.0));
    let part = world.part([0.0, 20.0, 0.0], [4.0; 3], None);
    world.set(
        part,
        "AssemblyLinearVelocity",
        Value::Vector3([0.0, 0.0, 5.0]),
    );
    world.set(
        part,
        "AssemblyAngularVelocity",
        Value::Vector3([0.0, 6.0, 0.0]),
    );
    world.run(4.0);
    let speed = world.vector(part, "AssemblyLinearVelocity")[2];
    let spin = world.vector(part, "AssemblyAngularVelocity")[1];
    assert!((speed - 5.0).abs() < 0.001, "{speed}");
    let kept = 6.0 * (-0.0513f32 * 4.0).exp();
    assert!((spin - kept).abs() < 0.02, "{spin}, expected {kept}");
}

#[test]
fn a_short_drop_bounces() {
    let mut world = World::new();
    let part = world.part([0.0, 2.1, 0.0], [2.0; 3], None);
    let mut least = f32::MAX;
    let mut rose = 0.0f32;
    for _ in 0..60 {
        world.run(DT);
        let height = world.vector(part, "Position")[1];
        least = least.min(height);
        rose = rose.max(height - least);
    }
    assert!(rose > 0.05, "rose {rose}");
}

#[test]
fn a_cylinder_dropped_level_tips_toward_the_floors_middle() {
    for (at, way) in [(30.0f32, -1.0f32), (-30.0, 1.0), (0.0, 0.0)] {
        let mut world = World::new();
        let round = world.part([at, 12.0, 0.0], [8.0, 4.0, 4.0], Some(CYLINDER));
        let mut most = 0.0f32;
        for _ in 0..30 {
            world.run(DT);
            let spin = world.vector(round, "AssemblyAngularVelocity")[2];
            if spin.abs() > most.abs() {
                most = spin;
            }
        }
        if way == 0.0 {
            assert!(most.abs() < 0.1, "in the middle it turned at {most}");
        } else {
            // The push lifts the end nearer the middle.
            assert!(most * way > 0.3, "at {at} it turned at {most}");
        }
    }
}

#[test]
fn two_wheels_of_an_axle_land_together() {
    let mut world = World::new();
    let one = world.part([10.0, 12.0, 0.0], [3.0; 3], Some(BALL));
    let two = world.part([18.0, 12.0, 0.0], [3.0; 3], Some(BALL));
    let weld = world.model.create("WeldConstraint").unwrap();
    world.set(weld, "Part0", Value::Instance(Some(one)));
    world.set(weld, "Part1", Value::Instance(Some(two)));
    world.model.set_parent(weld, Some(one)).unwrap();
    world.run(3.0);
    let (one, two) = (world.vector(one, "Position"), world.vector(two, "Position"));
    assert!((one[2] - two[2]).abs() < 0.02, "{one:?} {two:?}");
    assert!((one[1] - two[1]).abs() < 0.02, "{one:?} {two:?}");
}
