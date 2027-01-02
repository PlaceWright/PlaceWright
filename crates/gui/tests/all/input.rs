//! What the pointer and the keyboard do.

use crate::support::{open, px, World};
use placewright_core::input::{Key, MouseButton};
use placewright_core::{InstanceId, Value};
use placewright_gui::{Camera, Held, INSET};

/// The middle of the window's pixel at a point below the top bar.
fn at(x: f32, y: f32) -> [f32; 2] {
    [x, y + INSET]
}

fn button(w: &mut World, name: &str, parent: InstanceId, x: i32, y: i32) -> InstanceId {
    w.put(
        parent,
        "TextButton",
        &[
            ("Name", Value::string(name)),
            ("Size", px(100, 40)),
            ("Position", px(x, y)),
        ],
    )
}

fn press(w: &mut World, x: f32, y: f32) -> (Vec<String>, bool) {
    w.refresh();
    let moved = w.gui.pointer_moved(&mut w.model, at(x, y), &open);
    let down = w
        .gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    let up = w.gui.button_up(MouseButton::Left, &open);
    w.refresh();
    let _ = moved;
    let fires: Vec<_> = down.fires.into_iter().chain(up.fires).collect();
    (w.told(&fires), down.sunk && up.sunk)
}

#[test]
fn a_click_is_told_in_order_and_sunk() {
    let mut w = World::new();
    let screen = w.screen;
    button(&mut w, "B", screen, 10, 10);
    let (told, sunk) = press(&mut w, 20.0, 20.0);
    assert_eq!(
        told,
        [
            "B.MouseButton1Down",
            "B.InputBegan",
            "B.MouseButton1Click",
            "B.MouseButton1Up",
            "B.Activated",
            "B.InputEnded"
        ]
    );
    assert!(sunk);
    let (told, sunk) = press(&mut w, 300.0, 300.0);
    assert!(told.is_empty() && !sunk);
}

#[test]
fn the_uppermost_takes_the_press_and_what_only_covers_it_lets_it_through() {
    let mut w = World::new();
    let screen = w.screen;
    let under = button(&mut w, "Under", screen, 0, 0);
    let over = button(&mut w, "Over", screen, 0, 0);
    let (told, _) = press(&mut w, 5.0, 5.0);
    assert!(told.contains(&"Over.Activated".to_owned()));
    assert!(!told.iter().any(|told| told.starts_with("Under")));
    // By ZIndex the other is on top.
    w.set(under, "ZIndex", Value::Int(5));
    let (told, _) = press(&mut w, 5.0, 5.0);
    assert!(told.contains(&"Under.Activated".to_owned()));
    // A label is not active: the press goes through it.
    w.put(
        w.screen,
        "TextLabel",
        &[("Size", px(400, 400)), ("ZIndex", Value::Int(9))],
    );
    let (told, sunk) = press(&mut w, 5.0, 5.0);
    assert!(told.contains(&"Under.Activated".to_owned()) && sunk);
    w.model.destroy(over).unwrap();
    w.set(under, "Visible", Value::Bool(false));
    let (told, sunk) = press(&mut w, 5.0, 5.0);
    assert_eq!(told, ["TextLabel.InputBegan", "TextLabel.InputEnded"]);
    assert!(!sunk);
}

#[test]
fn a_press_let_go_elsewhere_is_no_click() {
    let mut w = World::new();
    let screen = w.screen;
    button(&mut w, "A", screen, 0, 0);
    button(&mut w, "B", screen, 200, 0);
    w.refresh();
    w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open);
    w.gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    w.gui.pointer_moved(&mut w.model, at(205.0, 5.0), &open);
    let up = w.gui.button_up(MouseButton::Left, &open);
    assert_eq!(w.told(&up.fires), ["B.MouseButton1Up", "A.InputEnded"]);
}

