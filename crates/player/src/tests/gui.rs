//! The interface of the place in `fixtures/places/06-gui`, joined, run and used with
//! the mouse and the keyboard: what its scripts and its labels tell of it.

use placewright_script::MouseButton;

use super::*;

/// The window the place is laid out for.
const WINDOW: [f32; 2] = [1600.0, 900.0];
/// How far under the window's top a point of the interface's is.
const INSET: f32 = 58.0;
const GALLERY: &str = "Players.Ada.PlayerGui.Gallery";

struct Gallery {
    pair: Pair,
    pointer: [f32; 2],
}

impl Gallery {
    fn open() -> Gallery {
        let mut pair = Pair::over(places::load("06-gui/Gui.rbxlx"), |connection| {
            Box::new(connection)
        });
        pair.join();
        pair.client.runtime.set_viewport_size(WINDOW);
        pair.client.start_scripts(Wanted::ALL).unwrap();
        let mut gallery = Gallery {
            pair,
            pointer: [0.0; 2],
        };
        gallery.frames(4);
        gallery
    }

    /// Frames with the fonts the words want at hand.
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.pair.frames(1);
            let mut gui = self.pair.client.runtime.gui();
            for id in gui.fonts.take_wanted() {
                let name = id.rsplit('/').next().unwrap();
                let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/");
                let bytes = std::fs::read(format!("{folder}{name}")).unwrap();
                gui.fonts.supply(&id, Rc::from(bytes)).unwrap();
            }
        }
    }

    fn input(&mut self, event: InputEvent) {
        self.pair.client.runtime.push_input(event);
    }

    fn id(&self, path: &str) -> InstanceId {
        let model = self.pair.client.runtime.model().borrow();
        let whole = format!("{GALLERY}.{path}");
        find(&model, &whole).unwrap_or_else(|| panic!("there is no {path}"))
    }

    fn get(&self, path: &str, property: &str) -> Value {
        let id = self.id(path);
        let model = self.pair.client.runtime.model().borrow();
        model.get(id, property).unwrap()
    }

    fn text(&self, path: &str) -> String {
        match self.get(path, "Text") {
            Value::String(text) => text.to_string(),
            other => panic!("{path} says {other:?}"),
        }
    }

    fn pair_of(&self, path: &str, property: &str) -> [f32; 2] {
        match self.get(path, property) {
            Value::Vector2(pair) => pair,
            other => panic!("{path}.{property} is {other:?}"),
        }
    }

    fn shows(&self, path: &str) -> bool {
        self.get(path, "Visible") == Value::Bool(true)
    }

    fn point(&mut self, at: [f32; 2]) {
        let position = [at[0], at[1] + INSET];
        let delta = [0, 1].map(|axis| position[axis] - self.pointer[axis]);
        self.pointer = position;
        self.input(InputEvent::MouseMove { position, delta });
        self.frames(1);
    }

    /// Puts the pointer on the middle of an object.
    fn hover(&mut self, path: &str) {
        let at = self.pair_of(path, "AbsolutePosition");
        let size = self.pair_of(path, "AbsoluteSize");
        self.point([at[0] + size[0] / 2.0, at[1] + size[1] / 2.0]);
    }

    fn click(&mut self, path: &str) {
        self.hover(path);
        self.input(InputEvent::MouseButtonDown(MouseButton::Left));
        self.frames(1);
        self.input(InputEvent::MouseButtonUp(MouseButton::Left));
        self.frames(1);
    }

    fn key(&mut self, key: Key) {
        self.input(InputEvent::KeyDown(key));
        self.input(InputEvent::KeyUp(key));
        self.frames(1);
    }

    fn write(&mut self, text: &str) {
        for letter in text.chars() {
            self.input(InputEvent::Text(letter));
        }
        self.frames(1);
    }
}

#[test]
fn it_opens_with_no_warning_and_every_page_lays_out() {
    let mut g = Gallery::open();
    assert_eq!(g.pair.printed(), [""; 0]);
    let pages = [
        (Key::Two, "Images"),
        (Key::Three, "Layout"),
        (Key::Four, "Containers"),
        (Key::Five, "Interaction"),
        (Key::Six, "World"),
        (Key::Seven, "Fonts"),
        (Key::One, "Text"),
    ];
    for (key, page) in pages {
        g.key(key);
        g.frames(2);
        assert!(g.shows(&format!("Pages.{page}")), "{page}");
        let at = g.pair_of(&format!("Pages.{page}"), "AbsolutePosition");
        assert_eq!(at, [0.0, 56.0], "{page}");
    }
    assert!(!g.shows("Pages.Fonts"));
    assert_eq!(g.pair.printed(), [""; 0]);
    assert_eq!(
        g.pair_of("Pages.Text", "AbsoluteSize"),
        [1600.0, 786.0],
        "the window is as large as it is laid out for"
    );
}

