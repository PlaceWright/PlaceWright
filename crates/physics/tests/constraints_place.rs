//! The constraints place, `fixtures/places/08-constraints`, played with no player and
//! no script: each station is held to the number `.claude/docs/constraints-place.md`
//! works out for it. What the place's script would do, a test does itself.
#![allow(clippy::disallowed_methods)] // The tests read the fixture; the crate does not.
#![allow(clippy::disallowed_types)] // The timing uses the wall clock.

use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::constraint::worked_out;
use placewright_core::value::vector::{angle_about, angle_between, length, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;

const RATE: f64 = 60.0;
const GRAVITY: f32 = 196.2;

/// The place, with only the station a test is about.
struct Place {
    model: DataModel,
    physics: Physics,
    station: InstanceId,
}

fn load() -> DataModel {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/08-constraints/Constraints.rbxlx");
    let classes = Rc::new(placewright_classdata::class_db());
    placewright_place::load(&std::fs::read(path).unwrap(), &classes).expect("the place loads")
}

fn stations(model: &DataModel) -> Vec<InstanceId> {
    let workspace = model.service("Workspace").unwrap();
    let folder = model.find_first_child(workspace, "Stations").unwrap();
    model.children(folder.unwrap()).unwrap()
}

impl Place {
    fn new(number: usize) -> Place {
        let mut model = load();
        let all = stations(&model);
        for (at, station) in all.iter().enumerate() {
            if at + 1 != number {
                model.destroy(*station).unwrap();
            }
        }
        Place {
            model,
            physics: Physics::new(),
            station: all[number - 1],
        }
    }

    fn find(&self, name: &str) -> InstanceId {
        name.split('.').fold(self.station, |at, name| {
            self.model
                .find_first_child(at, name)
                .unwrap()
                .unwrap_or_else(|| panic!("no {name}"))
        })
    }

    fn step(&mut self) {
        self.physics.step(&mut self.model, 1.0 / RATE);
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds * RATE).round() as u32 {
            self.step();
        }
    }

    fn cframe(&self, name: &str) -> CFrame {
        match self.model.get(self.find(name), "CFrame") {
            Ok(Value::CFrame(frame)) => frame,
            other => panic!("{name}: {other:?}"),
        }
    }

    fn at(&self, name: &str) -> [f32; 3] {
        self.cframe(name).position
    }

    fn vector(&self, name: &str, property: &str) -> [f32; 3] {
        match self.model.get(self.find(name), property) {
            Ok(Value::Vector3(v)) => v,
            other => panic!("{name}.{property}: {other:?}"),
        }
    }

    fn speed(&self, name: &str) -> [f32; 3] {
        self.vector(name, "AssemblyLinearVelocity")
    }

    fn spin(&self, name: &str) -> [f32; 3] {
        self.vector(name, "AssemblyAngularVelocity")
    }

    /// What a script would read from a property that is worked out.
    fn read(&self, name: &str, property: &str) -> f32 {
        match worked_out(&self.model, self.find(name), property) {
            Some(Value::Number(n)) => n as f32,
            other => panic!("{name}.{property}: {other:?}"),
        }
    }

    fn set(&mut self, name: &str, property: &str, value: Value) {
        self.model.set(self.find(name), property, value).unwrap();
    }

    fn number(&mut self, name: &str, property: &str, value: f64) {
        self.set(name, property, Value::Number(value));
    }

    /// The period of something that swings about `middle`, from the times it passes it
    /// upwards within `seconds`.
    fn period(&mut self, seconds: f64, middle: f32, read: impl Fn(&Place) -> f32) -> f32 {
        let mut crossings = Vec::new();
        let mut last = read(self) - middle;
        for step in 1..=(seconds * RATE) as u32 {
            self.step();
            let now = read(self) - middle;
            if last < 0.0 && now >= 0.0 {
                crossings.push(f64::from(step) - f64::from(now / (now - last)));
            }
            last = now;
        }
        assert!(crossings.len() > 1, "it does not swing");
        let swings = (crossings.len() - 1) as f64;
        ((crossings[crossings.len() - 1] - crossings[0]) / swings / RATE) as f32
    }

    /// The most `read` gives over so many seconds.
    fn most(&mut self, seconds: f64, read: impl Fn(&Place) -> f32) -> f32 {
        let mut most = f32::MIN;
        for _ in 0..(seconds * RATE) as u32 {
            self.step();
            most = most.max(read(self));
        }
        most
    }
}