#[test]
fn the_pointer_enters_and_leaves() {
    let mut w = World::new();
    let screen = w.screen;
    button(&mut w, "B", screen, 0, 0);
    w.refresh();
    let on = w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open);
    assert_eq!(
        w.told(&on.fires)[..2],
        ["B.MouseEnter".to_owned(), "B.InputBegan".to_owned()]
    );
    let off = w.gui.pointer_moved(&mut w.model, at(500.0, 5.0), &open);
    assert_eq!(w.told(&off.fires), ["B.MouseLeave", "B.InputEnded"]);
}

#[test]
fn what_is_clipped_away_or_turned_away_is_not_hit() {
    let mut w = World::new();
    let screen = w.screen;
    let window = w.put(
        w.screen,
        "Frame",
        &[
            ("Size", px(50, 50)),
            ("ClipsDescendants", Value::Bool(true)),
        ],
    );
    button(&mut w, "B", window, 0, 0);
    assert!(press(&mut w, 40.0, 20.0).1);
    assert!(!press(&mut w, 60.0, 20.0).1);
    let turned = button(&mut w, "T", screen, 200, 200);
    w.set(turned, "Rotation", Value::Number(90.0));
    assert!(!press(&mut w, 205.0, 220.0).1);
    assert!(press(&mut w, 250.0, 175.0).1);
}

fn scrolling(w: &mut World) -> InstanceId {
    let frame = w.put(
        w.screen,
        "ScrollingFrame",
        &[
            ("Size", px(200, 100)),
            ("CanvasSize", px(0, 400)),
            ("ScrollBarThickness", Value::Int(10)),
        ],
    );
    w.refresh();
    frame
}

#[test]
fn the_wheel_and_the_bar_scroll() {
    let mut w = World::new();
    let frame = scrolling(&mut w);
    w.gui.pointer_moved(&mut w.model, at(50.0, 50.0), &open);
    assert!(w.gui.wheel(&mut w.model, -1.0, &open).sunk);
    w.refresh();
    assert_eq!(w.pair(frame, "CanvasPosition"), [0.0, 100.0]);
    w.gui.wheel(&mut w.model, 5.0, &open);
    w.refresh();
    assert_eq!(w.pair(frame, "CanvasPosition"), [0.0, 0.0]);
    // The thumb is a quarter of the track, so 30 pixels of its 75 are 120 of 300.
    w.gui.pointer_moved(&mut w.model, at(195.0, 5.0), &open);
    let down = w
        .gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    assert!(down.sunk);
    w.gui.pointer_moved(&mut w.model, at(400.0, 35.0), &open);
    w.refresh();
    assert_eq!(w.pair(frame, "CanvasPosition"), [0.0, 120.0]);
    w.gui.button_up(MouseButton::Left, &open);
    w.gui.pointer_moved(&mut w.model, at(195.0, 90.0), &open);
    w.refresh();
    assert_eq!(w.pair(frame, "CanvasPosition"), [0.0, 120.0]);
}

#[test]
fn typing_edits_the_text_and_enter_leaves() {
    let mut w = World::new();
    let typed = w.put(
        w.screen,
        "TextBox",
        &[
            ("Name", Value::string("Box")),
            ("Size", px(200, 30)),
            ("Text", Value::string("old")),
        ],
    );
    let (told, sunk) = press(&mut w, 10.0, 10.0);
    assert!(told.contains(&"Box.Focused".to_owned()) && sunk);
    assert_eq!(w.text(typed, "Text"), "", "it clears when focused");
    for letter in ["h", "é", "y"] {
        assert!(w.gui.type_text(&mut w.model, letter));
    }
    let plain = Held::default();
    let shift = Held {
        shift: true,
        control: false,
    };
    let control = Held {
        shift: false,
        control: true,
    };
    w.gui.type_key(&mut w.model, Key::Left, plain);
    w.gui.type_key(&mut w.model, Key::Backspace, plain);
    w.gui.type_text(&mut w.model, "e");
    assert_eq!(w.text(typed, "Text"), "hey");
    w.refresh();
    w.gui.type_key(&mut w.model, Key::Home, shift);
    w.gui.type_key(&mut w.model, Key::X, control);
    assert_eq!(w.text(typed, "Text"), "y");
    w.gui.type_key(&mut w.model, Key::End, plain);
    w.gui.type_key(&mut w.model, Key::V, control);
    assert_eq!(w.text(typed, "Text"), "yhe");
    let left = w.gui.type_key(&mut w.model, Key::Return, plain);
    assert_eq!(w.told(&left), ["Box.FocusLost"]);
    assert!(w.gui.focused().is_none());
    assert!(!w.gui.type_text(&mut w.model, "z"));
}

