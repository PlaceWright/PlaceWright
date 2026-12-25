//! A small hand-built class database and a harness shared by the script tests.

pub mod rig;

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{ClassDb, ClassTags, DataModel, InstanceId, PropertyInfo, Value, ValueType};
use placewright_script::{Outcome, OutputLevel, Runtime};

pub const STEP: f64 = 1.0 / 60.0;

/// Gives scripts `shared.fails(words, f, ...)`: calling `f` raises an error with those
/// words in it.
pub const FAILS: &str = r#"
    shared.fails = function(words, f, ...)
        local ok, message = pcall(f, ...)
        assert(not ok, "it should fail with: " .. words)
        assert(string.find(tostring(message), words, 1, true), tostring(message))
    end
"#;

pub fn class_db() -> Rc<ClassDb> {
    let none = ClassTags::default();
    let abstract_class = ClassTags {
        not_creatable: true,
        ..none
    };
    let service = ClassTags {
        service: true,
        not_creatable: true,
        ..none
    };
    let mut b = ClassDb::builder();
    b.add_class("Instance", None, abstract_class)
        .add_class("DataModel", Some("Instance"), abstract_class)
        .add_class("Workspace", Some("Instance"), service)
        .add_class("RunService", Some("Instance"), service)
        .add_class("ServerScriptService", Some("Instance"), service)
        .add_class("Folder", Some("Instance"), none)
        .add_class("BasePart", Some("Instance"), abstract_class)
        .add_class("Part", Some("BasePart"), none)
        .add_class("LuaSourceContainer", Some("Instance"), abstract_class)
        .add_class("Script", Some("LuaSourceContainer"), none)
        .add_class("LocalScript", Some("Script"), none)
        .add_class("ModuleScript", Some("LuaSourceContainer"), none)
        .add_enum(
            "SignalBehavior",
            [
                ("Default", 0),
                ("Immediate", 1),
                ("Deferred", 2),
                ("AncestryDeferred", 3),
            ],
        )
        .add_enum("Material", [("Plastic", 256), ("Wood", 512), ("Neon", 288)])
        .add_enum("PartType", [("Ball", 0), ("Block", 1)])
        .add_property(
            "Instance",
            PropertyInfo::new("Archivable", ValueType::Bool).with_default(Value::Bool(true)),
        )
        .add_property(
            "Workspace",
            PropertyInfo::new("SignalBehavior", ValueType::Enum("SignalBehavior".into()))
                .with_default(Value::enum_item("SignalBehavior", 0)),
        )
        .add_property(
            "Workspace",
            PropertyInfo::new("Gravity", ValueType::Number).with_default(Value::Number(196.2)),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Transparency", ValueType::Number).with_default(Value::Number(0.0)),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Anchored", ValueType::Bool).with_default(Value::Bool(false)),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Size", ValueType::Vector3)
                .with_default(Value::Vector3([4.0, 1.0, 2.0])),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Color", ValueType::Color3).with_default(Value::Color3([0.5; 3])),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Material", ValueType::Enum("Material".into()))
                .with_default(Value::enum_item("Material", 256)),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Mass", ValueType::Number)
                .with_default(Value::Number(5.6))
                .read_only(),
        )
        .add_property("BasePart", {
            let mut hidden = PropertyInfo::new("InternalId", ValueType::Int);
            hidden.tags.not_scriptable = true;
            hidden
        })
        .add_property(
            "LuaSourceContainer",
            PropertyInfo::new("Source", ValueType::String).with_default(Value::string("")),
        )
        .add_property(
            "Script",
            PropertyInfo::new("Enabled", ValueType::Bool).with_default(Value::Bool(true)),
        );
    add_input_and_camera(&mut b);
    Rc::new(b.build())
}