/// Holds a measure to its number, within a share of it or an amount, and prints both.
#[track_caller]
fn hold(what: &str, measured: f32, expected: f32, within: f32) {
    println!("{what}: {measured:.3}, expected {expected:.3}");
    assert!(
        (measured - expected).abs() <= within,
        "{what}: {measured}, expected {expected} within {within}"
    );
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    length(sub(a, b))
}

const UP: [f32; 3] = [0.0, 1.0, 0.0];

#[test]
fn s01_attachments_are_carried_by_their_part() {
    let mut place = Place::new(1);
    place.run(2.0);
    hold("bar's speed", place.spin("Bar")[1], 1.0, 0.02);
    let nested = place.find("Bar.Tip.Nested");
    let Some(Value::Vector3(at)) = worked_out(&place.model, nested, "WorldPosition") else {
        panic!("no WorldPosition");
    };
    let away = sub(at, place.at("Bar"));
    hold("nested from the axis", away[0].hypot(away[2]), 6.598, 0.01);
    hold("nested's height", away[1], 1.5, 0.01);
}

#[test]
fn s02_ball_sockets_keep_their_limits() {
    let mut place = Place::new(2);
    let lean = |place: &Place| angle_between(place.cframe("ConeArm").up_vector(), UP).to_degrees();
    let twist = |place: &Place| place.cframe("TwistBar").right_vector();
    let most = std::cell::Cell::new(0.0f32);
    let start = twist(&place);
    let cone = place.most(6.0, |place| {
        let turned = angle_about(UP, start, twist(place)).to_degrees();
        most.set(most.get().max(turned.abs()));
        lean(place)
    });
    hold("cone's lean", cone, 30.0, 1.0);
    hold("bar's twist", most.get(), 60.0, 2.0);
    hold("cone's rest", lean(&place), 30.0, 0.5);
    let level = |place: &Place, name: &str| {
        angle_between(place.cframe(name).right_vector(), [1.0, 0.0, 0.0]).to_degrees()
    };
    hold("stiff arm's lean", level(&place, "StiffArm"), 0.0, 1.5);
    assert!(place.at("LooseArm")[1] < place.at("StiffArm")[1] - 1.0);
}

#[test]
fn s03_chains_hold_together() {
    let mut place = Place::new(3);
    let gap = |place: &Place| {
        (1..=10)
            .map(|at| {
                let joint = place.find(&format!("Chain{at}"));
                let [one, two] =
                    placewright_core::constraint::attachments(&place.model, joint).unwrap();
                let world = |id| placewright_core::constraint::world_frame(&place.model, id);
                distance(world(one).position, world(two).position)
            })
            .fold(0.0, f32::max)
    };
    let gap = place.most(8.0, gap);
    hold("widest gap in the chain", gap, 0.0, 0.1);
    place.run(12.0);
    let still = place.most(1.0, |place| length(place.speed("Bead5")));
    hold("beads' speed when settled", still, 0.0, 0.3);
}

#[test]
fn s04_a_bar_swings_at_its_period() {
    let mut place = Place::new(4);
    let read = |place: &Place| place.read("Hinge", "CurrentAngle");
    let start = read(&place);
    hold("first angle", start.abs(), 10.0, 0.01);
    let period = place.period(10.0, 0.0, read);
    hold("period", period, 1.162, 0.01);
    let swing = place.most(2.0, |place| read(place).abs());
    hold("swing after 10 seconds", swing, 10.0, 0.7);
}