#[test]
fn a_gui_in_the_world_is_pressed_unless_something_hides_it() {
    let mut w = World::new();
    let workspace = w.model.service("Workspace").unwrap();
    let part = w.put(
        workspace,
        "Part",
        &[("Size", Value::Vector3([8.0, 4.0, 1.0]))],
    );
    let face = w.item("NormalId", 2);
    let surface = w.put(
        part,
        "SurfaceGui",
        &[
            ("Face", face),
            ("Active", Value::Bool(true)),
            ("CanvasSize", Value::Vector2([800.0, 400.0])),
        ],
    );
    button(&mut w, "B", surface, 350, 180);
    let back = placewright_core::value::CFrame {
        position: [0.0, 0.0, 10.0],
        ..placewright_core::value::CFrame::IDENTITY
    };
    w.view.camera = Some(Camera {
        cframe: back,
        field_of_view: 70.0,
        parallel: None,
        takes_in: [1.0; 2],
    });
    w.refresh();
    let middle = [w.view.size[0] / 2.0, w.view.size[1] / 2.0];
    let hit = w.gui.pointer_moved(&mut w.model, middle, &open);
    assert_eq!(w.told(&hit.fires)[0], "B.MouseEnter");
    let wall = |_: [f32; 3], _: [f32; 3]| Some(3.0);
    let gone = w.gui.pointer_moved(&mut w.model, middle, &wall);
    assert_eq!(w.told(&gone.fires)[0], "B.MouseLeave");
    // The button takes a press through an `Active` frame, which takes none for itself.
    let whole = [
        ("Size", px(800, 400)),
        ("ZIndex", Value::Int(5)),
        ("Active", Value::Bool(true)),
    ];
    w.put(surface, "Frame", &whole);
    w.refresh();
    let [x, y] = middle;
    for (x, on_button) in [(x, true), (x + 100.0, false)] {
        let moved = w.gui.pointer_moved(&mut w.model, [x, y], &open);
        assert!(!moved.sunk);
        let down = w
            .gui
            .button_down(&mut w.model, MouseButton::Left, false, &open);
        let told = w.told(&down.fires);
        assert!(has(&told, "Frame.InputBegan"), "{told:?}");
        assert_eq!(has(&told, "B.MouseButton1Down"), on_button);
        assert_eq!(down.sunk, on_button);
        w.gui.button_up(MouseButton::Left, &open);
    }
}

