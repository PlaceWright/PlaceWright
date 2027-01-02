//! Dragging objects about with a `UIDragDetector`, and with `Draggable`.

use crate::support::{dim2, open, px, World};
use placewright_core::input::{MouseButton, TouchPhase};
use placewright_core::{InstanceId, Value};
use placewright_gui::{Fire, INSET};

fn down(w: &mut World, x: f32, y: f32) -> Vec<Fire> {
    w.refresh();
    let at = [x, y + INSET];
    w.gui.pointer_moved(&mut w.model, at, &open);
    let told = w
        .gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    w.refresh();
    told.fires
}

fn to(w: &mut World, x: f32, y: f32) -> Vec<Fire> {
    w.refresh();
    let told = w.gui.pointer_moved(&mut w.model, [x, y + INSET], &open);
    w.refresh();
    told.fires
}

fn up(w: &mut World) -> Vec<Fire> {
    let told = w.gui.button_up(MouseButton::Left, &open);
    w.refresh();
    told.fires
}

/// A frame of 100 by 40 at (100, 100) with a detector in it.
fn handle(w: &mut World, parent: InstanceId, set: &[(&str, Value)]) -> (InstanceId, InstanceId) {
    let frame = w.put(
        parent,
        "Frame",
        &[
            ("Name", Value::string("F")),
            ("Size", px(100, 40)),
            ("Position", px(100, 100)),
        ],
    );
    let detector = w.put(frame, "UIDragDetector", &[("Name", Value::string("D"))]);
    for (name, value) in set {
        w.set(detector, name, value.clone());
    }
    (frame, detector)
}

fn v2(x: f32, y: f32) -> Value {
    Value::Vector2([x, y])
}

#[test]
fn an_object_goes_with_the_pointer_and_its_detector_tells() {
    let mut w = World::new();
    let screen = w.screen;
    let (frame, detector) = handle(&mut w, screen, &[]);
    let fires = down(&mut w, 110.0, 110.0);
    assert!(w.told(&fires).contains(&"D.DragStart".to_owned()));
    let fires = to(&mut w, 140.0, 105.0);
    assert!(w.told(&fires).contains(&"D.DragContinue".to_owned()));
    assert_eq!(w.lies(frame), [130.0, 95.0, 100.0, 40.0]);
    let fires = up(&mut w);
    assert!(w.told(&fires).contains(&"D.DragEnd".to_owned()));
    to(&mut w, 400.0, 400.0);
    assert_eq!(w.lies(frame), [130.0, 95.0, 100.0, 40.0]);
    assert_eq!(w.model.get(detector, "DragUDim2").unwrap(), px(30, -5));
    // One that is off is no handle.
    w.set(detector, "Enabled", Value::Bool(false));
    down(&mut w, 140.0, 100.0);
    to(&mut w, 200.0, 200.0);
    assert_eq!(w.lies(frame), [130.0, 95.0, 100.0, 40.0]);
}

#[test]
fn a_detector_moves_by_scale_or_only_tells() {
    let mut w = World::new();
    let screen = w.screen;
    let by_scale = w.item("UIDragDetectorResponseStyle", 1);
    let (frame, detector) = handle(&mut w, screen, &[("ResponseStyle", by_scale)]);
    down(&mut w, 110.0, 110.0);
    to(&mut w, 190.0, 170.0);
    up(&mut w);
    assert_eq!(w.lies(frame), [180.0, 160.0, 100.0, 40.0]);
    assert_eq!(
        w.model.get(frame, "Position").unwrap(),
        dim2(0.1, 100, 0.1, 100)
    );
    let only_tells = w.item("UIDragDetectorResponseStyle", 2);
    w.set(detector, "ResponseStyle", only_tells);
    down(&mut w, 190.0, 170.0);
    to(&mut w, 200.0, 170.0);
    up(&mut w);
    assert_eq!(w.lies(frame), [180.0, 160.0, 100.0, 40.0]);
    assert_eq!(
        w.model.get(detector, "DragUDim2").unwrap(),
        dim2(0.1, 10, 0.1, 0)
    );
}