#[test]
fn s05_a_door_bounces_off_its_limits() {
    let mut place = Place::new(5);
    let turn = |place: &Place| place.spin("Door")[1];
    place.run(0.3);
    hold("speed at first", turn(&place), 4.0, 0.05);
    place.run(0.3);
    hold("speed after one limit", turn(&place), -2.0, 0.1);
    place.run(1.6);
    hold("speed after two", turn(&place), 1.0, 0.1);
    let most = place.most(5.0, |place| place.read("Hinge", "CurrentAngle").abs());
    hold("furthest angle", most, 80.0, 1.0);
}

#[test]
fn s06_motors_reach_their_speed() {
    let mut place = Place::new(6);
    place.run(0.1);
    hold(
        "steady wheel",
        place.spin("SteadyWheel")[2].abs(),
        3.0,
        0.03,
    );
    place.run(1.4);
    hold(
        "slow wheel half way",
        place.spin("SlowWheel")[2].abs(),
        3.0,
        0.1,
    );
    place.run(2.0);
    hold("slow wheel", place.spin("SlowWheel")[2].abs(), 6.0, 0.05);
    hold(
        "steady wheel later",
        place.spin("SteadyWheel")[2].abs(),
        3.0,
        0.03,
    );
}

#[test]
fn s07_a_servo_steps_to_its_targets() {
    let mut place = Place::new(7);
    place.run(0.5);
    for target in [60.0, 0.0, -60.0] {
        place.number("Servo", "TargetAngle", target);
        place.run(0.25);
        hold("speed on the way", length(place.spin("Arm")), 2.0, 0.05);
        place.run(1.0);
        hold(
            "angle",
            place.read("Servo", "CurrentAngle"),
            target as f32,
            0.5,
        );
    }
}

#[test]
fn s08_sliders_slide() {
    let mut place = Place::new(8);
    let place_of = |place: &Place| place.read("Slide", "CurrentPosition");
    let mut struck = 0.0;
    for step in 1..60 {
        place.step();
        if place_of(&place) >= 15.8 {
            struck = step as f32 / 60.0;
            break;
        }
    }
    hold("time to the end", struck, 0.69, 0.03);
    let mut least = f32::MAX;
    for _ in 0..40 {
        place.step();
        least = least.min(place_of(&place));
    }
    hold("bounce back to", least, 12.0, 0.5);
    place.number("Motor", "Velocity", -6.0);
    place.run(0.5);
    hold("shuttle", place.speed("Shuttle")[0], -6.0, 0.05);
    place.number("Servo", "TargetPosition", 8.0);
    place.run(0.5);
    hold("platform", place.speed("Platform")[1], 4.0, 0.05);
    place.run(1.5);
    hold(
        "platform's height",
        place.read("Servo", "CurrentPosition"),
        8.0,
        0.05,
    );
}

#[test]
fn s09_cylinders_slide_and_turn() {
    let mut place = Place::new(9);
    place.number("Climb", "TargetPosition", 11.0);
    place.run(1.0);
    hold("climb", place.speed("Rotor")[1], 3.0, 0.05);
    hold("turn", place.spin("Rotor")[1], 4.0, 0.05);
    hold("wheel's turn", place.spin("Wheel")[2].abs(), 3.0, 0.05);
    let start = place.read("Cross", "CurrentPosition");
    place.run(0.5);
    let slid = place.read("Cross", "CurrentPosition") - start;
    hold("slide in half a second", slid, 1.0, 0.02);
    place.run(2.0);
    hold("height", place.read("Climb", "CurrentPosition"), 11.0, 0.05);
}

#[test]
fn s10_springs_bob_and_rest() {
    let mut place = Place::new(10);
    let long = |name: &'static str| move |place: &Place| place.read(name, "CurrentLength");
    let rest = 6.0 + 44.8 * GRAVITY / 2000.0;
    let period = place.period(10.0, rest, long("Free"));
    hold("period", period, 0.940, 0.01);
    let stretch = place.most(2.0, long("Free"));
    hold("stretch after 10 seconds", stretch, 13.0, 0.15);
    hold("damped rest", long("Damped")(&place), rest, 0.05);
    hold("limited", long("Limited")(&place), 9.0, 0.05);
}