#[test]
fn a_smaller_window_shrinks_the_gallery() {
    let mut g = Gallery::open();
    g.pair.client.runtime.set_viewport_size([800.0, 700.0]);
    g.frames(3);
    assert_eq!(g.pair_of("Pages.Text", "AbsoluteSize"), [800.0, 393.0]);
}

#[test]
fn clicks_tabs_and_toggles() {
    let mut g = Gallery::open();
    g.click("NavBar.NavInteraction");
    let at = |path: &str| format!("Pages.Interaction.{path}");
    for _ in 0..3 {
        g.click(&at("Counter.CounterButton"));
    }
    g.click(&at("Counter.ActivatedButton"));
    assert_eq!(g.text(&at("Counter.CounterLabel")), "Clicks: 3");
    assert_eq!(g.text(&at("Counter.ActivatedLabel")), "Activated: 1");

    g.click(&at("Tabs.TabB"));
    assert!(!g.shows(&at("Tabs.PanelA")) && g.shows(&at("Tabs.PanelB")));

    let before = g.shows(&at("Toggle.TogglePanel"));
    g.click(&at("Toggle.ToggleButton"));
    assert_ne!(g.shows(&at("Toggle.TogglePanel")), before);

    g.click(&at("Flags.AutoColorOff"));
    g.click(&at("Flags.PassiveButton"));
    let last = g.text(&at("Flags.FlagsLabel"));
    assert_eq!(last, "Last activated: AutoColorOff");

    g.hover(&at("Hover.HoverPanel"));
    assert_eq!(g.text(&at("Hover.HoverLabel")), "Inside");
    g.point([1.0, 780.0]);
    assert_eq!(g.text(&at("Hover.HoverLabel")), "Outside");
    assert_eq!(g.text(&at("Hover.HoverCount")), "Entered: 1");

    g.hover(&at("Tips.TooltipTarget"));
    assert!(g.shows(&at("Tooltip")));
    g.point([1.0, 780.0]);
    assert!(!g.shows(&at("Tooltip")));
}

#[test]
fn a_dialog_covers_what_is_behind_it() {
    let mut g = Gallery::open();
    g.click("NavBar.NavInteraction");
    let at = |path: &str| format!("Pages.Interaction.{path}");
    g.click(&at("DialogCard.OpenDialogButton"));
    assert!(g.shows(&at("DialogBackdrop")));
    g.click(&at("Counter.CounterButton"));
    assert_eq!(g.text(&at("Counter.CounterLabel")), "Clicks: 0");
    g.click(&at("DialogBackdrop.Dialog.DialogConfirm"));
    assert!(!g.shows(&at("DialogBackdrop")));
    assert_eq!(g.text(&at("DialogCard.DialogResult")), "Yes");
}

#[test]
fn a_slider_follows_the_pointer_and_what_scripts_read_follows_it() {
    let mut g = Gallery::open();
    g.click("NavBar.NavInteraction");
    let track = "Pages.Interaction.Slider.SliderTrack";
    let at = g.pair_of(track, "AbsolutePosition");
    let size = g.pair_of(track, "AbsoluteSize");
    let on = |share: f32| [at[0] + size[0] * share, at[1] + size[1] / 2.0];
    g.point(on(0.5));
    g.input(InputEvent::MouseButtonDown(MouseButton::Left));
    g.frames(1);
    g.point(on(0.8));
    let value = "Pages.Interaction.Slider.SliderValue";
    assert_eq!(g.text(value), "80");
    let knob = "Pages.Interaction.Slider.SliderTrack.SliderKnob";
    let middle = g.pair_of(knob, "AbsolutePosition")[0] + g.pair_of(knob, "AbsoluteSize")[0] / 2.0;
    assert!((middle - on(0.8)[0]).abs() < 0.6, "{middle}");
    g.input(InputEvent::MouseButtonUp(MouseButton::Left));
    g.frames(1);
    g.point(on(0.1));
    assert_eq!(g.text(value), "80");

    let sample = "Pages.Interaction.Absolute.AbsoluteArea.AbsoluteSample";
    let [x, y] = g.pair_of(sample, "AbsolutePosition");
    assert!(g
        .text("Pages.Interaction.Absolute.AbsoluteLabel")
        .contains(&format!("{x:.0}, {y:.0}")));
}

