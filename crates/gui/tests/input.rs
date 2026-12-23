//! What the pointer and the keyboard do.

mod support;

use placewright_core::input::{Key, MouseButton};
use placewright_core::{InstanceId, Value};
use placewright_gui::{Camera, Held, INSET};
use support::{open, px, World};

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
            "B.InputBegan",
            "B.MouseButton1Down",
            "B.InputEnded",
            "B.MouseButton1Up",
            "B.MouseButton1Click",
            "B.Activated"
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
    assert_eq!(w.told(&up.fires), ["B.InputEnded", "B.MouseButton1Up"]);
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