#[test]
fn s11_ropes_swing_and_catch() {
    let mut place = Place::new(11);
    let post = place.at("SwingAnchor")[0];
    let longest = std::cell::Cell::new(0.0f32);
    let period = place.period(8.0, post, |place| {
        longest.set(longest.get().max(place.read("Drop", "CurrentDistance")));
        place.at("SwingBall")[0]
    });
    hold("period", period, 1.557, 0.015);
    hold("rope at its longest", longest.get(), 12.0, 0.4);
    hold(
        "rope at rest",
        place.read("Drop", "CurrentDistance"),
        12.0,
        0.05,
    );
}

#[test]
fn s12_the_bridge_hangs() {
    let mut place = Place::new(12);
    place.run(8.0);
    let long = (1..=11)
        .flat_map(|at| ["A", "B"].map(|side| format!("Rope{at}{side}")))
        .map(|name| place.read(&name, "CurrentDistance"))
        .fold(0.0, f32::max);
    hold("longest rope", long, 0.6, 0.06);
    let sink = 5.8 - place.at("Plank5")[1];
    // A shallow curve 26.6 long across a gap of 24: √(3/8 × 24 × 2.6).
    hold("middle's sink", sink, 4.84, 0.4);
    let lean = angle_between(place.cframe("Plank5").up_vector(), UP).to_degrees();
    hold("middle plank's lean", lean, 0.0, 10.0);
}

#[test]
fn s13_the_winch_lifts_and_lowers() {
    let mut place = Place::new(13);
    place.run(1.0);
    hold("start", place.read("Winch", "CurrentDistance"), 14.0, 0.1);
    place.number("Winch", "WinchTarget", 4.0);
    place.run(1.0);
    hold("lift", place.speed("Load")[1], 4.0, 0.1);
    place.run(2.5);
    hold("top", place.read("Winch", "CurrentDistance"), 4.0, 0.1);
    place.number("Winch", "WinchTarget", 14.0);
    place.run(1.0);
    hold("fall", place.speed("Load")[1], -4.0, 0.1);
    place.run(2.5);
    hold("bottom", place.read("Winch", "CurrentDistance"), 14.0, 0.1);
}

#[test]
fn s14_rods_keep_their_length() {
    let mut place = Place::new(14);
    let post = place.at("SwingAnchor")[0];
    let most = std::cell::Cell::new((0.0f32, 0.0f32));
    let period = place.period(8.0, post, |place| {
        let (long, lean) = most.get();
        let foot = place.at("LeanPost");
        let rod = sub(place.at("LeanBall"), [foot[0], foot[1] + 1.5, foot[2]]);
        most.set((
            long.max((place.read("Swing", "CurrentDistance") - 10.0).abs()),
            lean.max(angle_between(rod, UP).to_degrees()),
        ));
        place.at("SwingBall")[0]
    });
    hold("period", period, 1.421, 0.015);
    hold("rod's stretch", most.get().0, 0.0, 0.05);
    hold("lean", most.get().1, 25.0, 1.0);
}

#[test]
fn s15_welded_parts_are_one_body() {
    let mut place = Place::new(15);
    let apart = |place: &Place| distance(place.at("EarLeft"), place.at("EarRight"));
    let period = place.period(8.0, 0.0, |place| place.read("Hinge", "CurrentAngle"));
    hold("period", period, 1.353, 0.015);
    hold("ears apart", apart(&place), 3.0, 0.001);
    let home = place.cframe("Held");
    hold("held", length(place.speed("Held")), 0.0, 0.001);
    place.set("Hook.Grip", "Enabled", Value::Bool(false));
    place.run(2.0);
    hold("let go, it lies at", place.at("Held")[1], 1.5, 0.1);
    place.set("Held", "CFrame", Value::CFrame(home));
    place.set("Hook.Grip", "Enabled", Value::Bool(true));
    place.run(1.0);
    hold("taken back", place.at("Held")[1], home.position[1], 0.001);
}