#[test]
fn a_gui_in_the_world_is_where_an_orthographic_or_a_stretched_camera_shows_it() {
    let mut w = World::new();
    let workspace = w.model.service("Workspace").unwrap();
    let part = w.put(
        workspace,
        "Part",
        &[("Size", Value::Vector3([8.0, 4.0, 1.0]))],
    );
    let face = w.item("NormalId", 2);
    let canvas = Value::Vector2([800.0, 400.0]);
    let on = [
        ("Face", face),
        ("Active", Value::Bool(true)),
        ("CanvasSize", canvas),
    ];
    let surface = w.put(part, "SurfaceGui", &on);
    button(&mut w, "B", surface, 350, 180);
    // Three studs to the left of the middle, a tenth of the picture's half to a stud.
    let [wide, high] = w.view.size;
    let mut found = |away: f32, parallel: Option<f32>, takes_in: [f32; 2], across: f32| {
        let mut cframe = placewright_core::value::CFrame::IDENTITY;
        cframe.position = [3.0, 0.0, away];
        w.view.camera = Some(Camera {
            cframe,
            field_of_view: 90.0,
            parallel,
            takes_in,
        });
        w.refresh();
        w.gui.pointer_moved(&mut w.model, [0.0; 2], &open);
        let pixel = [wide / 2.0 + across * high / 2.0, high / 2.0];
        let hit = w.gui.pointer_moved(&mut w.model, pixel, &open);
        w.told(&hit.fires)
            .first()
            .is_some_and(|s| s == "B.MouseEnter")
    };
    for away in [5.0, 900.0] {
        assert!(found(away, Some(10.0), [1.0; 2], -0.3));
        assert!(found(away, Some(10.0), [0.5, 1.0], -0.6));
    }
    assert!(!found(5.0, Some(10.0), [0.5, 1.0], -0.3));
    assert!(found(10.5, None, [1.0; 2], -0.3));
    assert!(found(10.5, None, [0.5, 1.0], -0.6));
}

fn state(w: &mut World, id: InstanceId) -> u32 {
    w.refresh();
    match w.model.get(id, "GuiState").unwrap() {
        Value::Enum(item) => item.value,
        Value::Nil => 0,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_object_says_what_the_pointer_does_to_it() {
    let mut w = World::new();
    let screen = w.screen;
    let b = button(&mut w, "B", screen, 0, 0);
    let label = w.put(
        screen,
        "TextLabel",
        &[("Size", px(50, 50)), ("Position", px(200, 0))],
    );
    w.refresh();
    w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open);
    assert_eq!(state(&mut w, b), 1);
    w.gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    assert_eq!(state(&mut w, b), 2);
    w.gui.button_up(MouseButton::Left, &open);
    assert_eq!(state(&mut w, b), 1);
    w.gui.pointer_moved(&mut w.model, at(210.0, 5.0), &open);
    assert_eq!((state(&mut w, b), state(&mut w, label)), (0, 1));
    w.gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    assert_eq!(state(&mut w, label), 2);
    w.gui.button_up(MouseButton::Left, &open);
    w.set(label, "Interactable", Value::Bool(false));
    assert_eq!(state(&mut w, label), 3);
    w.set(label, "Interactable", Value::Bool(true));
    assert_eq!(state(&mut w, label), 1);
}

#[test]
fn an_input_sink_stops_presses_or_everything() {
    let mut w = World::new();
    let screen = w.screen;
    let label = w.put(screen, "TextLabel", &[("Size", px(50, 50))]);
    let sunk = |w: &mut World| {
        w.refresh();
        let moved = w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open).sunk;
        let pressed = w
            .gui
            .button_down(&mut w.model, MouseButton::Left, false, &open)
            .sunk;
        w.gui.button_up(MouseButton::Left, &open);
        let wheel = w.gui.wheel(&mut w.model, 1.0, &open).sunk;
        [moved, pressed, wheel]
    };
    assert_eq!(sunk(&mut w), [false; 3]);
    let press = w.item("InputSink", 1);
    w.set(label, "InputSink", press);
    assert_eq!(sunk(&mut w), [false, true, false]);
    let all = w.item("InputSink", 100);
    w.set(label, "InputSink", all.clone());
    assert_eq!(sunk(&mut w), [true; 3]);
    assert_eq!(w.model.get(label, "InputSink").unwrap(), all);
}

