//! What a player reaches for in the world, from the window of the client to the server:
//! click detectors, proximity prompts and drag detectors.

use placewright_core::input::{PadButton, PadKind, TouchPhase};
use placewright_core::Signal;
use placewright_interact::Functions;
use placewright_script::{InputEvent, Key, MouseButton};

use super::*;

const DT: f64 = 1.0 / 60.0;

type Told = Rc<RefCell<Vec<String>>>;

/// Keeps the names of the signals an instance fires, with the numbers and names in them.
fn told(model: &Rc<RefCell<DataModel>>, id: InstanceId, signals: &[&'static str]) -> Told {
    let told = Told::default();
    for signal in signals.iter().copied() {
        let (told, of) = (Rc::clone(&told), Rc::downgrade(model));
        let hear = move |args: &[Value]| {
            let of = of.upgrade().unwrap();
            let names = args.iter().filter_map(|arg| match arg {
                Value::Instance(Some(id)) => Some(of.borrow().name(*id).unwrap().to_string()),
                Value::Enum(item) => Some(item.value.to_string()),
                Value::Bool(is) => Some(is.to_string()),
                _ => None,
            });
            let all: Vec<String> = std::iter::once(signal.to_owned()).chain(names).collect();
            told.borrow_mut().push(all.join(" "));
        };
        let mut model = model.borrow_mut();
        model
            .connect(id, Signal::named(signal), Rc::new(hear))
            .unwrap();
    }
    told
}

/// A pair with a part before the camera, which looks straight at it from the front, and
/// something in the part. The character stands on the baseplate by it.
struct Scene {
    pair: Pair,
    /// The class of what is in the part.
    class: &'static str,
}

impl Scene {
    fn new(class: &'static str, properties: &[(&str, Value)]) -> Scene {
        Scene::with(class, true, properties)
    }

    fn with(class: &'static str, anchored: bool, properties: &[(&str, Value)]) -> Scene {
        let mut model = place();
        let workspace = model.service("Workspace").unwrap();
        // Out of the camera's way.
        let spawn = model.find_first_child(workspace, "SpawnLocation");
        let aside = Value::Vector3([8.0, 0.5, 0.0]);
        model
            .set(spawn.unwrap().unwrap(), "Position", aside)
            .unwrap();
        let part = model.create("Part").unwrap();
        for (name, value) in [
            ("Name", Value::string("Lever")),
            ("Anchored", Value::Bool(anchored)),
            ("Size", Value::Vector3([4.0; 3])),
            ("Position", Value::Vector3([0.0, 6.0, -8.0])),
        ] {
            model.set(part, name, value).unwrap();
        }
        model.set_parent(part, Some(workspace)).unwrap();
        let inside = model.create(class).unwrap();
        for (name, value) in properties {
            model.set(inside, name, value.clone()).unwrap();
        }
        model.set_parent(inside, Some(part)).unwrap();
        let mut pair = Pair::over(model, |connection| Box::new(connection));
        pair.join();
        pair.client.runtime.set_viewport_size([800.0, 600.0]);
        pair.client.start_scripts(Wanted::ALL).unwrap();
        let mut scene = Scene { pair, class };
        scene.frames(3);
        scene.look_from([0.0, 6.0, 12.0]);
        scene
    }

    /// Has the camera stand somewhere and look along -Z.
    fn look_from(&mut self, [x, y, z]: [f32; 3]) {
        self.pair.client.runtime.run_source(
            "camera",
            &format!(
                "workspace.CurrentCamera.CameraType = Enum.CameraType.Scriptable
                workspace.CurrentCamera.CFrame = CFrame.new({x}, {y}, {z})"
            ),
        );
        self.frames(2);
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.pair.server.pump_steps(1);
            self.pair.client.frame(1, DT).unwrap();
        }
    }

    fn push(&mut self, events: &[InputEvent]) {
        for event in events {
            self.pair.client.runtime.push_input(*event);
        }
        self.frames(1);
    }

    fn move_to(&mut self, position: [f32; 2]) {
        self.push(&[InputEvent::MouseMove {
            position,
            delta: [0.0; 2],
        }]);
    }

    fn server(&self) -> &Rc<RefCell<DataModel>> {
        self.pair.server.runtime().model()
    }

    fn client(&self) -> &Rc<RefCell<DataModel>> {
        self.pair.client.runtime.model()
    }

    fn lever(model: &Rc<RefCell<DataModel>>) -> InstanceId {
        let model = model.borrow();
        let workspace = model.service("Workspace").unwrap();
        model.find_first_child(workspace, "Lever").unwrap().unwrap()
    }

    fn inside(&self, model: &Rc<RefCell<DataModel>>) -> InstanceId {
        let lever = Scene::lever(model);
        let model = model.borrow();
        model.find_first_child(lever, self.class).unwrap().unwrap()
    }

    /// What is told of the part's detector or prompt on each side.
    fn told(&self, signals: &[&'static str]) -> [Told; 2] {
        [self.server(), self.client()].map(|model| told(model, self.inside(model), signals))
    }

    fn at(&self, model: &Rc<RefCell<DataModel>>) -> [f32; 3] {
        let lever = Scene::lever(model);
        let frame = model.borrow().read(lever).cframe("CFrame");
        frame.unwrap().position
    }

    fn set(&self, property: &str, value: Value) {
        let inside = self.inside(self.server());
        let mut model = self.server().borrow_mut();
        model.set(inside, property, value).unwrap();
    }
}

fn near(a: [f32; 3], b: [f32; 3], by: f32) {
    let off = [0, 1, 2].map(|i| (a[i] - b[i]).abs());
    assert!(off.iter().all(|off| *off <= by), "{a:?} is not {b:?}");
}

const MIDDLE: [f32; 2] = [400.0, 300.0];
const AWAY: [f32; 2] = [40.0, 40.0];
const DOWN: InputEvent = InputEvent::MouseButtonDown(MouseButton::Left);
const UP: InputEvent = InputEvent::MouseButtonUp(MouseButton::Left);

const CLICKS: &[&str] = &[
    "MouseClick",
    "RightMouseClick",
    "MouseHoverEnter",
    "MouseHoverLeave",
];

#[test]
fn a_detector_tells_both_sides_of_hovers_and_of_clicks_of_both_buttons() {
    let mut scene = Scene::new("ClickDetector", &[]);
    let told = scene.told(CLICKS);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.push(&[UP]);
    scene.push(&[InputEvent::MouseButtonDown(MouseButton::Right)]);
    scene.push(&[InputEvent::MouseButtonUp(MouseButton::Right)]);
    // Let go elsewhere, it is no click.
    scene.push(&[DOWN]);
    scene.move_to(AWAY);
    scene.push(&[UP]);
    scene.frames(3);
    for told in told {
        let expected = [
            "MouseHoverEnter Ada",
            "MouseClick Ada",
            "RightMouseClick Ada",
            "MouseHoverLeave Ada",
        ];
        assert_eq!(*told.borrow(), expected);
    }
}

#[test]
fn a_detector_out_of_reach_or_under_the_interface_tells_nothing() {
    let mut scene = Scene::new("ClickDetector", &[("MaxActivationDistance", 3.0.into())]);
    let [server, client] = scene.told(CLICKS);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.push(&[UP]);
    // A client that says otherwise is not believed: the word is taken from it no farther
    // than its character may have gone since.
    let says = |scene: &mut Scene| {
        let detector = scene.inside(scene.client());
        let player = scene.pair.client.local_player().unwrap();
        let word = placewright_core::word::Word {
            what: placewright_core::word::INTERACT + 2,
            about: Some(detector),
            details: Default::default(),
        };
        placewright_core::word::say(&scene.client().borrow(), player, word);
        scene.frames(3);
    };
    says(&mut scene);
    assert_eq!(server.borrow().len(), 1);
    scene.set("MaxActivationDistance", Value::Number(0.0));
    scene.pair.server.run_source(
        "far",
        "game.Players.Ada.Character:PivotTo(CFrame.new(100, 5, 0))",
    );
    scene.frames(10);
    says(&mut scene);
    assert_eq!(server.borrow().len(), 1);
    assert!(client.borrow().is_empty());

    let mut scene = Scene::new("ClickDetector", &[]);
    let [server, _] = scene.told(CLICKS);
    scene.pair.client.runtime.run_source(
        "cover",
        "local gui = Instance.new('ScreenGui', game.Players.LocalPlayer.PlayerGui)
        local button = Instance.new('TextButton', gui)
        button.Size = UDim2.fromScale(1, 1)",
    );
    scene.frames(2);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.push(&[UP]);
    scene.frames(2);
    assert!(server.borrow().is_empty(), "{server:?}");
}

#[test]
fn a_finger_clicks_by_a_tap_and_a_gamepad_by_the_middle_of_the_window() {
    let mut scene = Scene::new("ClickDetector", &[]);
    let [server, _] = scene.told(CLICKS);
    let touch = |phase| InputEvent::Touch {
        id: 1,
        phase,
        position: MIDDLE,
    };
    scene.push(&[touch(TouchPhase::Began)]);
    scene.push(&[touch(TouchPhase::Ended)]);
    scene.frames(3);
    assert_eq!(*server.borrow(), ["MouseClick Ada"]);
    server.borrow_mut().clear();

    let pad = |button, value| InputEvent::PadButton {
        pad: 0,
        button,
        value,
    };
    scene.push(&[InputEvent::PadConnected {
        pad: 0,
        kind: PadKind::default(),
        rumble: false,
    }]);
    scene.push(&[pad(PadButton::R2, 1.0)]);
    scene.frames(1);
    scene.push(&[pad(PadButton::R2, 0.0)]);
    scene.push(&[pad(PadButton::R2, 1.0)]);
    scene.push(&[pad(PadButton::R2, 0.0)]);
    scene.frames(3);
    let clicks = server.borrow();
    assert!(
        clicks.contains(&"MouseHoverEnter Ada".to_owned()),
        "{clicks:?}"
    );
    assert!(clicks.contains(&"MouseClick Ada".to_owned()), "{clicks:?}");
}

#[test]
fn the_pointer_wears_a_hand_or_the_detectors_own_image() {
    let mut scene = Scene::new("DragDetector", &[]);
    let icon = |scene: &Scene| placewright_view::WorldView::icon(&scene.pair.client);
    assert_eq!(icon(&scene), "");
    scene.move_to(MIDDLE);
    assert_eq!(icon(&scene), "placewright://cursors/hand");
    scene.set("CursorIcon", Value::string("rbxassetid://1"));
    scene.set("ActivatedCursorIcon", Value::string("rbxassetid://2"));
    scene.frames(3);
    assert_eq!(icon(&scene), "rbxassetid://1");
    scene.push(&[DOWN]);
    assert_eq!(icon(&scene), "rbxassetid://2");
    scene.push(&[UP]);
    scene.move_to(AWAY);
    assert_eq!(icon(&scene), "");
}

// ----- Prompts -----

const PROMPTED: &[&str] = &[
    "Triggered",
    "TriggerEnded",
    "PromptButtonHoldBegan",
    "PromptButtonHoldEnded",
    "PromptShown",
    "PromptHidden",
    "IndicatorShown",
    "IndicatorHidden",
];

/// The prompt cards the client shows, by the words on them.
fn cards(scene: &Scene) -> Vec<Vec<String>> {
    let model = scene.client().borrow();
    let core = model.service("CoreGui").unwrap();
    let cards = model.children(core).unwrap().into_iter();
    let cards = cards.filter(|card| &*model.name(*card).unwrap() == "Prompt");
    cards
        .map(|card| {
            let all = model.descendants(card).unwrap().into_iter();
            let texts = all.filter(|id| model.read(*id).flag("Visible", false));
            let texts = texts.filter_map(|id| model.read(id).text("Text"));
            texts
                .map(|text| text.to_string())
                .filter(|text| !text.is_empty())
                .collect()
        })
        .collect()
}

#[test]
fn a_prompt_shows_near_it_and_its_key_triggers_it_on_both_sides() {
    let mut scene = Scene::new(
        "ProximityPrompt",
        &[
            ("MaxActivationDistance", 20.0.into()),
            ("ActionText", "Open".into()),
            ("ObjectText", "Door".into()),
        ],
    );
    assert_eq!(cards(&scene), [["E", "Door", "Open"]]);
    let [server, client] = scene.told(PROMPTED);
    scene.push(&[InputEvent::KeyDown(Key::E)]);
    scene.frames(2);
    scene.push(&[InputEvent::KeyUp(Key::E)]);
    scene.frames(3);
    for told in [&server, &client] {
        assert_eq!(*told.borrow(), ["Triggered Ada", "TriggerEnded Ada"]);
    }
    // Something before it hides it, and so does turning it off.
    scene.look_from([0.0, 6.0, -30.0]);
    assert!(cards(&scene).is_empty());
    scene.look_from([0.0, 6.0, 12.0]);
    assert_eq!(cards(&scene).len(), 1);
    scene.set("Enabled", Value::Bool(false));
    scene.frames(3);
    assert!(cards(&scene).is_empty());
    let last = client.borrow().last().cloned();
    assert_eq!(last.as_deref(), Some("PromptHidden"));
    // A prompt that is not near tells of itself only as far as it says.
    scene.set("Enabled", Value::Bool(true));
    scene.set("MaxActivationDistance", Value::Number(2.0));
    scene.set("MaxIndicatorDistance", Value::Number(50.0));
    scene.frames(3);
    let last = client.borrow().last().cloned();
    assert_eq!(last.as_deref(), Some("IndicatorShown"));
    assert_eq!(cards(&scene), [Vec::<String>::new()]);
}

#[test]
fn a_prompt_held_for_its_time_is_triggered_and_one_let_go_before_is_not() {
    let mut scene = Scene::new(
        "ProximityPrompt",
        &[
            ("MaxActivationDistance", 20.0.into()),
            ("HoldDuration", 1.0.into()),
        ],
    );
    let [server, _] = scene.told(PROMPTED);
    scene.push(&[InputEvent::KeyDown(Key::E)]);
    scene.frames(20);
    scene.push(&[InputEvent::KeyUp(Key::E)]);
    scene.frames(3);
    let begun = ["PromptButtonHoldBegan Ada", "PromptButtonHoldEnded Ada"];
    assert_eq!(*server.borrow(), begun);
    server.borrow_mut().clear();
    scene.push(&[InputEvent::KeyDown(Key::E)]);
    scene.frames(70);
    assert_eq!(*server.borrow(), [begun[0], "Triggered Ada"]);
    scene.push(&[InputEvent::KeyUp(Key::E)]);
    scene.frames(3);
    let whole = [begun[0], "Triggered Ada", begun[1], "TriggerEnded Ada"];
    assert_eq!(*server.borrow(), whole);
    // A script may hold it too, and the server takes no word of a hold that was not.
    server.borrow_mut().clear();
    let prompt = scene.inside(scene.client());
    placewright_interact::input_hold_begin(&scene.client().borrow(), prompt);
    scene.frames(70);
    placewright_interact::input_hold_end(&scene.client().borrow(), prompt);
    scene.frames(3);
    assert_eq!(*server.borrow(), whole);
    server.borrow_mut().clear();
    let word = placewright_core::word::Word {
        what: placewright_core::word::INTERACT + 6,
        about: Some(prompt),
        details: Default::default(),
    };
    let player = scene.pair.client.local_player().unwrap();
    placewright_core::word::say(&scene.client().borrow(), player, word);
    scene.frames(3);
    assert!(server.borrow().is_empty());
}

#[test]
fn a_prompt_is_pressed_where_it_shows_unless_it_says_not_to() {
    let mut scene = Scene::new("ProximityPrompt", &[("MaxActivationDistance", 20.0.into())]);
    let [server, _] = scene.told(PROMPTED);
    scene.frames(3);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.push(&[UP]);
    scene.frames(3);
    assert_eq!(*server.borrow(), ["Triggered Ada", "TriggerEnded Ada"]);
    scene.set("ClickablePrompt", Value::Bool(false));
    scene.frames(5);
    scene.push(&[DOWN]);
    scene.push(&[UP]);
    scene.frames(3);
    assert_eq!(server.borrow().len(), 2);
    // One of a look of its own shows none.
    scene.set("Style", Value::enum_item("ProximityPromptStyle", 1));
    scene.set("Enabled", Value::Bool(false));
    scene.frames(3);
    scene.set("Enabled", Value::Bool(true));
    scene.frames(3);
    assert!(cards(&scene).is_empty());
}

// ----- Drags -----

const DRAGGED: &[&str] = &["DragStart", "DragContinue", "DragEnd"];

fn style(number: u32) -> (&'static str, Value) {
    (
        "DragStyle",
        Value::enum_item("DragDetectorDragStyle", number),
    )
}

fn response(number: u32) -> (&'static str, Value) {
    let item = Value::enum_item("DragDetectorResponseStyle", number);
    ("ResponseStyle", item)
}

/// How many pixels a stud is at the front of the part, 18 studs before the camera.
fn pixels_per_stud() -> f32 {
    300.0 / (18.0 * 35.0_f32.to_radians().tan())
}

fn beside(studs: [f32; 2]) -> [f32; 2] {
    let by = pixels_per_stud();
    [MIDDLE[0] + studs[0] * by, MIDDLE[1] - studs[1] * by]
}

#[test]
fn an_anchored_part_is_dragged_along_its_line_within_its_limits() {
    let limits = [
        ("MinDragTranslation", Value::Vector3([0.0, -1.0, 0.0])),
        ("MaxDragTranslation", Value::Vector3([0.0, 3.0, 0.0])),
    ];
    let mut scene = Scene::new("DragDetector", &[&[style(0)], &limits[..]].concat());
    let [server, client] = scene.told(DRAGGED);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.move_to(beside([0.0, 2.0]));
    scene.frames(4);
    near(scene.at(scene.server()), [0.0, 8.0, -8.0], 0.05);
    near(scene.at(scene.client()), [0.0, 8.0, -8.0], 0.05);
    scene.move_to(beside([0.0, 5.0]));
    scene.frames(4);
    near(scene.at(scene.server()), [0.0, 9.0, -8.0], 0.05);
    let detector = scene.inside(scene.server());
    let frame = scene.server().borrow().read(detector).cframe("DragFrame");
    near(frame.unwrap().position, [0.0, 3.0, 0.0], 0.05);
    scene.push(&[UP]);
    scene.move_to(AWAY);
    scene.frames(3);
    near(scene.at(scene.server()), [0.0, 9.0, -8.0], 0.05);
    let whole = [
        "DragStart Ada Lever false",
        "DragContinue Ada false",
        "DragContinue Ada false",
        "DragEnd Ada",
    ];
    assert_eq!(*server.borrow(), whole);
    assert_eq!(*client.borrow(), whole);
}

#[test]
fn a_loose_part_is_held_still_while_dragged_and_falls_when_let_go() {
    let mut scene = Scene::with("DragDetector", false, &[style(4), response(0)]);
    scene.frames(60);
    let rests = scene.at(scene.server());
    scene.look_from([0.0, rests[1], 12.0]);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.move_to(beside([0.0, 4.0]));
    scene.frames(60);
    near(
        scene.at(scene.server()),
        [rests[0], rests[1] + 4.0, rests[2]],
        0.1,
    );
    let lever = Scene::lever(scene.server());
    assert!(scene.server().borrow().read(lever).flag("Anchored", false));
    scene.push(&[UP]);
    scene.frames(90);
    assert!(!scene.server().borrow().read(lever).flag("Anchored", true));
    near(scene.at(scene.server()), rests, 0.2);
}

#[test]
fn a_physical_response_pushes_a_loose_part_where_the_cursor_is() {
    for by_middle in [false, true] {
        let mut scene = Scene::with(
            "DragDetector",
            false,
            &[
                style(4),
                response(1),
                ("ApplyAtCenterOfMass", Value::Bool(by_middle)),
                // Its weight at the corner would swing it otherwise.
                ("MaxTorque", 1e6.into()),
            ],
        );
        scene.frames(60);
        let rests = scene.at(scene.server());
        scene.look_from([0.0, rests[1], 12.0]);
        // Held by its corner, so that a push there would also turn it.
        scene.move_to(beside([1.5, 1.5]));
        scene.push(&[DOWN]);
        scene.move_to(beside([4.5, 6.5]));
        scene.frames(90);
        let lifted = [rests[0] + 3.0, rests[1] + 5.0, rests[2]];
        near(scene.at(scene.server()), lifted, 0.3);
        let lever = Scene::lever(scene.server());
        assert!(!scene.server().borrow().read(lever).flag("Anchored", true));
        scene.push(&[UP]);
        scene.frames(90);
        let fallen = scene.at(scene.server());
        near(fallen, [lifted[0], rests[1], lifted[2]], 0.6);
    }
    // One too weak for its weight lifts nothing.
    let weak = [style(4), response(1), ("MaxForce", 100.0.into())];
    let mut scene = Scene::with("DragDetector", false, &weak);
    scene.frames(60);
    let rests = scene.at(scene.server());
    scene.look_from([0.0, rests[1], 12.0]);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.move_to(beside([0.0, 6.0]));
    scene.frames(60);
    near(scene.at(scene.server()), rests, 0.2);
}

#[test]
fn a_drag_that_runs_locally_moves_nothing_on_the_server() {
    let mut scene = Scene::new(
        "DragDetector",
        &[style(0), ("RunLocally", Value::Bool(true))],
    );
    let [server, client] = scene.told(DRAGGED);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.move_to(beside([0.0, 2.0]));
    scene.frames(4);
    scene.push(&[UP]);
    scene.frames(4);
    near(scene.at(scene.client()), [0.0, 8.0, -8.0], 0.05);
    near(scene.at(scene.server()), [0.0, 6.0, -8.0], 0.0);
    assert!(server.borrow().is_empty());
    assert_eq!(client.borrow().len(), 3);
}

#[test]
fn a_scripts_functions_bend_a_drag_and_say_who_may() {
    let mut scene = Scene::new("DragDetector", &[style(0)]);
    let detector = scene.inside(scene.server());
    let functions = Functions::of(&scene.server().borrow(), detector);
    // Those of a lower priority first: up by one, and then twice as far.
    let double = functions.add_constraint(
        2,
        Rc::new(|frame| frame.with_position(frame.position.map(|n| n * 2.0))),
    );
    functions.add_constraint(
        1,
        Rc::new(|frame| {
            let [x, y, z] = frame.position;
            frame.with_position([x, y + 1.0, z])
        }),
    );
    let drag = |scene: &mut Scene| {
        scene.move_to(MIDDLE);
        scene.push(&[DOWN]);
        scene.move_to(beside([0.0, 1.0]));
        scene.frames(3);
        scene.push(&[UP]);
        scene.frames(3);
    };
    drag(&mut scene);
    near(scene.at(scene.server()), [0.0, 10.0, -8.0], 0.1);
    functions.remove_constraint(double);

    let policy = |n| Value::enum_item("DragDetectorPermissionPolicy", n);
    scene.look_from([0.0, 10.0, 12.0]);
    for (number, moves) in [(0, false), (2, false), (1, true)] {
        scene.set("PermissionPolicy", policy(number));
        functions.set_permit(Some(Rc::new(|_, _| false)));
        scene.frames(3);
        let before = scene.at(scene.server());
        drag(&mut scene);
        let after = scene.at(scene.server());
        assert_eq!(before != after, moves, "policy {number}");
    }
    // The style of a script's own.
    scene.set("DragStyle", style(7).1);
    functions.set_style(Some(Rc::new(|_| {
        Some(CFrame::from_position([1.0, 11.0, -8.0]))
    })));
    scene.frames(3);
    drag(&mut scene);
    near(scene.at(scene.server()), [1.0, 12.0, -8.0], 0.1);
}

#[test]
fn a_finger_drags_and_a_held_key_chooses_the_other_way() {
    let mut scene = Scene::new("DragDetector", &[style(3)]);
    let touch = |phase, position| InputEvent::Touch {
        id: 1,
        phase,
        position,
    };
    scene.push(&[touch(TouchPhase::Began, MIDDLE)]);
    scene.push(&[touch(TouchPhase::Moved, beside([0.0, 2.0]))]);
    scene.frames(3);
    scene.push(&[touch(TouchPhase::Ended, beside([0.0, 2.0]))]);
    scene.frames(3);
    near(scene.at(scene.server()), [0.0, 8.0, -8.0], 0.1);

    // From above, with the key held, it goes along the floor and not up.
    scene.pair.client.runtime.run_source(
        "above",
        "workspace.CurrentCamera.CFrame = CFrame.lookAt(Vector3.new(0, 28, -8), Vector3.new(0, 0, -8), Vector3.zAxis)",
    );
    scene.frames(2);
    scene.move_to(MIDDLE);
    scene.push(&[InputEvent::KeyDown(Key::LeftControl)]);
    scene.push(&[DOWN]);
    scene.move_to([MIDDLE[0] + 60.0, MIDDLE[1]]);
    scene.frames(3);
    let at = scene.at(scene.server());
    assert!(at[0].abs() > 1.0 && (at[1] - 8.0).abs() < 0.1, "{at:?}");
}

/// Runs a script on a side with the part's detector or prompt as `it`.
fn script(runtime: &placewright_script::Runtime, class: &str, source: &str) {
    let it = format!("local it = workspace.Lever.{class}\n{source}");
    runtime.run_source("test", &it);
}

#[test]
fn a_script_hears_clicks_and_hovers_on_both_sides() {
    let mut scene = Scene::new("ClickDetector", &[]);
    let hears =
        "for _, name in {'MouseClick', 'RightMouseClick', 'MouseHoverEnter', 'MouseHoverLeave'} do
            it[name]:Connect(function(player) print(name, player) end)
        end
        it.mouseClick:Connect(function(player) print('older', player) end)";
    script(scene.pair.server.runtime(), "ClickDetector", hears);
    script(&scene.pair.client.runtime, "ClickDetector", hears);
    scene.move_to(MIDDLE);
    scene.push(&[DOWN]);
    scene.push(&[UP]);
    scene.move_to(AWAY);
    scene.frames(3);
    let words = ["Mouse", "Right", "older"];
    for printed in [scene.pair.printed(), scene.pair.server_printed()] {
        let mut told = lines_of(&printed, &words);
        told[1..3].sort();
        let expected = [
            "MouseHoverEnter Ada",
            "MouseClick Ada",
            "older Ada",
            "MouseHoverLeave Ada",
        ];
        assert_eq!(told, expected, "{printed:?}");
    }
}

#[test]
fn a_script_hears_a_prompt_and_its_service_and_holds_it() {
    let mut scene = Scene::new("ProximityPrompt", &[("MaxActivationDistance", 20.0.into())]);
    let hears = "local service = game:GetService('ProximityPromptService')
        for _, name in {'Triggered', 'TriggerEnded', 'PromptShown', 'PromptHidden',
            'PromptButtonHoldBegan', 'PromptButtonHoldEnded', 'IndicatorShown', 'IndicatorHidden'} do
            it[name]:Connect(function(given) print('prompt', name, given) end)
            local of = if name:find('^Trigger') then 'Prompt' .. name else name
            service[of]:Connect(function(prompt, given) print('service', of, prompt == it, given) end)
        end";
    script(scene.pair.server.runtime(), "ProximityPrompt", hears);
    script(
        &scene.pair.client.runtime,
        "ProximityPrompt",
        &format!("{hears} it.Enabled = false task.wait(0.1) it.Enabled = true task.wait(0.1) it:InputHoldBegin() task.wait(0.1) it:InputHoldEnd()"),
    );
    scene.frames(40);
    let server = lines_of(&scene.pair.server_printed(), &["prompt", "service"]);
    let heard = [
        "prompt Triggered Ada",
        "service PromptTriggered true Ada",
        "prompt TriggerEnded Ada",
        "service PromptTriggerEnded true Ada",
    ];
    assert_eq!(server, heard);
    let client = lines_of(&scene.pair.printed(), &["prompt", "service"]);
    assert!(client.ends_with(&heard.map(str::to_owned)), "{client:?}");
    assert!(client.contains(&"prompt PromptHidden nil".to_owned()));
    let shown = client.iter().find(|l| l.starts_with("service PromptShown"));
    assert!(shown.unwrap().starts_with("service PromptShown true Enum."));
}

#[test]
fn a_script_bends_a_drag_and_lets_go_of_its_hold_on_it() {
    let mut scene = Scene::new("DragDetector", &[response(0), style(0)]);
    let line = "it.Orientation = Vector3.zero
        local held = it:AddConstraintFunction(1, function(frame)
            return CFrame.new(math.round(frame.X / 5) * 5, frame.Y, frame.Z)
        end)
        it.DragStart:Connect(function(player, ray, view, hit, part, vr, switched)
            print('start', player, typeof(ray), typeof(view), typeof(hit), part, vr, switched)
        end)
        it.DragContinue:Once(function(player, ray, view, vr, switched)
            print('on', player, typeof(ray), typeof(view), vr, switched)
        end)
        it.DragEnd:Connect(function(player)
            print('end', player, held.Connected)
            held:Disconnect()
            print('held', held.Connected)
        end)
        print('frame', it:GetReferenceFrame() == workspace.Lever:GetPivot())
        it:RestartDrag()";
    script(scene.pair.server.runtime(), "DragDetector", line);
    script(&scene.pair.client.runtime, "DragDetector", line);
    let across = |scene: &mut Scene| {
        scene.move_to(MIDDLE);
        scene.push(&[DOWN]);
        scene.move_to(beside([0.0, 4.0]));
        scene.move_to(beside([4.0, 4.0]));
        scene.frames(3);
        let at = scene.at(scene.server());
        scene.push(&[UP]);
        scene.frames(3);
        at
    };
    // By fives.
    near(across(&mut scene), [5.0, 6.0, -8.0], 0.01);
    let words = ["start", "on", "end", "held", "frame"];
    let expected = [
        "frame true",
        "start Ada Ray CFrame CFrame Lever nil false",
        "on Ada Ray CFrame nil false",
        "end Ada true",
        "held false",
    ];
    for printed in [scene.pair.printed(), scene.pair.server_printed()] {
        assert_eq!(lines_of(&printed, &words), expected, "{printed:?}");
    }
}

#[test]
fn a_script_says_where_a_scripted_drag_goes_and_who_may() {
    let permission = Value::enum_item("DragDetectorPermissionPolicy", 2);
    let mut scene = Scene::new(
        "DragDetector",
        &[response(0), style(7), ("PermissionPolicy", permission)],
    );
    let says = "it:SetPermissionPolicyFunction(function(player, part)
            print('asked', player, part)
            return _G.may
        end)
        it:SetDragStyleFunction(function(ray)
            return if _G.stay then nil else CFrame.new(ray.Origin.X, 9, -8)
        end)";
    script(scene.pair.server.runtime(), "DragDetector", says);
    script(&scene.pair.client.runtime, "DragDetector", says);
    let drag = |scene: &mut Scene| {
        scene.move_to(MIDDLE);
        scene.push(&[DOWN]);
        scene.move_to(beside([1.0, 0.0]));
        scene.frames(2);
        scene.push(&[UP]);
        scene.frames(2);
        scene.at(scene.server())
    };
    near(drag(&mut scene), [0.0, 6.0, -8.0], 0.0);
    for (globals, to) in [("_G.may = 1 _G.stay = true", 6.0), ("_G.stay = false", 9.0)] {
        script(scene.pair.server.runtime(), "DragDetector", globals);
        script(&scene.pair.client.runtime, "DragDetector", globals);
        near(drag(&mut scene), [0.0, to, -8.0], 0.01);
    }
    let printed = scene.pair.printed();
    assert!(
        printed.contains(&"asked Ada Lever".to_owned()),
        "{printed:?}"
    );
}