/// The classes, enums and properties the input and camera API stands on.
fn add_input_and_camera(b: &mut placewright_core::ClassDbBuilder) {
    let none = ClassTags::default();
    let service = ClassTags {
        service: true,
        not_creatable: true,
        ..none
    };
    let not_creatable = ClassTags {
        not_creatable: true,
        ..none
    };
    let item = |name: &str, number: u32| Value::enum_item(name, number);
    let of = |name: &str| ValueType::Enum(name.into());
    b.add_class("UserInputService", Some("Instance"), service)
        .add_class("InputObject", Some("Instance"), not_creatable)
        .add_class("Camera", Some("Instance"), none)
        .add_enum(
            "KeyCode",
            [
                ("None", 0),
                ("Unknown", 0),
                ("Space", 32),
                ("A", 97),
                ("D", 100),
                ("S", 115),
                ("W", 119),
                ("LeftShift", 304),
            ],
        )
        .add_enum(
            "UserInputType",
            [
                ("MouseButton1", 0),
                ("MouseButton2", 1),
                ("MouseButton3", 2),
                ("MouseWheel", 3),
                ("MouseMovement", 4),
                ("Keyboard", 8),
                ("None", 22),
            ],
        )
        .add_enum(
            "UserInputState",
            [
                ("Begin", 0),
                ("Change", 1),
                ("End", 2),
                ("Cancel", 3),
                ("None", 4),
            ],
        )
        .add_enum(
            "MouseBehavior",
            [
                ("Default", 0),
                ("LockCenter", 1),
                ("LockCurrentPosition", 2),
            ],
        )
        .add_enum(
            "CameraType",
            [("Fixed", 0), ("Custom", 5), ("Scriptable", 6)],
        )
        .add_enum(
            "RenderPriority",
            [
                ("First", 0),
                ("Input", 100),
                ("Camera", 200),
                ("Character", 300),
                ("Last", 2000),
            ],
        )
        .add_property(
            "UserInputService",
            PropertyInfo::new("MouseBehavior", of("MouseBehavior"))
                .with_default(item("MouseBehavior", 0)),
        )
        .add_property(
            "UserInputService",
            PropertyInfo::new("MouseIconEnabled", ValueType::Bool).with_default(Value::Bool(true)),
        )
        .add_property(
            "InputObject",
            PropertyInfo::new("KeyCode", of("KeyCode")).with_default(item("KeyCode", 0)),
        )
        .add_property(
            "InputObject",
            PropertyInfo::new("UserInputType", of("UserInputType"))
                .with_default(item("UserInputType", 22)),
        )
        .add_property(
            "InputObject",
            PropertyInfo::new("UserInputState", of("UserInputState"))
                .with_default(item("UserInputState", 4)),
        )
        .add_property(
            "InputObject",
            PropertyInfo::new("Position", ValueType::Vector3)
                .with_default(Value::Vector3([0.0; 3])),
        )
        .add_property(
            "InputObject",
            PropertyInfo::new("Delta", ValueType::Vector3).with_default(Value::Vector3([0.0; 3])),
        )
        .add_property(
            "Workspace",
            PropertyInfo::new("CurrentCamera", ValueType::Instance)
                .with_default(Value::Instance(None)),
        )
        .add_property(
            "Camera",
            PropertyInfo::new("CFrame", ValueType::CFrame)
                .with_default(Value::CFrame(CFrame::from_position([0.0, 20.0, 20.0]))),
        )
        .add_property(
            "Camera",
            PropertyInfo::new("Focus", ValueType::CFrame)
                .with_default(Value::CFrame(CFrame::from_position([0.0, 0.0, -5.0]))),
        )
        .add_property(
            "Camera",
            PropertyInfo::new("FieldOfView", ValueType::Number).with_default(Value::Number(70.0)),
        )
        .add_property(
            "Camera",
            PropertyInfo::new("CameraType", of("CameraType")).with_default(item("CameraType", 0)),
        )
        .add_property(
            "Camera",
            PropertyInfo::new("CameraSubject", ValueType::Instance)
                .with_default(Value::Instance(None)),
        )
        .add_property(
            "Camera",
            PropertyInfo::new("ViewportSize", ValueType::Vector2)
                .with_default(Value::Vector2([1.0, 1.0]))
                .read_only(),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("CFrame", ValueType::CFrame)
                .with_default(Value::CFrame(CFrame::IDENTITY)),
        );
}

/// A tree, a runtime over it, and everything the runtime sent to its sink.
pub struct World {
    pub model: Rc<RefCell<DataModel>>,
    pub runtime: Runtime,
    pub output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
}

impl World {
    /// A world in deferred mode, with Workspace, RunService and ServerScriptService.
    pub fn new() -> World {
        Self::with_behavior("Deferred")
    }

    /// A world in immediate mode.
    pub fn immediate() -> World {
        Self::with_behavior("Immediate")
    }

    /// A world in deferred mode over the bundled class data: every class, property
    /// and enum there is.
    pub fn real() -> World {
        Self::real_with("Deferred")
    }

    /// The same in the mode named.
    pub fn real_with(behavior: &str) -> World {
        thread_local! {
            static CLASSES: Rc<ClassDb> = Rc::new(placewright_classdata::class_db());
        }
        Self::over(CLASSES.with(Rc::clone), behavior)
    }

    pub fn with_behavior(behavior: &str) -> World {
        Self::over(class_db(), behavior)
    }

    fn over(classes: Rc<ClassDb>, behavior: &str) -> World {
        let number = classes
            .enum_item("SignalBehavior", behavior)
            .expect("a known behaviour")
            .value;
        let mut model = DataModel::new(classes);
        {
            let workspace = model.create_service("Workspace").unwrap();
            model.create_service("RunService").unwrap();
            model.create_service("ServerScriptService").unwrap();
            model
                .set(
                    workspace,
                    "SignalBehavior",
                    Value::enum_item("SignalBehavior", number),
                )
                .unwrap();
            model.take_pending();
        }
        Self::on(model)
    }

