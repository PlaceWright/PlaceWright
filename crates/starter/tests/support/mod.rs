//! A world for the default scripts: the real class data, a floor with a spawn
//! location, a script runtime with the simulation and the ray cast a window gives
//! it, and one local player whose client scripts run.
#![allow(dead_code)]

use std::ops::Deref;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_script::{InputEvent, Key, Outcome, User};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;
use placewright_testkit::places;
use placewright_testkit::world::{self, floor, spawn_location};
use placewright_testkit::STEP;

/// A world with one player in it.
pub struct World {
    world: world::World,
    pub player: InstanceId,
}

impl Deref for World {
    type Target = world::World;

    fn deref(&self) -> &world::World {
        &self.world
    }
}

/// A place like the Baseplate: a floor with its top at Y = 0, a spawn location at
/// the origin, a camera, and the Baseplate's `StarterPlayer` numbers.
pub fn place() -> DataModel {
    let mut model = DataModel::new(places::classes());
    floor(&mut model, "Floor");
    spawn_location(&mut model, "SpawnLocation", [0.0, 0.5, 0.0]);
    let workspace = model.create_service("Workspace").unwrap();
    let camera = model.create("Camera").unwrap();
    model.set_parent(camera, Some(workspace)).unwrap();
    let current = Value::Instance(Some(camera));
    model.set(workspace, "CurrentCamera", current).unwrap();
    let starter_player = model.create_service("StarterPlayer").unwrap();
    let wanted = [
        ("CameraMaxZoomDistance", Value::Number(128.0)),
        ("CameraMinZoomDistance", Value::Number(0.5)),
        ("CharacterUseJumpPower", Value::Bool(false)),
    ];
    for (name, value) in wanted {
        model.set(starter_player, name, value).unwrap();
    }
    for class in ["StarterPlayerScripts", "StarterCharacterScripts"] {
        let container = model.create_unchecked(class).unwrap();
        model.set_parent(container, Some(starter_player)).unwrap();
    }
    model.take_pending();
    model
}

/// A script of `class` with the given name and source, under `parent`.
pub fn add_script(
    model: &mut DataModel,
    class: &str,
    name: &str,
    source: &str,
    parent: InstanceId,
) -> InstanceId {
    let script = model.create_unchecked(class).unwrap();
    model.set(script, "Name", Value::string(name)).unwrap();
    model
        .set_unchecked(script, "Source", Value::string(source))
        .unwrap();
    model.set_parent(script, Some(parent)).unwrap();
    script
}

/// The child of `StarterPlayer` of exactly this class.
pub fn starter_container(model: &DataModel, class: &str) -> InstanceId {
    let starter_player = model.service("StarterPlayer").unwrap();
    let children = model.children(starter_player).unwrap();
    children
        .into_iter()
        .find(|child| &*model.class_name(*child).unwrap() == class)
        .unwrap()
}

impl World {
    /// The place with every default script, and the player joined.
    pub fn new() -> World {
        Self::over(place(), Wanted::ALL)
    }

    /// Starts a place the way the window does: the place's scripts, the player,
    /// the default scripts, the starter containers, then the client scripts.
    pub fn over(model: DataModel, wanted: Wanted) -> World {
        let world = world::World::over(model);
        let runtime = &world.runtime;
        placewright_simulation::attach(runtime, |_, _| true);
        runtime.set_viewport_size([1280.0, 720.0]);
        runtime.start_scripts();
        let player = runtime.add_local_player(&User::default()).unwrap();
        defaults::install(&mut world.model.borrow_mut(), wanted).unwrap();
        starter::attach(&world.model, player).unwrap();
        runtime.start_client_scripts(player);
        let world = World { world, player };
        world.no_errors();
        world
    }

    /// One frame as the window runs it: one step, then input and the render step.
    pub fn frames(&self, count: usize) {
        for _ in 0..count {
            self.runtime.step(STEP);
            self.runtime.render_step(STEP);
        }
        self.no_errors();
    }

    pub fn push(&self, event: InputEvent) {
        self.runtime.push_input(event);
    }

    pub fn key(&self, key: Key, down: bool) {
        self.push(if down {
            InputEvent::KeyDown(key)
        } else {
            InputEvent::KeyUp(key)
        });
    }

    /// Moves the mouse as a window reports it.
    pub fn mouse(&self, delta: [f32; 2]) {
        self.push(InputEvent::MouseMove {
            position: [640.0, 360.0],
            delta,
        });
    }

    /// Runs a chunk and returns what it printed, one string a `print`.
    pub fn eval(&self, source: &str) -> Vec<String> {
        self.no_errors();
        let before = self.output.borrow().len();
        let outcome = self.runtime.run_source("test", source);
        assert_ne!(outcome, Outcome::Failed, "{:?}", self.output.borrow());
        let printed = self.output.borrow_mut().split_off(before);
        printed.into_iter().map(|(_, text)| text).collect()
    }

    pub fn character(&self) -> InstanceId {
        match self.model.borrow().get(self.player, "Character") {
            Ok(Value::Instance(Some(character))) => character,
            other => panic!("no character: {other:?}"),
        }
    }

    pub fn root(&self) -> InstanceId {
        self.child(self.character(), "HumanoidRootPart").unwrap()
    }

    pub fn humanoid(&self) -> InstanceId {
        self.child(self.character(), "Humanoid").unwrap()
    }

    pub fn position(&self) -> [f32; 3] {
        self.cframe(self.root()).position
    }

    pub fn camera(&self) -> CFrame {
        self.runtime.camera().expect("a current camera").cframe
    }

    /// The point the camera follows: 1.5 studs above the middle of the root part.
    pub fn head(&self) -> [f32; 3] {
        let [x, y, z] = self.position();
        [x, y + 1.5, z]
    }

    /// How far the camera is from the point it follows.
    pub fn camera_distance(&self) -> f32 {
        length(sub(self.camera().position, self.head()))
    }

    /// The names of the animations playing on the character, sorted.
    pub fn playing(&self) -> Vec<String> {
        let mut names = self.eval(
            r#"
            local character = game:GetService("Players").LocalPlayer.Character
            for _, track in character.Humanoid.Animator:GetPlayingAnimationTracks() do
                if track.IsPlaying then print(track.Animation.Name) end
            end
            "#,
        );
        names.sort();
        names
    }
}

use placewright_core::value::vector::{length, sub};

pub fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = length(v);
    [v[0] / l, v[1] / l, v[2] / l]
}