#[test]
fn a_line_and_its_limits_hold_through_every_drag() {
    let mut w = World::new();
    let screen = w.screen;
    let line = w.item("UIDragDetectorDragStyle", 1);
    let set = [
        ("DragStyle", line),
        ("MaxDragTranslation", px(50, 0)),
        ("DragAxis", v2(1.0, 0.0)),
    ];
    let (frame, _) = handle(&mut w, screen, &set);
    down(&mut w, 110.0, 110.0);
    to(&mut w, 140.0, 300.0);
    assert_eq!(w.lies(frame)[..2], [130.0, 100.0]);
    up(&mut w);
    down(&mut w, 140.0, 110.0);
    to(&mut w, 240.0, 110.0);
    assert_eq!(w.lies(frame)[..2], [150.0, 100.0]);
    to(&mut w, 0.0, 110.0);
    assert_eq!(w.lies(frame)[..2], [100.0, 100.0]);
}

#[test]
fn a_dial_turns_with_the_pointer_and_stops_at_its_limits() {
    let mut w = World::new();
    let screen = w.screen;
    let round = w.item("UIDragDetectorDragStyle", 2);
    let set = [
        ("DragStyle", round),
        ("MinDragAngle", Value::Number(-10.0)),
        ("MaxDragAngle", Value::Number(90.0)),
    ];
    let (frame, detector) = handle(&mut w, screen, &set);
    let turned = |w: &World| match w.model.get(frame, "Rotation").unwrap() {
        Value::Number(n) => n.round(),
        other => panic!("{other:?}"),
    };
    // Its middle is at (150, 120).
    down(&mut w, 190.0, 120.0);
    to(&mut w, 180.0, 150.0);
    assert_eq!(turned(&w), 45.0);
    to(&mut w, 120.0, 150.0);
    assert_eq!(turned(&w), 90.0);
    to(&mut w, 180.0, 150.0);
    to(&mut w, 180.0, 90.0);
    assert_eq!(turned(&w), -10.0);
    up(&mut w);
    // A script turns it on, and moves it.
    w.set(detector, "DragRotation", Value::Number(0.0));
    w.set(detector, "DragUDim2", px(5, 6));
    assert_eq!(w.lies(frame)[..2], [105.0, 106.0]);
    assert_eq!(turned(&w), 0.0);
}

#[test]
fn bounds_keep_all_of_it_in_or_only_where_it_is_held() {
    let mut w = World::new();
    let screen = w.screen;
    let bounds = w.put(screen, "Frame", &[("Size", px(300, 300))]);
    let set = [("BoundingUI", Value::Instance(Some(bounds)))];
    let (frame, detector) = handle(&mut w, screen, &set);
    down(&mut w, 110.0, 110.0);
    to(&mut w, 700.0, 110.0);
    assert_eq!(w.lies(frame)[..2], [200.0, 100.0]);
    to(&mut w, 110.0, -30.0);
    assert_eq!(w.lies(frame)[..2], [100.0, 0.0]);
    up(&mut w);
    let held = w.item("UIDragDetectorBoundingBehavior", 2);
    w.set(detector, "BoundingBehavior", held);
    down(&mut w, 110.0, 10.0);
    to(&mut w, 700.0, 10.0);
    assert_eq!(w.lies(frame)[..2], [290.0, 0.0]);
}

#[test]
fn a_turned_parent_moves_it_in_its_own_space() {
    let mut w = World::new();
    let screen = w.screen;
    let parent = w.put(
        screen,
        "Frame",
        &[("Size", px(400, 400)), ("Rotation", Value::Number(90.0))],
    );
    let (frame, detector) = handle(&mut w, parent, &[]);
    // It is at (280, 150) round its middle, seen from the screen.
    down(&mut w, 280.0, 150.0);
    to(&mut w, 280.0, 180.0);
    assert_eq!(w.model.get(frame, "Position").unwrap(), px(130, 100));
    assert_eq!(w.model.get(detector, "DragUDim2").unwrap(), px(30, 0));
}