#[test]
fn typing_goes_to_the_box_and_not_to_the_game() {
    let mut g = Gallery::open();
    g.click("NavBar.NavInteraction");
    let at = |path: &str| format!("Pages.Interaction.Typing.{path}");
    let player = g.pair.client.local_player().unwrap();
    let stands = root_position(&g.pair.client.runtime.model().borrow(), player);
    g.click(&at("EchoBox"));
    // The key 1 would show another page, and W and Space would move the character.
    g.input(InputEvent::KeyDown(Key::One));
    g.input(InputEvent::KeyDown(Key::W));
    g.input(InputEvent::KeyDown(Key::Space));
    g.write("Hello 1");
    g.frames(20);
    g.input(InputEvent::KeyUp(Key::One));
    g.input(InputEvent::KeyUp(Key::W));
    g.input(InputEvent::KeyUp(Key::Space));
    assert!(g.shows("Pages.Interaction"));
    assert_eq!(g.text(&at("EchoLabel")), "Hello 1");
    let now = root_position(&g.pair.client.runtime.model().borrow(), player);
    let (stands, now) = (stands.unwrap(), now.unwrap());
    assert!((now[2] - stands[2]).abs() < 0.01 && (now[1] - stands[1]).abs() < 0.3);
    g.key(Key::Backspace);
    assert_eq!(g.text(&at("EchoLabel")), "Hello ");
    g.key(Key::Return);
    assert_eq!(g.text(&at("FocusLabel")), "FocusLost: EchoBox, by Enter");
    g.click(&at("NoteBox"));
    g.write("ab");
    g.key(Key::Return);
    g.write("c");
    assert_eq!(g.text(&at("NoteLabel")), "4 letters");
    g.click("NavBar.NavText");
    assert_eq!(g.text(&at("FocusLabel")), "FocusLost: NoteBox, by a click");
}

#[test]
fn containers_scroll_grow_and_turn_pages() {
    let mut g = Gallery::open();
    g.click("NavBar.NavContainers");
    let at = |path: &str| format!("Pages.Containers.{path}");
    g.hover(&at("ScrollDown.VerticalScroller"));
    g.input(InputEvent::MouseWheel(-1.0));
    g.frames(1);
    let scrolled = g.pair_of(&at("ScrollDown.VerticalScroller"), "CanvasPosition");
    assert_eq!(scrolled, [0.0, 100.0]);

    let list = at("ScrollGrowing.GrowingScroller");
    let before = g.pair_of(&list, "AbsoluteCanvasSize")[1];
    g.click(&at("ScrollGrowing.AddItemButton"));
    g.frames(1);
    assert!(g.pair_of(&list, "AbsoluteCanvasSize")[1] > before + 10.0);
    assert_eq!(g.text(&at("ScrollGrowing.ItemCount")), "6 items");

    g.click(&at("ScrollAcross.ScrollEndButton"));
    g.frames(1);
    let across = at("ScrollAcross.AcrossScroller");
    let end = g.pair_of(&across, "CanvasPosition")[0];
    let reach =
        g.pair_of(&across, "AbsoluteCanvasSize")[0] - g.pair_of(&across, "AbsoluteWindowSize")[0];
    assert_eq!(end, reach);
    assert!(end > 0.0 && end < 5000.0);

    g.click(&at("Orders.SwapOrderButton"));
    assert_eq!(g.text(&at("Orders.OrderLabel")), "Blue is on top");

    g.click("NavBar.NavLayout");
    g.click("Pages.Layout.Paging.NextSlide");
    assert_eq!(g.text("Pages.Layout.Paging.SlideLabel"), "2 of 3");
}

#[test]
fn tweens_move_what_is_drawn() {
    let mut g = Gallery::open();
    g.click("NavBar.NavInteraction");
    let at = |path: &str| format!("Pages.Interaction.Tweens.{path}");
    let start = g.pair_of(&at("TweenArea.MoveBox"), "AbsolutePosition")[0];
    g.click(&at("TweenButton"));
    assert_eq!(g.text(&at("TweenState")), "Playing");
    g.frames(30);
    let half = g.pair_of(&at("TweenArea.MoveBox"), "AbsolutePosition")[0];
    assert!(half > start + 20.0 && half < start + 86.0, "{half}");
    g.frames(40);
    assert_eq!(g.text(&at("TweenState")), "At the end");
    let end = g.pair_of(&at("TweenArea.MoveBox"), "AbsolutePosition")[0];
    assert_eq!(end, start + 86.0);
}