    /// A runtime over a tree a test made.
    pub fn on(model: DataModel) -> World {
        let model = Rc::new(RefCell::new(model));
        let output = Rc::new(RefCell::new(Vec::new()));
        let sink = output.clone();
        let runtime = Runtime::new(model.clone(), move |level: OutputLevel, text: &str| {
            sink.borrow_mut().push((level, text.to_owned()));
        })
        .expect("the runtime starts");
        World {
            model,
            runtime,
            output,
        }
    }

    /// A world over the bundled class data in which someone plays: the local player, with
    /// a `PlayerGui` and a character of one part. The picture is 800 by 600 pixels.
    pub fn played() -> World {
        let world = Self::real();
        let player = {
            let players = world.service("Players");
            let workspace = world.service("Workspace");
            let mut model = world.model.borrow_mut();
            let player = model.create_unchecked("Player").unwrap();
            let gui = model.create_unchecked("PlayerGui").unwrap();
            model.set_parent(gui, Some(player)).unwrap();
            model.set_parent(player, Some(players)).unwrap();
            let character = model.create("Model").unwrap();
            for class in ["Humanoid", "Part"] {
                let part = model.create(class).unwrap();
                model.set_parent(part, Some(character)).unwrap();
            }
            model.set_parent(character, Some(workspace)).unwrap();
            for (id, name, to) in [
                (player, "Character", character),
                (players, "LocalPlayer", player),
            ] {
                let to = Value::Instance(Some(to));
                model.set_unchecked(id, name, to).unwrap();
            }
            model.take_pending();
            player
        };
        world.runtime.start_client_scripts(player);
        world.runtime.set_viewport_size([800.0, 600.0]);
        world.runtime.render_step(STEP);
        world
    }

    /// Runs one frame with these events in it.
    pub fn frame(&self, events: &[placewright_script::InputEvent]) {
        for event in events {
            self.runtime.push_input(*event);
        }
        self.runtime.render_step(STEP);
    }

    /// The service of a class, made if there is none.
    pub fn service(&self, class: &str) -> InstanceId {
        self.model
            .borrow_mut()
            .create_service(class)
            .expect("the class is a service")
    }

    /// Creates an instance of `class` named `name` under `parent`, without events.
    pub fn add(&self, class: &str, name: &str, parent: InstanceId) -> InstanceId {
        let mut model = self.model.borrow_mut();
        let id = model.create(class).unwrap();
        model.set(id, "Name", Value::string(name)).unwrap();
        model.set_parent(id, Some(parent)).unwrap();
        model.take_pending();
        id
    }

    /// Creates a script of `class` with `source` under `parent`.
    pub fn add_script(
        &self,
        class: &str,
        name: &str,
        parent: InstanceId,
        source: &str,
    ) -> InstanceId {
        let id = self.add(class, name, parent);
        let mut model = self.model.borrow_mut();
        model.set(id, "Source", Value::string(source)).unwrap();
        model.take_pending();
        id
    }

    pub fn run(&self, source: &str) -> Outcome {
        self.runtime.run_source("test", source)
    }

    /// Runs `source` and gives what it printed. Fails the test on any error.
    #[track_caller]
    pub fn printed(&self, source: &str) -> Vec<String> {
        self.clear();
        self.run(source);
        self.assert_no_errors();
        self.lines()
    }

    /// Runs `source` and checks that it printed just that.
    #[track_caller]
    pub fn prints(&self, source: &str, expected: &[&str]) {
        self.prints_in(0, source, expected);
    }

    /// The same, for a script given some steps to end in.
    #[track_caller]
    pub fn prints_in(&self, steps: usize, source: &str, expected: &[&str]) {
        self.clear();
        self.run(source);
        self.steps(steps);
        self.assert_no_errors();
        assert_eq!(self.lines(), expected);
    }

    /// Runs each expression in a protected call and compares its error's message.
    #[track_caller]
    pub fn refuses(&self, cases: &[(&str, &str)]) {
        for (source, message) in cases {
            let run = format!(
                "local ok, e = pcall(function() local _ = {source} end) print(ok, (e or ''))"
            );
            let printed = self.printed(&run);
            assert_eq!(printed, [format!("false test:1: {message}")], "{source}");
        }
    }

    pub fn steps(&self, count: usize) {
        for _ in 0..count {
            self.runtime.step(STEP);
        }
    }

    /// Every message so far, as text, in order.
    pub fn lines(&self) -> Vec<String> {
        self.output
            .borrow()
            .iter()
            .map(|(_, text)| text.clone())
            .collect()
    }

    /// The messages of one level.
    pub fn of(&self, level: OutputLevel) -> Vec<String> {
        self.output
            .borrow()
            .iter()
            .filter(|(l, _)| *l == level)
            .map(|(_, text)| text.clone())
            .collect()
    }

    pub fn errors(&self) -> Vec<String> {
        self.of(OutputLevel::Error)
    }

    /// Fails the test if any error reached the sink.
    pub fn assert_no_errors(&self) {
        assert_eq!(self.errors(), Vec::<String>::new());
    }

    pub fn clear(&self) {
        self.output.borrow_mut().clear();
    }
}
