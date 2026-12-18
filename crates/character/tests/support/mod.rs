//! A world for the character tests: the real class data, a floor, a character, a
//! script runtime, and the simulation the host would wire up.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use placewright_character::{build_character, Character, CharacterSettings, Characters};
use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, Physics, PhysicsWorld};
use placewright_script::{Outcome, OutputLevel, Runtime};

pub const STEP: f64 = 1.0 / 60.0;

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
    pub character: Character,
}

/// The settings of the Baseplate: jump by height.
pub fn settings() -> CharacterSettings {
    CharacterSettings {
        use_jump_power: false,
        ..CharacterSettings::default()
    }
}

/// An anchored part.
pub fn anchored(model: &mut DataModel, name: &str, cframe: CFrame, size: [f32; 3]) -> InstanceId {
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create("Part").unwrap();
    model.set(part, "Name", Value::string(name)).unwrap();
    model.set(part, "Anchored", Value::Bool(true)).unwrap();
    model.set(part, "Size", Value::Vector3(size)).unwrap();
    model.set(part, "CFrame", Value::CFrame(cframe)).unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    part
}

impl World {
    /// A floor the size of the Baseplate with its top at Y = 0, and a character whose
    /// root part is at `at`.
    pub fn new(at: [f32; 3]) -> World {
        Self::with(at, &settings(), [2048.0, 16.0, 2048.0])
    }

    pub fn with(at: [f32; 3], settings: &CharacterSettings, floor: [f32; 3]) -> World {
        let classes = Rc::new(placewright_classdata::class_db());
        let mut model = DataModel::new(classes);
        let centre = CFrame::from_position([0.0, -floor[1] / 2.0, 0.0]);
        anchored(&mut model, "Floor", centre, floor);
        let character = build_character(&mut model, settings, CFrame::from_position(at)).unwrap();
        Self::over(model, character)
    }

    pub fn over(model: DataModel, character: Character) -> World {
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
            character,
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

    pub fn root_cframe(&self) -> CFrame {
        match self.model.borrow().get(self.character.root_part, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe,
            other => panic!("no CFrame: {other:?}"),
        }
    }

    pub fn position(&self) -> [f32; 3] {
        self.root_cframe().position
    }

    pub fn velocity(&self) -> [f32; 3] {
        let simulation = self.simulation.borrow();
        let id = BodyId::Instance(self.character.root_part);
        simulation.physics.world().linear_velocity(id).unwrap()
    }

    pub fn state(&self) -> HumanoidState {
        humanoid::state(&self.model.borrow(), self.character.humanoid)
    }

    pub fn humanoid(&self, property: &str) -> Value {
        self.model
            .borrow()
            .get(self.character.humanoid, property)
            .unwrap()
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

/// A script that prints every signal of the character's `Humanoid` the controller
/// fires, in the order they arrive.
pub const WATCH: &str = r#"
local humanoid = workspace.Character.Humanoid
humanoid.StateChanged:Connect(function(old, new)
    print("StateChanged", old.Name, new.Name)
end)
humanoid.Running:Connect(function(speed)
    print("Running", math.floor(speed + 0.5))
end)
humanoid.Jumping:Connect(function(active)
    print("Jumping", active)
end)
humanoid.FreeFalling:Connect(function(active)
    print("FreeFalling", active)
end)
"#;