#[test]
fn s16_a_rigid_constraint_joins() {
    let mut place = Place::new(16);
    place.run(1.0);
    let world = |place: &Place, name: &str| {
        placewright_core::constraint::world_frame(&place.model, place.find(name))
    };
    let gap = distance(
        world(&place, "Arm.Grip").position,
        world(&place, "Board.Top").position,
    );
    hold("gap", gap, 0.0, 0.001);
    hold("turn", place.spin("Board")[1], 0.8, 0.02);
}

#[test]
fn s17_no_collision_lets_one_through() {
    let mut place = Place::new(17);
    place.run(3.0);
    hold("lands at", place.at("Lands")[1], 8.0, 0.05);
    hold("passes to", place.at("Passes")[1], 1.5, 0.05);
}

#[test]
fn s18_a_universal_joint_carries_the_turn() {
    let mut place = Place::new(18);
    place.run(1.0);
    let (mut least, mut most, mut turned) = (f32::MAX, 0.0f32, [0.0f32; 2]);
    let steps = (std::f64::consts::TAU * RATE) as u32;
    for _ in 0..steps {
        place.step();
        let (into, out) = (length(place.spin("Input")), length(place.spin("Output")));
        least = least.min(out);
        most = most.max(out);
        turned[0] += into / RATE as f32;
        turned[1] += out / RATE as f32;
    }
    hold("least", least, 1.732, 0.03);
    hold("most", most, 2.309, 0.03);
    hold("turned over two turns", turned[1], turned[0], 0.1);
}

#[test]
fn s19_a_puck_circles_in_its_plane() {
    let mut place = Place::new(19);
    let post = place.at("Post");
    let off = std::cell::Cell::new(0.0f32);
    let period = place.period(7.0, post[0], |place| {
        off.set(off.get().max((place.at("Puck")[1] - 5.0).abs()));
        place.at("Puck")[0]
    });
    // A body on a taut line loses a little of its speed as it goes round.
    hold("period", period, std::f32::consts::PI, 0.12);
    hold("off the plane", off.get(), 0.0, 0.05);
}

#[test]
fn s20_torsion_springs_swing_doors() {
    let mut place = Place::new(20);
    let read = |place: &Place| place.read("FreeHinge", "CurrentAngle");
    let period = place.period(12.0, 0.0, read);
    hold("period", period, 3.094, 0.03);
    let swing = place.most(4.0, |place| read(place).abs());
    hold("swing after 12 seconds", swing, 60.0, 2.0);
    place.run(10.0);
    hold("damped", place.read("Damped", "CurrentAngle"), 0.0, 1.0);
}

#[test]
fn s21_line_forces_pull() {
    let mut place = Place::new(21);
    let middle = {
        let (one, two) = (place.at("One"), place.at("Two"));
        [(one[0] + two[0]) / 2.0, one[1], one[2]]
    };
    let far = std::cell::Cell::new((f32::MAX, 0.0f32));
    let period = place.period(16.0, middle[2], |place| {
        let now = distance(place.at("One"), place.at("Two"));
        let (least, most) = far.get();
        far.set((least.min(now), most.max(now)));
        place.at("One")[2]
    });
    hold("orbit", period, 4.0, 0.05);
    hold("nearest", far.get().0, 12.0, 0.3);
    hold("furthest", far.get().1, 12.0, 0.3);
    hold("lifted", place.at("Lifted")[1], 11.0, 0.1);
    place.set("Lift", "Enabled", Value::Bool(false));
    place.run(1.5);
    hold("dropped", place.at("Lifted")[1], 1.0, 0.1);
}

#[test]
fn s22_vector_forces_push() {
    let mut place = Place::new(22);
    place.run(1.0);
    hold("pinwheel", place.spin("Pinwheel")[2], 2.0, 0.05);
    hold("hover", place.at("Hover")[1], 8.0, 0.05);
    // Rubbed out by a little drag here, the lean is where the ball comes to rest.
    for _ in 0..1200 {
        let slowed = place.speed("LeanBall").map(|n| n * 0.97);
        place.set("LeanBall", "AssemblyLinearVelocity", Value::Vector3(slowed));
        place.step();
    }
    let rope = sub(place.at("LeanAnchor"), place.at("LeanBall"));
    hold("lean", angle_between(rope, UP).to_degrees(), 20.0, 0.5);
}