#[test]
fn a_finger_and_the_older_property_drag_too() {
    let mut w = World::new();
    let screen = w.screen;
    let (frame, _) = handle(&mut w, screen, &[]);
    let touch = |w: &mut World, phase, x: f32, y: f32| {
        w.refresh();
        let at = [x, y + INSET];
        let sunk = w.gui.touch(&mut w.model, 3, phase, at, &open).sunk;
        w.refresh();
        sunk
    };
    assert!(touch(&mut w, TouchPhase::Began, 110.0, 110.0));
    touch(&mut w, TouchPhase::Moved, 120.0, 130.0);
    touch(&mut w, TouchPhase::Ended, 120.0, 130.0);
    assert_eq!(w.lies(frame)[..2], [110.0, 120.0]);
    let older = w.put(
        w.screen,
        "Frame",
        &[
            ("Name", Value::string("Old")),
            ("Size", px(50, 50)),
            ("Active", Value::Bool(true)),
            ("Draggable", Value::Bool(true)),
        ],
    );
    down(&mut w, 10.0, 10.0);
    to(&mut w, 30.0, 10.0);
    let fires = up(&mut w);
    assert_eq!(w.lies(older)[..2], [20.0, 0.0]);
    assert!(w.told(&fires).contains(&"Old.DragStopped".to_owned()));
}

#[test]
fn a_script_has_its_say_before_the_motion_is_made() {
    let mut w = World::new();
    let screen = w.screen;
    let (frame, detector) = handle(&mut w, screen, &[]);
    w.gui.set_scripted_drag(detector, true);
    down(&mut w, 110.0, 110.0);
    to(&mut w, 120.0, 110.0);
    assert_eq!(w.lies(frame)[..2], [100.0, 100.0]);
    let mut asked = w.gui.take_proposals();
    assert_eq!(asked.len(), 1);
    assert_eq!(Value::UDim2(asked[0].position), px(110, 100));
    let Value::UDim2(at) = px(200, 150) else {
        unreachable!()
    };
    asked[0].position = at;
    asked[0].rotation = 15.0;
    let ask = asked.remove(0);
    w.gui.make_proposed(&mut w.model, &ask, None, None);
    assert_eq!(w.lies(frame)[..2], [200.0, 150.0]);
    assert_eq!(w.model.get(frame, "Rotation").unwrap(), Value::Number(15.0));
    let Value::UDim2(by) = px(-10, 0) else {
        unreachable!()
    };
    let ask = placewright_gui::Proposal {
        position: by,
        rotation: 0.0,
        ..ask
    };
    w.gui.make_proposed(&mut w.model, &ask, Some(true), None);
    assert_eq!(w.lies(frame)[..2], [190.0, 150.0]);
    assert_eq!(
        w.gui.drag_reference(detector).map(|(_, turned)| turned),
        Some(15.0)
    );
}

#[test]
fn what_is_selected_is_pushed_at_its_speed() {
    let mut w = World::new();
    let screen = w.screen;
    let (frame, detector) = handle(&mut w, screen, &[]);
    w.refresh();
    let (able, fires) = w.gui.push_choice(&mut w.model, frame, [1.0, 0.0], 0.5);
    assert!(able);
    assert_eq!(w.told(&fires), ["D.DragStart", "D.DragContinue"]);
    assert_eq!(w.lies(frame)[..2], [250.0, 100.0]);
    let fires = w.gui.rest_choice();
    assert_eq!(w.told(&fires), ["D.DragEnd"]);
    w.set(detector, "Selectable", Value::Bool(false));
    assert!(!w.gui.push_choice(&mut w.model, frame, [1.0, 0.0], 0.5).0);
}

