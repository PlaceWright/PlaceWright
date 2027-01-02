//! A tree with parts to stand on, a runtime over it whose output is kept, and the
//! simulation a host gives it.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_character::Characters;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;
use placewright_script::{Outcome, OutputLevel, Runtime};

use placewright_testkit::{tree, STEP};

/// What scripts wrote, in order.
pub type Output = Rc<RefCell<Vec<(OutputLevel, String)>>>;

/// Somewhere to keep what scripts write, and the sink that writes there.
pub fn recording() -> (Output, impl Fn(OutputLevel, &str) + 'static) {
    let output = Output::default();
    let sink = Rc::clone(&output);
    (output, move |level: OutputLevel, text: &str| {
        sink.borrow_mut().push((level, text.to_owned()));
    })
}

/// An anchored part of that class under `Workspace`.
pub fn anchored(
    model: &mut DataModel,
    class: &str,
    name: &str,
    cframe: CFrame,
    size: [f32; 3],
) -> InstanceId {
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create(class).unwrap();
    model.set(part, "Name", Value::string(name)).unwrap();
    model.set(part, "Anchored", Value::Bool(true)).unwrap();
    model.set(part, "Size", Value::Vector3(size)).unwrap();
    model.set(part, "CFrame", Value::CFrame(cframe)).unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    part
}

/// A floor 2048 studs wide with its top at Y = 0.
pub fn floor(model: &mut DataModel, name: &str) -> InstanceId {
    let centre = CFrame::from_position([0.0, -8.0, 0.0]);
    anchored(model, "Part", name, centre, [2048.0, 16.0, 2048.0])
}

/// A spawn location the size of the Baseplate's, 12 by 1 by 12, centred at `at`.
pub fn spawn_location(model: &mut DataModel, name: &str, at: [f32; 3]) -> InstanceId {
    let at = CFrame::from_position(at);
    anchored(model, "SpawnLocation", name, at, [12.0, 1.0, 12.0])
}

/// A tree, a runtime over it, and what its scripts wrote.
pub struct World {
    pub model: Rc<RefCell<DataModel>>,
    pub runtime: Runtime,
    pub output: Output,
}

impl World {
    pub fn over(model: DataModel) -> World {
        let model = Rc::new(RefCell::new(model));
        let (output, sink) = recording();
        let runtime = Runtime::new(Rc::clone(&model), sink).expect("the runtime starts");
        World {
            model,
            runtime,
            output,
        }
    }

    /// Runs a chunk; it must not fail.
    pub fn run(&self, source: &str) {
        let outcome = self.runtime.run_source("test", source);
        assert_ne!(outcome, Outcome::Failed, "{:?}", self.output.borrow());
    }

    pub fn steps(&self, count: usize) {
        for _ in 0..count {
            self.runtime.step(STEP);
        }
    }

    /// Fails if a script raised an error or warned.
    pub fn no_errors(&self) {
        for (level, text) in self.output.borrow().iter() {
            assert_eq!(*level, OutputLevel::Print, "{text}");
        }
    }

    /// What scripts printed, and nothing else: a warning or an error fails the test.
    pub fn printed(&self) -> Vec<String> {
        self.no_errors();
        let output = self.output.borrow();
        output.iter().map(|(_, text)| text.clone()).collect()
    }

    /// Runs a chunk and compares what it printed, and nothing printed before it.
    #[track_caller]
    pub fn prints(&self, source: &str, expected: &[&str]) {
        self.clear_output();
        self.run(source);
        assert_eq!(self.printed(), expected);
    }

    pub fn clear_output(&self) {
        self.output.borrow_mut().clear();
    }

    pub fn child(&self, parent: InstanceId, name: &str) -> Option<InstanceId> {
        self.model.borrow().find_first_child(parent, name).unwrap()
    }

    pub fn get(&self, id: InstanceId, property: &str) -> Value {
        tree::get(&self.model.borrow(), id, property)
    }

    pub fn cframe(&self, part: InstanceId) -> CFrame {
        tree::cframe(&self.model.borrow(), part)
    }
}

/// The physics world and the controller, held where a test can look into them:
/// `placewright_simulation::attach`, which the programs use, keeps the controller to
/// itself.
pub struct Simulation {
    pub physics: Physics,
    pub characters: Characters,
}

impl Simulation {
    /// Has every step of the runtime move the characters and the physics.
    pub fn attach(runtime: &Runtime) -> Rc<RefCell<Simulation>> {
        let simulation = Rc::new(RefCell::new(Simulation {
            physics: Physics::new(),
            characters: Characters::new(),
        }));
        let held = Rc::clone(&simulation);
        runtime.set_simulation(move |model, dt| {
            let Simulation {
                physics,
                characters,
            } = &mut *held.borrow_mut();
            characters.step(&mut model.borrow_mut(), physics, dt);
        });
        simulation
    }
}