#[test]
fn quick_clicks_are_counted_and_the_right_button_is_a_second_use() {
    let mut w = World::new();
    let screen = w.screen;
    button(&mut w, "B", screen, 0, 0);
    let mut counts = Vec::new();
    for wait in [0.1, 0.1, 2.0, 0.0] {
        press(&mut w, 5.0, 5.0);
        counts.push(w.gui.click_count());
        w.gui.advance(wait);
    }
    assert_eq!(counts, [0, 1, 2, 0]);
    w.gui
        .button_down(&mut w.model, MouseButton::Right, false, &open);
    let told = w.gui.button_up(MouseButton::Right, &open).fires;
    let expected = [
        "B.MouseButton2Click",
        "B.SecondaryActivated",
        "B.MouseButton2Up",
        "B.InputEnded",
    ];
    assert_eq!(w.told(&told), expected);
}

#[test]
fn a_billboard_tells_how_far_it_is_in_steps() {
    let mut w = World::new();
    let workspace = w.model.service("Workspace").unwrap();
    let part = w.put(workspace, "Part", &[]);
    w.set(part, "Position", Value::Vector3([0.0, 0.0, -23.0]));
    let sign = w.put(part, "BillboardGui", &[("Size", px(50, 50))]);
    w.view.camera = Some(Camera {
        cframe: placewright_core::value::CFrame::IDENTITY,
        field_of_view: 70.0,
        parallel: None,
        takes_in: [1.0; 2],
    });
    w.refresh();
    let away = |w: &World| w.model.read(sign).number("CurrentDistance", -1.0);
    assert_eq!(away(&w), 23.0);
    w.set(sign, "DistanceStep", Value::Number(5.0));
    w.refresh();
    assert_eq!(away(&w), 20.0);
}

#[test]
fn a_held_tool_takes_the_clicks_on_a_gui_too_far_away() {
    let mut w = World::new();
    let workspace = w.model.service("Workspace").unwrap();
    let part = w.put(
        workspace,
        "Part",
        &[
            ("Size", Value::Vector3([10.0, 10.0, 1.0])),
            ("Position", Value::Vector3([0.0, 0.0, -20.0])),
        ],
    );
    let back = w.item("NormalId", 2);
    let gui = w.put(part, "SurfaceGui", &[("Face", back)]);
    w.put(
        gui,
        "TextButton",
        &[
            ("Name", Value::string("B")),
            ("Size", crate::support::dim2(1.0, 0, 1.0, 0)),
        ],
    );
    let character = w.put(workspace, "Model", &[]);
    let root = w.put(
        character,
        "Part",
        &[("Name", Value::string("HumanoidRootPart"))],
    );
    w.set(root, "Position", Value::Vector3([0.0; 3]));
    let player = w.player;
    w.set(player, "Character", Value::Instance(Some(character)));
    w.view.camera = Some(Camera {
        cframe: placewright_core::value::CFrame::IDENTITY,
        field_of_view: 70.0,
        parallel: None,
        takes_in: [1.0; 2],
    });
    let clicked = |w: &mut World| press(w, 400.0, 300.0 - INSET / 2.0).0.len() > 2;
    assert!(clicked(&mut w));
    w.put(character, "Tool", &[]);
    assert!(!clicked(&mut w));
    w.set(gui, "ToolPunchThroughDistance", Value::Number(25.0));
    assert!(clicked(&mut w));
}

#[test]
fn the_engines_own_interface_is_over_the_games_whatever_its_order() {
    let mut w = World::new();
    let screen = w.screen;
    w.set(screen, "DisplayOrder", Value::Int(2_000_000_000));
    let game = button(&mut w, "Game", screen, 0, 0);
    let core = w.model.service("CoreGui").expect("made for the interface");
    let own = w.put(core, "ScreenGui", &[]);
    let ours = button(&mut w, "Ours", own, 0, 0);
    let low = w.put(core, "ScreenGui", &[("DisplayOrder", Value::Int(-1))]);
    w.refresh();
    let order: Vec<_> = w.gui.layers().iter().map(|layer| layer.id).collect();
    assert_eq!(order, [screen, low, own]);
    // What is drawn over it takes the press too, and still does once its order changed.
    w.set(own, "DisplayOrder", Value::Int(-5));
    w.refresh();
    let order: Vec<_> = w.gui.layers().iter().map(|layer| layer.id).collect();
    assert_eq!(order, [screen, own, low]);
    assert_eq!(w.gui.at([5.0, 5.0]), [ours, game]);
}

