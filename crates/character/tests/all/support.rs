//! A world for the character tests: the real class data, a floor, a character, a
//! script runtime, and the simulation the host would wire up.

use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;

use placewright_character::{build_character, Character, CharacterSettings};
use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Value};
use placewright_physics::{BodyId, PhysicsWorld};
use placewright_testkit::tree;
use placewright_testworld::{self, anchored, Simulation};

/// A world with one character in it.
pub struct World {
    world: placewright_testworld::World,
    pub simulation: Rc<RefCell<Simulation>>,
    pub character: Character,
}

impl Deref for World {
    type Target = placewright_testworld::World;

    fn deref(&self) -> &placewright_testworld::World {
        &self.world
    }
}

/// The settings of the Baseplate: jump by height.
pub fn settings() -> CharacterSettings {
    CharacterSettings {
        use_jump_power: false,
        ..CharacterSettings::default()
    }
}

impl World {
    /// A floor the size of the Baseplate with its top at Y = 0, and a character whose
    /// root part is at `at`.
    pub fn new(at: [f32; 3]) -> World {
        Self::with(at, &settings(), [2048.0, 16.0, 2048.0])
    }

    pub fn with(at: [f32; 3], settings: &CharacterSettings, floor: [f32; 3]) -> World {
        let mut model = tree::model();
        let centre = CFrame::from_position([0.0, -floor[1] / 2.0, 0.0]);
        anchored(&mut model, "Part", "Floor", centre, floor);
        let character = build_character(&mut model, settings, CFrame::from_position(at)).unwrap();
        Self::over(model, character)
    }

    pub fn over(model: DataModel, character: Character) -> World {
        let world = placewright_testworld::World::over(model);
        let simulation = Simulation::attach(&world.runtime);
        World {
            world,
            simulation,
            character,
        }
    }

    pub fn root_cframe(&self) -> CFrame {
        self.cframe(self.character.root_part)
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
        self.get(self.character.humanoid, property)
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
