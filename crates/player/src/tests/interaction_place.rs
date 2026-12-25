//! The place in `fixtures/places/17-interaction`, joined and walked through: its stations
//! are clicked, pressed and dragged, and its channel spoken in.

use placewright_core::Signal;
use placewright_script::{Key, MouseButton};

use super::*;

const PLACE: &str = "17-interaction/Interaction.rbxlx";
const MIDDLE: [f32; 2] = [400.0, 300.0];

type Told = Rc<RefCell<Vec<&'static str>>>;

struct Visit {
    pair: Pair,
}

impl Visit {
    fn new() -> Visit {
        let mut pair = Pair::over(places::load(PLACE), |connection| Box::new(connection));
        pair.join();
        pair.client.runtime.set_viewport_size([800.0, 600.0]);
        pair.client.start_scripts(Wanted::ALL).unwrap();
        let mut visit = Visit { pair };
        visit.frames(10);
        visit
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.pair.server.pump_steps(1);
            self.pair.client.frame(1, 1.0 / 60.0).unwrap();
        }
    }

    /// Stands by a station with the camera on it, 14 studs from its middle and some above.
    fn stand_at(&mut self, station: &str, above: f32) {
        let [x, y, z] = self.at(station);
        self.pair.server.runtime().run_source(
            "stand",
            &format!(
                "game.Players.Ada.Character:PivotTo(CFrame.new({}, 5, {}))",
                x + 4.0,
                z + 6.0
            ),
        );
        self.pair.client.runtime.run_source(
            "look",
            &format!(
                "workspace.CurrentCamera.CameraType = Enum.CameraType.Scriptable
                workspace.CurrentCamera.CFrame =
                    CFrame.lookAt(Vector3.new({x}, {}, {}), Vector3.new({x}, {y}, {z}))",
                y + above,
                z + 14.0
            ),
        );
        self.point(MIDDLE);
        self.frames(20);
    }

    fn point(&mut self, position: [f32; 2]) {
        let delta = [0.0; 2];
        self.push(InputEvent::MouseMove { position, delta });
    }

    fn push(&mut self, event: InputEvent) {
        self.pair.client.runtime.push_input(event);
        self.frames(1);
    }

    fn button(&mut self, down: bool, button: MouseButton) {
        self.push(match down {
            true => InputEvent::MouseButtonDown(button),
            false => InputEvent::MouseButtonUp(button),
        });
    }

    fn click(&mut self, button: MouseButton) {
        self.button(true, button);
        self.button(false, button);
        self.frames(3);
    }

    /// Where the server has a station's part.
    fn at(&self, station: &str) -> [f32; 3] {
        let model = self.pair.server.runtime().model().borrow();
        let part = find(&model, &format!("Workspace.{station}")).unwrap();
        model.read(part).cframe("CFrame").unwrap().position
    }

    /// How far a part goes when it is taken by its middle and pulled right and up.
    fn drag(&mut self, station: &str, above: f32) -> [f32; 3] {
        self.stand_at(station, above);
        let from = self.at(station);
        self.button(true, MouseButton::Left);
        self.point([MIDDLE[0] + 300.0, MIDDLE[1] - 60.0]);
        self.frames(30);
        let to = self.at(station);
        self.button(false, MouseButton::Left);
        [0, 1, 2].map(|i| to[i] - from[i])
    }

    /// What the server tells of a station's detector or prompt.
    fn told(&self, path: &str, signal: &'static str) -> Told {
        let told = Told::default();
        let hears = Rc::clone(&told);
        let mut model = self.pair.server.runtime().model().borrow_mut();
        let id = find(&model, path).unwrap_or_else(|| panic!("there is no {path}"));
        let hear = move |_: &[Value]| hears.borrow_mut().push(signal);
        model
            .connect(id, Signal::named(signal), Rc::new(hear))
            .unwrap();
        told
    }

    /// The words on the prompt cards that the client draws.
    fn cards(&self) -> Vec<String> {
        let model = self.pair.client.runtime.model().borrow();
        let core = model.service("CoreGui").unwrap();
        let cards = model.children(core).unwrap().into_iter();
        let cards = cards.filter(|card| &*model.name(*card).unwrap() == "Prompt");
        cards
            .flat_map(|card| model.descendants(card).unwrap())
            .filter(|id| model.read(*id).flag("Visible", false))
            .filter_map(|id| model.read(id).text("Text"))
            .filter(|text| !text.is_empty())
            .map(|text| text.to_string())
            .collect()
    }
}

#[test]
fn its_detectors_are_clicked_within_their_reach() {
    let mut visit = Visit::new();
    for (station, signal, button, times) in [
        ("Click", "MouseClick", MouseButton::Left, 1),
        ("RightClick", "RightMouseClick", MouseButton::Right, 1),
        ("Hover", "MouseHoverEnter", MouseButton::Left, 1),
        ("Near", "MouseClick", MouseButton::Left, 1),
        ("Off", "MouseClick", MouseButton::Left, 0),
    ] {
        let path = format!("Workspace.Clicks.{station}.ClickDetector");
        let told = visit.told(&path, signal);
        visit.stand_at(&format!("Clicks.{station}"), 0.0);
        visit.click(button);
        assert_eq!(told.borrow().len(), times, "{station}");
    }
}