#[test]
fn a_button_with_negative_size_takes_clicks_where_it_lies() {
    let mut w = World::new();
    w.put(
        w.screen,
        "TextButton",
        &[
            ("Name", Value::string("Neg")),
            ("Position", px(200, 100)),
            ("Size", px(-80, -40)),
        ],
    );
    let (told, sunk) = press(&mut w, 150.0, 80.0);
    assert!(told.contains(&"Neg.Activated".to_owned()));
    assert!(sunk);
    let (told, sunk) = press(&mut w, 220.0, 120.0);
    assert!(told.is_empty() && !sunk);
    let (told, sunk) = press(&mut w, 100.0, 80.0);
    assert!(told.is_empty() && !sunk);
}

/// What lies over a button at the top left corner.
fn cover(w: &mut World, parent: InstanceId, class: &str, set: &[(&str, bool)]) -> InstanceId {
    let cover = w.put(
        parent,
        class,
        &[
            ("Name", Value::string("Cover")),
            ("Size", px(100, 40)),
            ("ZIndex", Value::Int(5)),
        ],
    );
    for (name, value) in set {
        w.set(cover, name, Value::Bool(*value));
    }
    cover
}

/// A press and release at the corner with a mouse button: what was told, and whether
/// each was kept from the game.
fn push(w: &mut World, button: MouseButton) -> (Vec<String>, [bool; 2]) {
    w.refresh();
    w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open);
    let down = w.gui.button_down(&mut w.model, button, false, &open);
    let up = w.gui.button_up(button, &open);
    let fires: Vec<_> = down.fires.into_iter().chain(up.fires).collect();
    (w.told(&fires), [down.sunk, up.sunk])
}

fn has(told: &[String], what: &str) -> bool {
    told.iter().any(|told| told == what)
}

/// As measured in Studio, with a button under a cover beside it, and in a layer above it.
#[test]
fn what_covers_a_button_stops_the_mouse_or_does_not() {
    const ON: &[(&str, bool)] = &[("Active", true)];
    const OFF: &[(&str, bool)] = &[("Active", false)];
    const OUT: &[(&str, bool)] = &[("Active", true), ("Interactable", false)];
    const MODAL: &[(&str, bool)] = &[("Active", false), ("Modal", true)];
    // The cover, whether it is told, and whether what is under it is clicked with the
    // first button and with the second: beside it, and in a layer below.
    let mut rows = vec![
        ("TextButton", ON, true, [[false; 2]; 2]),
        ("TextButton", OFF, true, [[false; 2]; 2]),
        ("ImageButton", OFF, true, [[false; 2]; 2]),
        ("TextButton", MODAL, true, [[false; 2]; 2]),
        ("TextButton", OUT, false, [[true; 2]; 2]),
        ("TextBox", ON, true, [[false, true], [false, false]]),
        ("TextBox", OFF, true, [[false, true], [false, true]]),
        ("TextBox", OUT, false, [[true; 2]; 2]),
        ("Frame", OUT, false, [[true; 2]; 2]),
    ];
    for class in [
        "Frame",
        "ScrollingFrame",
        "CanvasGroup",
        "ImageLabel",
        "TextLabel",
        "ViewportFrame",
    ] {
        rows.push((class, ON, true, [[true; 2], [false; 2]]));
        rows.push((class, OFF, true, [[true; 2]; 2]));
    }
    for (class, set, is_told, clicks) in rows {
        for (above, clicks) in [false, true].into_iter().zip(clicks) {
            let buttons = [(MouseButton::Left, 1), (MouseButton::Right, 2)];
            for ((button_of, number), clicked) in buttons.into_iter().zip(clicks) {
                let mut w = World::new();
                let screen = w.screen;
                button(&mut w, "Under", screen, 0, 0);
                let over = if above { w.another_screen(5.0) } else { screen };
                cover(&mut w, over, class, set);
                let (told, sunk) = push(&mut w, button_of);
                let what = format!("{class} {set:?} above: {above}, {button_of:?}: {told:?}");
                // Something took it, be it the cover or the button.
                assert_eq!(sunk, [true; 2], "{what}");
                for event in ["InputBegan", "InputEnded"] {
                    assert_eq!(has(&told, &format!("Cover.{event}")), is_told, "{what}");
                    assert_eq!(has(&told, &format!("Under.{event}")), clicked, "{what}");
                }
                for event in ["Down", "Up", "Click"] {
                    let name = format!("Under.MouseButton{number}{event}");
                    assert_eq!(has(&told, &name), clicked, "{what}");
                }
            }
        }
    }
}

