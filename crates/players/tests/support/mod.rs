//! A place like the Baseplate for the player tests: the real class data, a floor, a
//! spawn location, a script runtime, and the simulation a host would wire up.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use placewright_character::Characters;
use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{Physics, PhysicsWorld};
use placewright_script::{Outcome, OutputLevel, Runtime, User};

pub const STEP: f64 = 1.0 / 60.0;

/// The Baseplate's `Players.RespawnTime`, in steps.
pub const RESPAWN_STEPS: usize = 180;

/// The physics world and the controller, as the host's simulation holds them.
pub struct Simulation {
    pub physics: Physics,
    pub characters: Characters,
}

pub struct World {
    pub model: Rc<RefCell<DataModel>>,
    pub runtime: Runtime,
    pub simulation: Rc<RefCell<Simulation>>,
    pub output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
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

/// A spawn location like the Baseplate's, centred at `at`: 12 by 1 by 12, and no
/// force field.
pub fn spawn_location(model: &mut DataModel, name: &str, at: [f32; 3]) -> InstanceId {
    let size = [12.0, 1.0, 12.0];
    let pad = anchored(
        model,
        "SpawnLocation",
        name,
        CFrame::from_position(at),
        size,
    );
    model.set(pad, "Duration", Value::Int(0)).unwrap();
    pad
}

/// The Baseplate's floor, 2048 studs wide with its top at Y = 0, and its settings:
/// a respawn time of 3 seconds and a jump by height. No spawn location.
pub fn bare_place() -> DataModel {
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = DataModel::new(classes);
    let floor = [2048.0, 16.0, 2048.0];
    let centre = CFrame::from_position([0.0, -8.0, 0.0]);
    anchored(&mut model, "Part", "Baseplate", centre, floor);
    let players = model.create_service("Players").unwrap();
    model
        .set(players, "RespawnTime", Value::Number(3.0))
        .unwrap();
    let starter = model.create_service("StarterPlayer").unwrap();
    let no = Value::Bool(false);
    model.set(starter, "CharacterUseJumpPower", no).unwrap();
    model
}

/// [`bare_place`] with the Baseplate's spawn location, whose top is at Y = 1.
pub fn baseplate() -> DataModel {
    let mut model = bare_place();
    spawn_location(&mut model, "SpawnLocation", [0.0, 0.5, 0.0]);
    model
}

impl World {
    /// A runtime over the place, with nobody in it yet.
    pub fn over(model: DataModel) -> World {
        let model = Rc::new(RefCell::new(model));
        let output = Rc::new(RefCell::new(Vec::new()));
        let sink = {
            let output = output.clone();
            move |level: OutputLevel, text: &str| output.borrow_mut().push((level, text.to_owned()))
        };
        let runtime = Runtime::new(model.clone(), sink).unwrap();
        let simulation = Rc::new(RefCell::new(Simulation {
            physics: Physics::new(),
            characters: Characters::new(),
        }));
        let held = simulation.clone();
        runtime.set_simulation(move |model, dt| {
            let simulation = &mut *held.borrow_mut();
            simulation
                .characters
                .step(&mut model.borrow_mut(), &mut simulation.physics, dt);
        });
        World {
            model,
            runtime,
            simulation,
            output,
        }
    }

    /// The Baseplate-like place with its one player joined.
    pub fn joined() -> World {
        let world = Self::over(baseplate());
        world.join();
        world
    }

    /// The local player joins, as a host has it join.
    pub fn join(&self) -> InstanceId {
        self.runtime.add_local_player(&User::default()).unwrap()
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

    /// Steps until `done` says so, and returns how many steps that took. Panics after
    /// `limit` steps.
    pub fn steps_until(&self, limit: usize, done: impl Fn(&World) -> bool) -> usize {
        for taken in 1..=limit {
            self.runtime.step(STEP);
            if done(self) {
                return taken;
            }
        }
        panic!("not done after {limit} steps: {:?}", self.output.borrow());
    }

    pub fn player(&self) -> InstanceId {
        let model = self.model.borrow();
        let players = model.service("Players").unwrap();
        match model.get(players, "LocalPlayer") {
            Ok(Value::Instance(Some(player))) => player,
            other => panic!("no local player: {other:?}"),
        }
    }

    /// The local player's character, if it has one.
    pub fn character(&self) -> Option<InstanceId> {
        match self.model.borrow().get(self.player(), "Character") {
            Ok(Value::Instance(character)) => character,
            Ok(Value::Nil) => None,
            other => panic!("no Character: {other:?}"),
        }
    }

    pub fn child(&self, parent: InstanceId, name: &str) -> Option<InstanceId> {
        self.model.borrow().find_first_child(parent, name).unwrap()
    }

    pub fn humanoid(&self) -> InstanceId {
        self.child(self.character().unwrap(), "Humanoid").unwrap()
    }

    pub fn root(&self) -> InstanceId {
        let character = self.character().unwrap();
        self.child(character, "HumanoidRootPart").unwrap()
    }

    pub fn get(&self, id: InstanceId, property: &str) -> Value {
        self.model.borrow().get(id, property).unwrap()
    }

    pub fn cframe(&self, part: InstanceId) -> CFrame {
        match self.get(part, "CFrame") {
            Value::CFrame(cframe) => cframe,
            other => panic!("no CFrame: {other:?}"),
        }
    }

    /// Where the character's root part is.
    pub fn position(&self) -> [f32; 3] {
        self.cframe(self.root()).position
    }

    pub fn state(&self) -> HumanoidState {
        humanoid::state(&self.model.borrow(), self.humanoid())
    }

    pub fn is_dead(&self) -> bool {
        self.character().is_some() && self.state() == HumanoidState::Dead
    }

    /// How many instances the tree holds.
    pub fn instances(&self) -> usize {
        let model = self.model.borrow();
        model.descendants(model.root()).unwrap().len()
    }

    /// How many bodies the physics world holds.
    pub fn bodies(&self) -> usize {
        self.simulation.borrow().physics.world().len()
    }

    /// What scripts printed, and nothing else: a warning or an error fails the test.
    pub fn printed(&self) -> Vec<String> {
        let output = self.output.borrow();
        for (level, text) in output.iter() {
            assert_eq!(*level, OutputLevel::Print, "{text}");
        }
        output.iter().map(|(_, text)| text.clone()).collect()
    }

    pub fn clear_output(&self) {
        self.output.borrow_mut().clear();
    }
}