#[test]
fn its_prompts_show_and_are_pressed() {
    let mut visit = Visit::new();
    for (station, key, hold, words) in [
        ("Press", Key::E, 3, &["E", "Chest", "Open"][..]),
        ("Hold", Key::E, 100, &["E", "Battery", "Charge"]),
        ("Keys", Key::F, 3, &["F", "Repair"]),
        ("Always", Key::G, 3, &["G", "Always shown", "Wave"]),
        ("Alone", Key::H, 3, &["H", "Shown alone", "Rest"]),
        // The place is to draw this one.
        ("Custom", Key::E, 40, &[]),
    ] {
        let path = format!("Workspace.Prompts.{station}.ProximityPrompt");
        let told = visit.told(&path, "Triggered");
        visit.stand_at(&format!("Prompts.{station}"), 0.0);
        assert_eq!(visit.cards(), words, "{station}");
        visit.push(InputEvent::KeyDown(key));
        visit.frames(hold);
        visit.push(InputEvent::KeyUp(key));
        visit.frames(3);
        assert_eq!(told.borrow().len(), 1, "{station}");
    }
    visit.stand_at("Prompts.Hidden", 0.0);
    assert!(visit.cards().is_empty(), "the wall is before it");
}

#[test]
fn its_parts_are_dragged_each_in_its_way() {
    let mut visit = Visit::new();
    // Along its line, to its end.
    let [x, y, z] = visit.drag("Drags.Line", 0.0);
    assert!((x - 4.0).abs() < 0.05 && y.abs() < 0.05 && z.abs() < 0.05);
    for (station, above, up, along) in [
        ("View", 0.0, true, false),
        ("Plane", 8.0, false, true),
        ("PlaneOrLine", 8.0, false, true),
        ("Best", 8.0, false, true),
        ("Grid", 8.0, false, true),
    ] {
        let [x, y, z] = visit.drag(&format!("Drags.{station}"), above);
        let moved = |by: f32| by.abs() > 0.5;
        assert!(moved(x), "{station}: {x}");
        assert_eq!([moved(y), moved(z)], [up, along], "{station}: {y} {z}");
    }
    for station in ["Turn", "Ball", "Nobody"] {
        let moved = visit.drag(&format!("Drags.{station}"), 0.0);
        assert!(moved.iter().all(|by| by.abs() < 0.05), "{station}");
    }
    let [x, y, _] = visit.drag("Drags.Loose", 0.0);
    assert!(x > 1.0 && y > 0.3, "{x} {y}");
    let [_, y, _] = visit.drag("Drags.Weak", 0.0);
    assert!(y < 0.1, "{y}");
}

#[test]
fn its_channel_has_a_tab_and_its_command_runs() {
    let mut visit = Visit::new();
    let told = visit.told("TextChatService.Paint", "Triggered");
    {
        let model = visit.pair.client.runtime.model().borrow();
        let tabs = find(&model, "CoreGui.Chat.Window.Tabs").unwrap();
        let names = model.children(tabs).unwrap().into_iter();
        let names: Vec<_> = names
            .filter_map(|tab| model.read(tab).text("Text"))
            .collect();
        assert!(names.iter().any(|name| &**name == "Builders"), "{names:?}");
    }
    visit.push(InputEvent::KeyDown(Key::Slash));
    visit.push(InputEvent::KeyUp(Key::Slash));
    for letter in "/paint 10 20 30".chars() {
        visit.push(InputEvent::Text(letter));
    }
    visit.push(InputEvent::KeyDown(Key::Return));
    visit.frames(5);
    assert_eq!(*told.borrow(), ["Triggered"]);
}

#[test]
fn its_scripts_do_what_its_signs_say() {
    let mut visit = Visit::new();
    let colour = |visit: &Visit, name: &str| {
        let model = visit.pair.server.runtime().model().borrow();
        let part = find(&model, &format!("Workspace.{name}")).unwrap();
        model.get(part, "Color").unwrap()
    };
    visit.stand_at("Clicks.Click", 0.0);
    let before = colour(&visit, "Clicks.Click");
    visit.click(MouseButton::Left);
    visit.frames(5);
    assert_ne!(colour(&visit, "Clicks.Click"), before);
    visit.stand_at("Talk.Speaker", 0.0);
    visit.click(MouseButton::Left);
    visit.frames(5);
    let bubble = {
        let model = visit.pair.client.runtime.model().borrow();
        let all = model
            .descendants(model.service("CoreGui").unwrap())
            .unwrap();
        let mut texts = all.into_iter().filter_map(|id| model.read(id).text("Text"));
        texts.any(|text| text.contains("Hello from a part"))
    };
    assert!(bubble);
    visit.stand_at("Prompts.Custom", 0.0);
    let model = visit.pair.client.runtime.model().borrow();
    let card = find(&model, "Players.Ada.PlayerGui.OwnCard.TextLabel").unwrap();
    assert!(model.read(card).text("Text").unwrap().starts_with("[E]"));
    for output in [&visit.pair.output, &visit.pair.server_output] {
        let output = output.borrow();
        let wrong = output
            .iter()
            .find(|(level, _)| *level == OutputLevel::Error);
        assert_eq!(wrong, None);
    }
}