#[test]
fn what_the_game_gets_of_a_press_on_one_object() {
    for (class, active, left, right) in [
        ("Frame", true, true, true),
        ("Frame", false, false, false),
        ("ScrollingFrame", false, false, false),
        ("TextButton", false, true, true),
        ("TextBox", true, true, true),
        ("TextBox", false, true, false),
    ] {
        let mut w = World::new();
        let screen = w.screen;
        let id = cover(&mut w, screen, class, &[("Active", active)]);
        assert_eq!(push(&mut w, MouseButton::Right).1, [right; 2], "{class}");
        assert_eq!(push(&mut w, MouseButton::Left).1, [left; 2], "{class}");
        let typed = (class == "TextBox").then_some(id);
        assert_eq!(w.gui.focused(), typed, "{class} {active}");
        w.set(id, "Interactable", Value::Bool(false));
        let (told, sunk) = push(&mut w, MouseButton::Left);
        assert!(!has(&told, "Cover.InputBegan") && sunk == [false; 2]);
        assert_eq!(w.gui.focused(), None);
    }
}

#[test]
fn a_text_box_under_an_active_frame_is_typed_in() {
    let mut w = World::new();
    let screen = w.screen;
    let under = w.put(screen, "TextBox", &[("Size", px(100, 40))]);
    cover(&mut w, screen, "Frame", &[("Active", true)]);
    push(&mut w, MouseButton::Left);
    assert_eq!(w.gui.focused(), Some(under));
}

#[test]
fn what_is_in_an_object_that_is_not_interactable_is_dead_too() {
    let mut w = World::new();
    let screen = w.screen;
    let out = [("Active", true), ("Interactable", false)];
    let frame = cover(&mut w, screen, "Frame", &out);
    button(&mut w, "B", frame, 0, 0);
    assert_eq!(push(&mut w, MouseButton::Left), (vec![], [false; 2]));
}

#[test]
fn an_active_cover_keeps_the_pointer_from_the_layers_below_it_alone() {
    for (above, active, reaches) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        let mut w = World::new();
        let screen = w.screen;
        button(&mut w, "Under", screen, 0, 0);
        let over = if above { w.another_screen(5.0) } else { screen };
        cover(&mut w, over, "Frame", &[("Active", active)]);
        w.refresh();
        let moved = w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open);
        let told = w.told(&moved.fires);
        for event in ["MouseEnter", "InputBegan", "InputChanged"] {
            assert!(has(&told, &format!("Cover.{event}")));
            assert_eq!(has(&told, &format!("Under.{event}")), reaches);
        }
        assert!(moved.sunk);
    }
}