#[test]
fn s23_a_torque_speeds_a_wheel_up() {
    let mut place = Place::new(23);
    place.run(1.0);
    hold("after a second", length(place.spin("Wheel")), 2.0, 0.05);
    place.run(1.0);
    hold("after two", length(place.spin("Wheel")), 4.0, 0.08);
}

#[test]
fn s24_align_position_moves() {
    let mut place = Place::new(24);
    place.run(2.0);
    let Ok(Value::Vector3(first)) = place.model.get(place.find("Move"), "Position") else {
        panic!("no Position");
    };
    hold("arrives", distance(place.at("Mover"), first), 0.0, 0.05);
    let next = [first[0] + 16.0, first[1], first[2]];
    place.set("Move", "Position", Value::Vector3(next));
    place.run(0.5);
    // A spring that comes to rest soonest: (1 + 5 t) e^(-5 t) of the way is left.
    let left = next[0] - place.at("Mover")[0];
    hold(
        "left after half a second",
        left,
        16.0 * 3.5 * (-2.5f32).exp(),
        0.3,
    );
    place.run(2.5);
    let over = sub(place.at("Chaser"), place.at("Mover"));
    hold("chaser over it", over[1], 6.0, 0.1);
    hold("chaser beside it", over[0].hypot(over[2]), 0.0, 0.1);
    hold("weak stays at", place.at("Weak")[1], 1.5, 0.05);
    hold("per axis stays at", place.at("PerAxis")[1], 1.5, 0.05);
    let Ok(Value::Vector3(goal)) = place.model.get(place.find("PerAxisPull"), "Position") else {
        panic!("no Position");
    };
    hold("per axis slides", place.at("PerAxis")[0], goal[0], 0.1);
    let post = place.at("RigidPost");
    hold(
        "rigid",
        distance(place.at("Rigid"), [post[0] - 3.0, 8.0, post[2]]),
        0.0,
        0.02,
    );
}

#[test]
fn s25_align_orientation_turns() {
    let mut place = Place::new(25);
    let turned = CFrame::from_orientation([0.0, 90.0, 0.0]);
    place.set("Turn", "CFrame", Value::CFrame(turned));
    place.run(2.0);
    let off = |place: &Place, name: &str| {
        angle_between(place.cframe(name).right_vector(), turned.right_vector()).to_degrees()
    };
    hold("turner", off(&place, "Turner"), 0.0, 0.5);
    hold("copy", off(&place, "Copy"), 0.0, 1.0);
    let arrow = place.at("Arrow");
    let moon = [arrow[0] + 3.0, arrow[1] + 3.0, arrow[2] - 4.0];
    place.set("Moon", "Position", Value::Vector3(moon));
    place.run(2.0);
    let way = sub(moon, arrow);
    let off = angle_between(place.cframe("Arrow").right_vector(), way).to_degrees();
    hold("arrow", off, 0.0, 0.5);
}

#[test]
fn s26_linear_velocity_drives() {
    let mut place = Place::new(26);
    place.run(1.0);
    hold("vector", place.speed("Vector")[0], 6.0, 0.05);
    hold("line", place.speed("Line")[0], 5.0, 0.05);
    hold("plane across", place.speed("Plane")[0], 4.0, 0.05);
    hold("plane up", place.speed("Plane")[1], 0.0, 0.05);
    place.set("PlaneDrive", "PlaneVelocity", Value::Vector2([0.0, 4.0]));
    place.run(0.5);
    hold("plane turned", place.speed("Plane")[1], 4.0, 0.05);
}

