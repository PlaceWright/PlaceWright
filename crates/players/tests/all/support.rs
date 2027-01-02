//! A place like the Baseplate for the player tests: the real class data, a floor, a
//! spawn location, a script runtime, and the simulation a host would wire up.

use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::PhysicsWorld;
use placewright_script::User;
use placewright_testkit::tree;
use placewright_testkit::STEP;
use placewright_testworld::{self, floor, Simulation};

/// The Baseplate's `Players.RespawnTime`, in steps.
pub const RESPAWN_STEPS: usize = 180;

/// A world players join.
pub struct World {
    world: placewright_testworld::World,
    pub simulation: Rc<RefCell<Simulation>>,
}

impl Deref for World {
    type Target = placewright_testworld::World;

    fn deref(&self) -> &placewright_testworld::World {
        &self.world
    }
}

/// A spawn location like the Baseplate's, centred at `at`: 12 by 1 by 12, and no
/// force field.
pub fn spawn_location(model: &mut DataModel, name: &str, at: [f32; 3]) -> InstanceId {
    let pad = placewright_testworld::spawn_location(model, name, at);
    model.set(pad, "Duration", Value::Int(0)).unwrap();
    pad
}

/// The Baseplate's floor, 2048 studs wide with its top at Y = 0, and its settings:
/// a respawn time of 3 seconds and a jump by height. No spawn location.
pub fn bare_place() -> DataModel {
    let mut model = tree::model();
    floor(&mut model, "Baseplate");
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
        let world = placewright_testworld::World::over(model);
        let simulation = Simulation::attach(&world.runtime);
        World { world, simulation }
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

    pub fn humanoid(&self) -> InstanceId {
        self.child(self.character().unwrap(), "Humanoid").unwrap()
    }

    pub fn root(&self) -> InstanceId {
        let character = self.character().unwrap();
        self.child(character, "HumanoidRootPart").unwrap()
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
}
