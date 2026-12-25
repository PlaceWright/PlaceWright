//! Dragging objects about with a `UIDragDetector`, and with `Draggable`.

mod support;

use placewright_core::input::{MouseButton, TouchPhase};
use placewright_core::{InstanceId, Value};
use placewright_gui::{Fire, INSET};
use support::{dim2, open, px, World};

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