#[test]
fn s27_angular_velocity_drives() {
    let mut place = Place::new(27);
    place.run(1.0);
    hold("top", place.spin("Top")[1], 4.0, 0.05);
    let (lower, upper) = (place.spin("Lower")[1], place.spin("Upper")[1]);
    hold("upper past lower", upper - lower, 4.0, 0.05);
    hold("upper", upper, 2.0, 0.05);
}

#[test]
fn s28_animation_constraints_follow_transform() {
    let mut place = Place::new(28);
    let mut worst = [0.0f32; 2];
    for step in 0..240 {
        let angle = 50f64.to_radians() * (step as f64 / RATE * 2.0).sin();
        let pose = CFrame::from_euler_xyz_radians([angle, 0.0, 0.0]);
        for name in ["Kinematic", "Forced"] {
            place.set(name, "Transform", Value::CFrame(pose));
        }
        place.step();
        for (worst, name) in worst.iter_mut().zip(["KinematicArm", "ForcedArm"]) {
            let lean = angle_about([0.0, 0.0, 1.0], UP, place.cframe(name).up_vector());
            *worst = worst.max((lean - angle as f32).abs().to_degrees());
        }
    }
    hold("kinematic arm behind", worst[0], 0.0, 0.01);
    hold("forced arm behind", worst[1], 0.0, 2.5);
}

#[test]
fn s29_the_car_drives() {
    let mut place = Place::new(29);
    place.run(2.0);
    hold("speed", place.speed("Chassis")[0].abs(), 6.0, 0.3);
    for wheel in ["FrontLeft", "FrontRight", "BackLeft", "BackRight"] {
        place.number(&format!("{wheel}Axle"), "AngularVelocity", -4.0);
    }
    place.run(2.0);
    hold("speed back", place.speed("Chassis")[0].abs(), 6.0, 0.3);
    let lean = angle_between(place.cframe("Chassis").up_vector(), UP).to_degrees();
    // The cab sits behind the middle: about 5 degrees by its weight on the springs.
    hold("lean", lean, 5.0, 1.0);
}

#[test]
fn s30_what_is_pushed_gives_way() {
    let mut place = Place::new(30);
    place.run(3.0);
    for name in ["Turnstile", "Bag", "SaloonLeft", "SaloonRight", "Cart"] {
        hold(name, length(place.speed(name)), 0.0, 0.1);
    }
    let start = place.at("Cart");
    place.set(
        "Cart",
        "AssemblyLinearVelocity",
        Value::Vector3([0.0, 0.0, -10.0]),
    );
    place.set(
        "Turnstile",
        "AssemblyAngularVelocity",
        Value::Vector3([0.0, 2.0, 0.0]),
    );
    place.run(0.2);
    hold("cart rolls", start[2] - place.at("Cart")[2], 2.0, 0.2);
    hold("turnstile turns", place.spin("TurnstileCross")[1], 2.0, 0.1);
}

/// Everything at once: nothing flies off, falls out or stops being a number.
#[test]
fn the_whole_place_holds_together() {
    let mut model = load();
    let mut physics = Physics::new();
    let count = |model: &DataModel| {
        let workspace = model.service("Workspace").unwrap();
        model.descendants(workspace).unwrap().len()
    };
    let before = count(&model);
    for _ in 0..360 {
        physics.step(&mut model, 1.0 / RATE);
    }
    assert_eq!(count(&model), before, "a part fell out of the world");
    for station in stations(&model) {
        let Ok(Some(pad)) = model.find_first_child(station, "Pad") else {
            panic!("a station with no pad");
        };
        let centre = match model.get(pad, "CFrame") {
            Ok(Value::CFrame(frame)) => frame.position,
            _ => panic!("a pad with no CFrame"),
        };
        for part in model.descendants(station).unwrap() {
            if let (Ok(true), Ok(Value::CFrame(frame))) =
                (model.is_a(part, "BasePart"), model.get(part, "CFrame"))
            {
                let away = sub(frame.position, centre);
                assert!(
                    away[0].hypot(away[2]) < 48.0 && away[1] < 40.0,
                    "{} went to {away:?} from its pad",
                    model.full_name(part).unwrap()
                );
            }
        }
    }
}