/// A clear frame over a whole screen, as one that fades it in, lets presses through to
/// what is under it, and the drags that begin with them.
#[test]
fn what_lets_a_press_through_does_not_keep_what_is_under_it_from_being_dragged() {
    for finger in [false, true] {
        let mut w = World::new();
        let slot = w.put(
            w.screen,
            "Frame",
            &[
                ("Name", Value::string("Slot")),
                ("Size", px(50, 50)),
                ("Active", Value::Bool(true)),
                ("Draggable", Value::Bool(true)),
                ("ZIndex", Value::Number(4.0)),
            ],
        );
        let curtain = [
            ("Name", Value::string("Curtain")),
            ("Size", dim2(1.0, 0, 1.0, 0)),
            ("BackgroundTransparency", Value::Number(1.0)),
            ("ZIndex", Value::Number(10.0)),
        ];
        w.put(w.screen, "Frame", &curtain);
        if finger {
            for (phase, x) in [
                (TouchPhase::Began, 10.0),
                (TouchPhase::Moved, 30.0),
                (TouchPhase::Ended, 30.0),
            ] {
                w.refresh();
                w.gui
                    .touch(&mut w.model, 3, phase, [x, 10.0 + INSET], &open);
            }
            w.refresh();
        } else {
            down(&mut w, 10.0, 10.0);
            to(&mut w, 30.0, 10.0);
            let fires = up(&mut w);
            assert!(w.told(&fires).contains(&"Slot.DragStopped".to_owned()));
        }
        assert_eq!(w.lies(slot)[..2], [20.0, 0.0], "by finger: {finger}");
    }
}

/// By a finger, as in Studio: a frame that scrolls does so, and neither the window it is
/// in nor what lies under it is dragged. That holds with its `Active` off too.
#[test]
fn a_finger_scrolls_a_frame_and_drags_nothing_under_or_round_it() {
    for active in [false, true] {
        for round in [false, true] {
            let mut w = World::new();
            let screen = w.screen;
            let (dragged, _) = handle(&mut w, screen, &[]);
            w.set(dragged, "Size", px(100, 100));
            let (parent, at) = if round { (dragged, 0) } else { (screen, 100) };
            let scroll = w.put(
                parent,
                "ScrollingFrame",
                &[
                    ("Size", px(100, 100)),
                    ("Position", px(at, at)),
                    ("CanvasSize", px(100, 600)),
                    ("Active", Value::Bool(active)),
                    ("ZIndex", Value::Number(5.0)),
                ],
            );
            for (phase, y) in [
                (TouchPhase::Began, 180.0),
                (TouchPhase::Moved, 160.0),
                (TouchPhase::Moved, 130.0),
                (TouchPhase::Ended, 130.0),
            ] {
                w.refresh();
                w.gui
                    .touch(&mut w.model, 4, phase, [120.0, y + INSET], &open);
            }
            w.refresh();
            let case = format!("active: {active}, round: {round}");
            assert_eq!(w.lies(dragged)[..2], [100.0, 100.0], "{case}");
            let canvas = w.model.get(scroll, "CanvasPosition").unwrap();
            assert_eq!(canvas, v2(0.0, 50.0), "{case}");
        }
    }
}

/// An item in a window that can itself be dragged, both under a clear frame.
#[test]
fn an_item_is_dragged_before_the_window_round_what_covers_it() {
    let mut w = World::new();
    let screen = w.screen;
    let (window, _) = handle(&mut w, screen, &[]);
    let (item, _) = handle(&mut w, window, &[]);
    w.set(item, "Position", px(0, 0));
    let cover = [("Size", px(100, 40)), ("ZIndex", Value::Number(9.0))];
    w.put(window, "Frame", &cover);
    down(&mut w, 110.0, 110.0);
    to(&mut w, 130.0, 110.0);
    up(&mut w);
    assert_eq!(w.lies(window)[..2], [100.0, 100.0]);
    assert_eq!(w.lies(item)[..2], [120.0, 100.0]);
}