#[test]
fn a_spawn_starts_the_interface_afresh_but_for_what_outlives_it() {
    let mut g = Gallery::open();
    g.click("NavBar.NavInteraction");
    g.click("Pages.Interaction.Counter.CounterButton");
    let first = g.id("NavBar");
    g.pair
        .server
        .run_source("again", "game.Players.Ada:LoadCharacter()");
    g.frames(5);
    assert_ne!(g.id("NavBar"), first);
    assert!(g.shows("Pages.Text"));
    let clicks = g.text("Pages.Interaction.Counter.CounterLabel");
    assert_eq!(clicks, "Clicks: 0");
    let model = g.pair.client.runtime.model().borrow();
    let own = find(&model, "Players.Ada.PlayerGui").unwrap();
    let label = find(&model, "Players.Ada.PlayerGui.SpawnCounter.SpawnLabel").unwrap();
    assert_eq!(model.get(label, "Text"), Ok(Value::string("Spawns: 2")));
    // The engine's own layers, such as the player list's button, are not the place's.
    let count = model
        .children(own)
        .unwrap()
        .iter()
        .filter(|id| {
            !model
                .name(**id)
                .is_ok_and(|name| name.starts_with("Default"))
        })
        .count();
    let starter = model.service("StarterGui").unwrap();
    assert_eq!(count, model.children(starter).unwrap().len());
}

#[test]
fn a_button_in_the_world_is_pressed_through_the_camera() {
    let mut g = Gallery::open();
    g.key(Key::Six);
    g.pair.client.runtime.run_source(
        "look",
        "local camera = workspace.CurrentCamera
        local board = workspace.WorldGuis.Board
        camera.CameraType = Enum.CameraType.Scriptable
        camera.CFrame = CFrame.lookAt((board.CFrame * CFrame.new(0, 0, 12)).Position, board.Position)
        local gui = board.BoardGui
        local button = gui.BoardPanel.BoardButton
        local middle = button.AbsolutePosition + button.AbsoluteSize / 2
        local share = middle / gui.AbsoluteSize - Vector2.new(0.5, 0.5)
        local size = board.Size
        local pixels = 450 / math.tan(math.rad(camera.FieldOfView / 2)) / (12 - size.Z / 2)
        print(800 + share.X * size.X * pixels, 450 + share.Y * size.Y * pixels)",
    );
    g.frames(2);
    let printed = g.pair.printed().pop().unwrap();
    let point: Vec<f32> = printed
        .split(' ')
        .map(|number| number.parse().unwrap())
        .collect();
    g.point([point[0], point[1] - INSET]);
    g.input(InputEvent::MouseButtonDown(MouseButton::Left));
    g.input(InputEvent::MouseButtonUp(MouseButton::Left));
    g.frames(1);
    assert_eq!(
        g.text("Pages.World.WorldInfo.WorldCount"),
        "Pressed in the world: 1"
    );
}

#[test]
fn what_an_input_method_makes_and_a_paste_come_in_turn_among_the_keys() {
    use placewright_gui::Edit;
    let mut g = Gallery::open();
    g.click("NavBar.NavInteraction");
    let at = |path: &str| format!("Pages.Interaction.Typing.{path}");
    g.click(&at("EchoBox"));
    let hand = |g: &mut Gallery, edit: Edit| {
        let due = g.pair.client.runtime.gui().hand(edit);
        g.input(due);
    };
    let compose = |text: &str| Edit::Compose {
        text: text.to_owned(),
        clause: Some((text.len(), text.len())),
    };
    // All in one frame, as when the picture is slow.
    g.input(InputEvent::Text('a'));
    hand(&mut g, Edit::Paste("b\nc".to_owned()));
    g.input(InputEvent::Text('d'));
    hand(&mut g, compose("ni"));
    g.frames(1);
    assert!(g.pair.client.runtime.gui().is_composing());
    // Scripts hear of what is composed once it is text.
    assert_eq!(g.text(&at("EchoLabel")), "ab cd");
    hand(&mut g, compose(""));
    hand(&mut g, Edit::Commit("に".to_owned()));
    g.input(InputEvent::Text('e'));
    g.frames(1);
    assert_eq!(g.text(&at("EchoLabel")), "ab cdにe");
    let entry = g.pair.client.runtime.gui().entry().unwrap();
    assert!(entry.caret.is_some());
    g.key(Key::Return);
    assert_eq!(g.pair.client.runtime.gui().entry(), None);
    assert_eq!(g.get(&at("EchoBox"), "CursorPosition"), Value::Int(-1));
    // An edit with no box to go to goes nowhere, and does not hold up the next.
    hand(&mut g, Edit::Paste("lost".to_owned()));
    g.click(&at("EchoBox"));
    g.write("f");
    assert!(g.text(&at("EchoLabel")).ends_with('f'));
    assert!(!g.text(&at("EchoLabel")).contains("lost"));
}