#[test]
fn the_end_of_a_press_goes_to_what_was_pressed_and_to_the_game_by_where_it_is() {
    let mut w = World::new();
    let screen = w.screen;
    w.put(
        screen,
        "Frame",
        &[
            ("Name", Value::string("F")),
            ("Size", px(100, 40)),
            ("Active", Value::Bool(true)),
        ],
    );
    let mut press = |from: f32, to: f32| {
        w.refresh();
        w.gui.pointer_moved(&mut w.model, at(from, 5.0), &open);
        let down = w
            .gui
            .button_down(&mut w.model, MouseButton::Left, false, &open);
        w.gui.pointer_moved(&mut w.model, at(to, 5.0), &open);
        let up = w.gui.button_up(MouseButton::Left, &open);
        (down.sunk, w.told(&up.fires), up.sunk)
    };
    let ended = vec!["F.InputEnded".to_owned()];
    assert_eq!(press(5.0, 300.0), (true, ended.clone(), false));
    assert_eq!(press(300.0, 5.0), (false, ended, true));
}

#[test]
fn nothing_of_a_press_on_the_engines_own_interface_reaches_the_games() {
    for class in ["Frame", "ScrollingFrame", "TextButton", "TextBox"] {
        let mut w = World::new();
        let screen = w.screen;
        w.set(screen, "DisplayOrder", Value::Int(1_000_000));
        button(&mut w, "Under", screen, 0, 0);
        let core = w.model.service("CoreGui").expect("made for the interface");
        let own = w.put(core, "ScreenGui", &[]);
        cover(&mut w, own, class, &[("Active", true)]);
        for which in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let (told, sunk) = push(&mut w, which);
            assert!(!told.iter().any(|told| told.starts_with("Under")));
            assert_eq!(sunk, [true; 2]);
        }
        assert!(w.gui.wheel(&mut w.model, 1.0, &open).sunk);
        // Nor does its end, where the pointer has left it by then.
        w.gui
            .button_down(&mut w.model, MouseButton::Left, false, &open);
        w.gui.pointer_moved(&mut w.model, at(400.0, 300.0), &open);
        assert!(w.gui.button_up(MouseButton::Left, &open).sunk);
    }
}

#[test]
fn the_wheel_scrolls_through_what_covers_a_frame_but_not_through_another() {
    // The cover, whether it is in a layer above, and whether the frame under it scrolls.
    for (class, above, scrolls) in [
        ("Frame", false, true),
        ("TextButton", false, true),
        ("TextBox", false, true),
        ("Frame", true, false),
        ("ScrollingFrame", false, false),
    ] {
        let mut w = World::new();
        let screen = w.screen;
        let set = [("Size", px(100, 40)), ("CanvasSize", px(0, 500))];
        let under = w.put(screen, "ScrollingFrame", &set);
        let over = if above { w.another_screen(5.0) } else { screen };
        let cover = cover(&mut w, over, class, &[("Active", true)]);
        if class == "ScrollingFrame" {
            w.set(cover, "CanvasSize", px(0, 0));
        }
        w.refresh();
        w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open);
        assert!(w.gui.wheel(&mut w.model, -1.0, &open).sunk, "{class}");
        let [_, y] = w.pair(under, "CanvasPosition");
        assert_eq!(y > 0.0, scrolls, "{class} above: {above}");
    }
}

#[test]
fn a_frame_with_no_room_leaves_the_wheel_to_what_it_is_in() {
    let mut w = World::new();
    let screen = w.screen;
    let set = [("Size", px(100, 40)), ("CanvasSize", px(0, 500))];
    let outer = w.put(screen, "ScrollingFrame", &set);
    let set = [("Size", px(80, 30)), ("CanvasSize", px(0, 0))];
    w.put(outer, "ScrollingFrame", &set);
    w.refresh();
    w.gui.pointer_moved(&mut w.model, at(5.0, 5.0), &open);
    assert!(w.gui.wheel(&mut w.model, -1.0, &open).sunk);
    assert!(w.pair(outer, "CanvasPosition")[1] > 0.0);
}