/// A bare tree, and a way to put things in its workspace.
fn empty() -> (DataModel, InstanceId) {
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = DataModel::new(classes);
    let workspace = model.create_service("Workspace").unwrap();
    (model, workspace)
}

fn add(
    model: &mut DataModel,
    class: &str,
    parent: InstanceId,
    set: &[(&str, Value)],
) -> InstanceId {
    let id = model.create(class).unwrap();
    for (name, value) in set {
        model.set(id, name, value.clone()).unwrap();
    }
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn part(
    model: &mut DataModel,
    to: InstanceId,
    size: [f32; 3],
    at: [f32; 3],
    fixed: bool,
) -> InstanceId {
    let set = [
        ("Size", Value::Vector3(size)),
        ("CFrame", Value::CFrame(CFrame::from_position(at))),
        ("Anchored", Value::Bool(fixed)),
    ];
    add(model, "Part", to, &set)
}

fn attachment(model: &mut DataModel, to: InstanceId, at: [f32; 3]) -> InstanceId {
    add(
        model,
        "Attachment",
        to,
        &[("CFrame", Value::CFrame(CFrame::from_position(at)))],
    )
}

fn cost(name: &str, model: &mut DataModel, steps: u32) {
    let mut physics = Physics::new();
    for _ in 0..30 {
        physics.step(model, 1.0 / RATE);
    }
    let mut each: Vec<f64> = (0..steps)
        .map(|_| {
            let start = std::time::Instant::now();
            physics.step(model, 1.0 / RATE);
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    each.sort_by(f64::total_cmp);
    let mean = each.iter().sum::<f64>() / f64::from(steps);
    let last = each.len() - 1;
    println!(
        "{name}: {mean:.2} ms a step, middle {:.2}, most {:.2}",
        each[last / 2],
        each[last]
    );
}

/// Not a check: prints what a step costs. Run it with `cargo test -p placewright-physics
/// --release --test constraints_place -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn what_a_step_costs() {
    cost("the whole place", &mut load(), 300);

    let (mut model, workspace) = empty();
    for at in 0..500 {
        let (x, z) = ((at % 25) as f32 * 8.0, (at / 25) as f32 * 8.0);
        let post = part(&mut model, workspace, [1.0; 3], [x, 20.0, z], true);
        let arm = part(
            &mut model,
            workspace,
            [1.0, 4.0, 1.0],
            [x + 2.0, 20.0, z],
            false,
        );
        let one = attachment(&mut model, post, [0.0; 3]);
        let two = attachment(&mut model, arm, [-2.0, 0.0, 0.0]);
        let ends = [
            ("Attachment0", Value::Instance(Some(one))),
            ("Attachment1", Value::Instance(Some(two))),
        ];
        add(&mut model, "HingeConstraint", workspace, &ends);
    }
    cost("500 hinges", &mut model, 300);

    let (mut model, workspace) = empty();
    let mut last = part(&mut model, workspace, [1.0; 3], [0.0, 300.0, 0.0], true);
    for at in 0..200 {
        let y = 300.0 - (at + 1) as f32;
        let link = part(&mut model, workspace, [0.6; 3], [0.0, y, 0.0], false);
        let one = attachment(&mut model, last, [0.0; 3]);
        let two = attachment(&mut model, link, [0.0; 3]);
        let set = [
            ("Attachment0", Value::Instance(Some(one))),
            ("Attachment1", Value::Instance(Some(two))),
            ("Length", Value::Number(1.0)),
        ];
        add(&mut model, "RopeConstraint", workspace, &set);
        last = link;
    }
    model
        .set(
            last,
            "AssemblyLinearVelocity",
            Value::Vector3([60.0, 0.0, 0.0]),
        )
        .unwrap();
    cost("a rope of 200 links", &mut model, 300);
    let Ok(Value::CFrame(end)) = model.get(last, "CFrame") else {
        panic!("the last link has a place");
    };
    println!("its end is {:.1} studs down", 300.0 - end.position[1]);
}