/// What is under a press, and whether the mouse or a finger still drags it. Each row is
/// what Studio does with a detector, and with `Draggable` where that was tried.
#[test]
fn what_covers_an_object_stops_a_drag_of_it_or_does_not() {
    /// Where the cover is: beside what is dragged, in it, or in a `ScreenGui` above.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum At {
        Beside,
        Inside,
        Above,
    }
    use At::{Above, Beside, Inside};
    // The cover's class, where it is, what is set of it, and whether the mouse drags what
    // is under it, and a finger. `None` is what was not measured.
    type Row = (
        &'static str,
        At,
        &'static [(&'static str, bool)],
        Option<bool>,
        Option<bool>,
    );
    const ON: &[(&str, bool)] = &[("Active", true)];
    const OFF: &[(&str, bool)] = &[("Active", false)];
    const OUT: &[(&str, bool)] = &[("Active", true), ("Interactable", false)];
    const MODAL: &[(&str, bool)] = &[("Active", false), ("Modal", true)];
    let (yes, no) = (Some(true), Some(false));
    let mut rows: Vec<Row> = vec![
        ("TextBox", Beside, ON, no, None),
        ("TextBox", Beside, OFF, no, yes),
        ("TextBox", Beside, OUT, yes, None),
        ("TextButton", Beside, MODAL, no, yes),
        ("TextBox", Inside, ON, no, no),
        ("TextBox", Inside, OFF, no, None),
        ("TextButton", Inside, ON, no, no),
        ("TextButton", Inside, OFF, no, yes),
        ("TextButton", Inside, OUT, yes, None),
        ("Frame", Inside, ON, yes, no),
        ("TextLabel", Inside, ON, yes, None),
        ("ScrollingFrame", Inside, ON, yes, None),
        ("Frame", Above, ON, no, no),
        ("Frame", Above, OFF, yes, yes),
        ("Frame", Above, OUT, yes, yes),
        ("TextLabel", Above, ON, no, None),
        ("TextLabel", Above, OFF, yes, None),
        ("ScrollingFrame", Above, ON, no, None),
        ("ScrollingFrame", Above, OFF, yes, None),
        ("ViewportFrame", Above, ON, no, None),
        ("TextBox", Above, OFF, no, None),
        ("TextButton", Above, ON, no, None),
        ("TextButton", Above, OFF, no, None),
        ("TextButton", Above, OUT, yes, None),
    ];
    for class in [
        "Frame",
        "ScrollingFrame",
        "CanvasGroup",
        "ImageLabel",
        "TextLabel",
        "ViewportFrame",
    ] {
        let finger = ["Frame", "ScrollingFrame", "TextLabel"].contains(&class);
        rows.push((class, Beside, ON, yes, finger.then_some(false)));
        rows.push((
            class,
            Beside,
            OFF,
            yes,
            (class == "TextLabel").then_some(true),
        ));
    }
    for class in ["ImageButton", "TextButton"] {
        let finger = class == "TextButton";
        rows.push((class, Beside, ON, no, finger.then_some(false)));
        rows.push((class, Beside, OFF, no, finger.then_some(true)));
        rows.push((class, Beside, OUT, yes, finger.then_some(true)));
    }
    for (class, at, set, mouse, finger) in rows {
        for (by_finger, dragged) in [(false, mouse), (true, finger)] {
            let Some(dragged) = dragged else { continue };
            for older in [false, true] {
                let mut w = World::new();
                let screen = w.screen;
                let (frame, detector) = handle(&mut w, screen, &[]);
                if older {
                    w.set(detector, "Enabled", Value::Bool(false));
                    w.set(frame, "Active", Value::Bool(true));
                    w.set(frame, "Draggable", Value::Bool(true));
                }
                let (parent, place) = match at {
                    Beside => (screen, px(100, 100)),
                    Inside => (frame, px(0, 0)),
                    Above => {
                        let over = w.another_screen(10.0);
                        (over, px(100, 100))
                    }
                };
                let mut all = vec![
                    ("Size", px(100, 40)),
                    ("Position", place),
                    ("CanvasSize", px(0, 0)),
                    ("ZIndex", Value::Number(5.0)),
                ];
                all.retain(|(name, _)| *name != "CanvasSize" || class == "ScrollingFrame");
                all.extend(set.iter().map(|(name, on)| (*name, Value::Bool(*on))));
                w.put(parent, class, &all);
                let case = format!("{class} {at:?} {set:?}, finger {by_finger}, older {older}");
                let pressed = if by_finger {
                    let mut told = Vec::new();
                    for (phase, x) in [(TouchPhase::Began, 110.0), (TouchPhase::Moved, 130.0)] {
                        w.refresh();
                        let at = [x, 110.0 + INSET];
                        let response = w.gui.touch(&mut w.model, 3, phase, at, &open);
                        told.push(response.sunk);
                    }
                    w.refresh();
                    told[0]
                } else {
                    w.refresh();
                    let at = [110.0, 110.0 + INSET];
                    w.gui.pointer_moved(&mut w.model, at, &open);
                    let told = w
                        .gui
                        .button_down(&mut w.model, MouseButton::Left, false, &open);
                    to(&mut w, 130.0, 110.0);
                    told.sunk
                };
                let x = if dragged { 120.0 } else { 100.0 };
                assert_eq!(w.lies(frame)[..2], [x, 100.0], "{case}");
                // A drag is never the world's as well.
                assert!(pressed || !dragged, "{case}");
            }
        }
    }
}

