//! A world for the default scripts: the real class data, a floor with a spawn
//! location, a script runtime with the simulation and the ray cast a window gives
//! it, and one local player whose client scripts run.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use placewright_character::Characters;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;
use placewright_script::{InputEvent, Key, Outcome, OutputLevel, RaycastHit, Runtime, User};
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;

pub const STEP: f64 = 1.0 / 60.0;

pub struct World {
    pub model: Rc<RefCell<DataModel>>,
    pub runtime: Runtime,
    pub output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
    pub player: InstanceId,
}

/// An anchored part under `Workspace`.
pub fn anchored(
    model: &mut DataModel,
    class: &str,
    name: &str,
    at: [f32; 3],
    size: [f32; 3],
) -> InstanceId {
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create(class).unwrap();
    model.set(part, "Name", Value::string(name)).unwrap();
    model.set(part, "Anchored", Value::Bool(true)).unwrap();
    model.set(part, "Size", Value::Vector3(size)).unwrap();
    let cframe = Value::CFrame(CFrame::from_position(at));
    model.set(part, "CFrame", cframe).unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    part
}

/// A place like the Baseplate: a floor with its top at Y = 0, a spawn location at
/// the origin, a camera, and the Baseplate's `StarterPlayer` numbers.
pub fn place() -> DataModel {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    anchored(
        &mut model,
        "Part",
        "Floor",
        [0.0, -8.0, 0.0],
        [2048.0, 16.0, 2048.0],
    );
    anchored(
        &mut model,
        "SpawnLocation",
        "SpawnLocation",
        [0.0, 0.5, 0.0],
        [12.0, 1.0, 12.0],
    );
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
        let model = Rc::new(RefCell::new(model));
        let output = Rc::new(RefCell::new(Vec::new()));
        let sink = {
            let output = output.clone();
            move |level: OutputLevel, text: &str| output.borrow_mut().push((level, text.to_owned()))
        };
        let runtime = Runtime::new(model.clone(), sink).unwrap();
        let physics = Rc::new(RefCell::new(Physics::new()));
        let mut characters = Characters::new();
        let world = physics.clone();
        runtime.set_simulation(move |model, dt| {
            characters.step(&mut model.borrow_mut(), &mut world.borrow_mut(), dt);
        });
        runtime.set_raycast(move |query| {
            let physics = physics.borrow();
            let hit = physics.cast_ray_with(
                query.origin,
                query.direction,
                query.skip,
                query.ignore_water,
            )?;
            Some(RaycastHit {
                instance: hit.part,
                position: hit.point,
                normal: hit.normal,
                distance: hit.distance,
                material: hit.material,
            })
        });
        runtime.set_viewport_size([1280.0, 720.0]);
        runtime.start_scripts();
        let player = runtime.add_local_player(&User::default()).unwrap();
        defaults::install(&mut model.borrow_mut(), wanted).unwrap();
        starter::attach(&model, player).unwrap();
        runtime.start_client_scripts(player);
        let world = World {
            model,
            runtime,
            output,
            player,
        };
        world.no_errors();
        world
    }

    /// Fails if a script raised an error or warned.
    pub fn no_errors(&self) {
        for (level, text) in self.output.borrow().iter() {
            assert_eq!(*level, OutputLevel::Print, "{text}");
        }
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

    pub fn child(&self, parent: InstanceId, name: &str) -> Option<InstanceId> {
        self.model.borrow().find_first_child(parent, name).unwrap()
    }

    pub fn root(&self) -> InstanceId {
        self.child(self.character(), "HumanoidRootPart").unwrap()
    }

    pub fn humanoid(&self) -> InstanceId {
        self.child(self.character(), "Humanoid").unwrap()
    }

    pub fn cframe(&self, id: InstanceId) -> CFrame {
        match self.model.borrow().get(id, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe,
            other => panic!("no CFrame: {other:?}"),
        }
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
                print(track.Animation.Name)
            end
            "#,
        );
        names.sort();
        names
    }
}

pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = length(v);
    [v[0] / l, v[1] / l, v[2] / l]
}