/// `InputSink` stops no drag, `Draggable` needs `Active`, and what is not `Interactable`
/// is not dragged.
#[test]
fn what_keeps_an_object_itself_from_being_dragged() {
    for sink in [1, 100] {
        for above in [false, true] {
            let mut w = World::new();
            let screen = w.screen;
            let (frame, _) = handle(&mut w, screen, &[]);
            let sink = w.item("InputSink", sink);
            let parent = if above {
                w.another_screen(10.0)
            } else {
                screen
            };
            let cover = [
                ("Size", px(400, 400)),
                ("ZIndex", Value::Number(5.0)),
                ("InputSink", sink),
            ];
            w.put(parent, "Frame", &cover);
            down(&mut w, 110.0, 110.0);
            to(&mut w, 130.0, 110.0);
            assert_eq!(w.lies(frame)[..2], [120.0, 100.0], "above: {above}");
        }
    }
    let mut w = World::new();
    let screen = w.screen;
    let (frame, detector) = handle(&mut w, screen, &[]);
    w.set(frame, "Interactable", Value::Bool(false));
    down(&mut w, 110.0, 110.0);
    to(&mut w, 130.0, 110.0);
    up(&mut w);
    assert_eq!(w.lies(frame)[..2], [100.0, 100.0]);
    w.set(frame, "Interactable", Value::Bool(true));
    w.set(detector, "Enabled", Value::Bool(false));
    w.set(frame, "Draggable", Value::Bool(true));
    down(&mut w, 110.0, 110.0);
    to(&mut w, 130.0, 110.0);
    assert_eq!(w.lies(frame)[..2], [100.0, 100.0]);
}

/// An `Active` frame keeps the press from the world, and what is under it is told of it
/// too, whether or not it is dragged.
#[test]
fn an_active_frame_over_what_is_dragged_keeps_the_press_from_the_world() {
    let mut w = World::new();
    let screen = w.screen;
    handle(&mut w, screen, &[]);
    let cover = [
        ("Name", Value::string("Cover")),
        ("Size", px(400, 400)),
        ("ZIndex", Value::Number(5.0)),
        ("Active", Value::Bool(true)),
    ];
    w.put(screen, "Frame", &cover);
    w.refresh();
    for (x, drags) in [(110.0, true), (300.0, false)] {
        let at = [x, 110.0 + INSET];
        w.gui.pointer_moved(&mut w.model, at, &open);
        let told = w
            .gui
            .button_down(&mut w.model, MouseButton::Left, false, &open);
        assert!(told.sunk);
        let fires = w.told(&told.fires);
        assert!(fires.contains(&"Cover.InputBegan".to_owned()), "{fires:?}");
        let under = fires.contains(&"F.InputBegan".to_owned());
        assert_eq!(under, drags, "{fires:?}");
        assert_eq!(
            fires.contains(&"D.DragStart".to_owned()),
            drags,
            "{fires:?}"
        );
        assert!(w.gui.button_up(MouseButton::Left, &open).sunk);
    }
}
