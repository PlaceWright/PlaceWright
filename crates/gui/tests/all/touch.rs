//! What fingers and a gamepad do to the interface.

use crate::support::{open, px, World};
use placewright_core::input::TouchPhase;
use placewright_core::{InstanceId, Value};
use placewright_gui::{Way, INSET};

fn touch(w: &mut World, phase: TouchPhase, x: f32, y: f32) -> (Vec<String>, bool) {
    w.refresh();
    let at = [x, y + INSET];
    let told = w.gui.touch(&mut w.model, 7, phase, at, &open);
    w.refresh();
    (w.told(&told.fires), told.sunk)
}

fn put(w: &mut World, class: &str, name: &str, parent: InstanceId, y: i32) -> InstanceId {
    w.put(
        parent,
        class,
        &[
            ("Name", Value::string(name)),
            ("Size", px(100, 40)),
            ("Position", px(0, y)),
        ],
    )
}

/// A frame of 200 by 100 with a canvas 500 high and a button at its top.
fn scrolling(w: &mut World) -> (InstanceId, InstanceId) {
    let frame = w.put(
        w.screen,
        "ScrollingFrame",
        &[
            ("Name", Value::string("Scroll")),
            ("Size", px(200, 100)),
            ("CanvasSize", px(0, 500)),
        ],
    );
    let button = put(w, "TextButton", "B", frame, 0);
    (frame, button)
}

fn canvas(w: &World, frame: InstanceId) -> f32 {
    match w.model.get(frame, "CanvasPosition").unwrap() {
        Value::Vector2([_, y]) => y,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_tap_clicks_a_button() {
    let mut w = World::new();
    let screen = w.screen;
    put(&mut w, "TextButton", "B", screen, 0);
    let (told, sunk) = touch(&mut w, TouchPhase::Began, 10.0, 10.0);
    assert_eq!(told, ["B.MouseEnter", "B.MouseButton1Down", "B.InputBegan"]);
    assert!(sunk);
    let (told, sunk) = touch(&mut w, TouchPhase::Ended, 10.0, 10.0);
    let expected = [
        "B.MouseButton1Up",
        "B.Activated",
        "B.MouseButton1Click",
        "B.InputEnded",
        "B.MouseLeave",
    ];
    assert_eq!(told, expected);
    assert!(sunk);
    // One the system took away clicks nothing.
    touch(&mut w, TouchPhase::Began, 10.0, 10.0);
    let (told, _) = touch(&mut w, TouchPhase::Cancelled, 10.0, 10.0);
    assert!(!told.contains(&"B.Activated".to_owned()));
    assert!(!touch(&mut w, TouchPhase::Began, 400.0, 400.0).1);
}

#[test]
fn a_finger_scrolls_and_the_canvas_glides_on() {
    let mut w = World::new();
    let (frame, _) = scrolling(&mut w);
    touch(&mut w, TouchPhase::Began, 10.0, 30.0);
    w.gui.glide(&mut w.model, 1.0 / 60.0);
    touch(&mut w, TouchPhase::Moved, 10.0, 10.0);
    assert_eq!(canvas(&w, frame), 20.0);
    let (told, _) = touch(&mut w, TouchPhase::Ended, 10.0, 10.0);
    assert!(!told.contains(&"B.Activated".to_owned()), "{told:?}");
    for _ in 0..600 {
        w.gui.glide(&mut w.model, 1.0 / 60.0);
        w.refresh();
    }
    let rest = canvas(&w, frame);
    assert!(rest > 100.0 && rest <= 400.0, "{rest}");
    w.gui.glide(&mut w.model, 1.0);
    assert_eq!(canvas(&w, frame), rest);
}

#[test]
fn a_text_box_is_typed_in_after_a_tap() {
    let mut w = World::new();
    let screen = w.screen;
    let boxed = put(&mut w, "TextBox", "T", screen, 0);
    touch(&mut w, TouchPhase::Began, 10.0, 10.0);
    assert_eq!(w.gui.focused(), None);
    touch(&mut w, TouchPhase::Ended, 10.0, 10.0);
    assert_eq!(w.gui.focused(), Some(boxed));
    touch(&mut w, TouchPhase::Began, 400.0, 400.0);
    assert_eq!(w.gui.focused(), None);
}

#[test]
fn the_selection_goes_to_the_nearest_that_way() {
    let mut w = World::new();
    let screen = w.screen;
    let [a, b, c] = [("A", 0), ("B", 60), ("C", 120)]
        .map(|(name, y)| put(&mut w, "TextButton", name, screen, y));
    let aside = put(&mut w, "TextButton", "Aside", screen, 60);
    w.set(aside, "Position", px(300, 60));
    w.refresh();
    assert_eq!(w.gui.first_choice(&w.model, None), Some(a));
    assert_eq!(w.gui.next_choice(&w.model, a, Way::Down), Some(b));
    assert_eq!(w.gui.next_choice(&w.model, b, Way::Right), Some(aside));
    assert_eq!(w.gui.next_choice(&w.model, a, Way::Up), None);
    w.set(a, "NextSelectionDown", Value::Instance(Some(c)));
    assert_eq!(w.gui.next_choice(&w.model, a, Way::Down), Some(c));
    w.set(c, "SelectionOrder", Value::Int(-1));
    assert_eq!(w.gui.first_choice(&w.model, None), Some(c));
    w.set(b, "Selectable", Value::Bool(false));
    assert!(!w.gui.is_selectable(&w.model, b));
}

#[test]
fn a_group_keeps_the_selection_until_it_may_leave() {
    let mut w = World::new();
    let screen = w.screen;
    let group = put(&mut w, "Frame", "Group", screen, 0);
    w.set(group, "SelectionGroup", Value::Bool(true));
    let inside = put(&mut w, "TextButton", "In", group, 0);
    let out = put(&mut w, "TextButton", "Out", screen, 100);
    w.refresh();
    assert_eq!(w.gui.next_choice(&w.model, inside, Way::Down), Some(out));
    let stop = w.item("SelectionBehavior", 1);
    w.set(group, "SelectionBehaviorDown", stop);
    assert_eq!(w.gui.next_choice(&w.model, inside, Way::Down), None);
}

#[test]
fn what_is_selected_is_scrolled_into_view_and_pressed() {
    let mut w = World::new();
    let (frame, _) = scrolling(&mut w);
    let low = put(&mut w, "TextButton", "Low", frame, 200);
    w.refresh();
    w.gui.show_choice(&mut w.model, low);
    w.refresh();
    assert_eq!(canvas(&w, frame), 140.0);
    w.gui.press_choice(&mut w.model, low, true);
    let up = w.gui.press_choice(&mut w.model, low, false);
    let told = w.told(&up.fires);
    assert_eq!(
        told,
        [
            "Low.InputEnded",
            "Low.MouseButton1Up",
            "Low.MouseButton1Click",
            "Low.Activated"
        ]
    );
    assert!(w.gui.scroll_choice(&mut w.model, low, [0.0, -500.0]));
    assert_eq!(canvas(&w, frame), 0.0);
}

#[test]
fn a_canvas_is_drawn_past_its_end_and_springs_back() {
    let mut w = World::new();
    let (frame, button) = scrolling(&mut w);
    let top = |w: &mut World| w.lies(button)[1];
    touch(&mut w, TouchPhase::Began, 10.0, 30.0);
    touch(&mut w, TouchPhase::Moved, 10.0, 80.0);
    let drawn = top(&mut w);
    assert!(drawn > 10.0 && drawn < 50.0, "{drawn}");
    assert_eq!(canvas(&w, frame), 0.0);
    w.gui.glide(&mut w.model, 0.2);
    touch(&mut w, TouchPhase::Ended, 10.0, 80.0);
    for _ in 0..120 {
        w.gui.glide(&mut w.model, 1.0 / 60.0);
    }
    assert_eq!(top(&mut w), 0.0);
    // One that is never elastic stops at its end.
    let never = w.item("ElasticBehavior", 2);
    w.set(frame, "ElasticBehavior", never);
    touch(&mut w, TouchPhase::Began, 10.0, 30.0);
    touch(&mut w, TouchPhase::Moved, 10.0, 80.0);
    assert_eq!(top(&mut w), 0.0);
    touch(&mut w, TouchPhase::Ended, 10.0, 80.0);
    // One with nothing to scroll is drawn along only if it always is.
    w.set(frame, "CanvasSize", px(0, 0));
    for (number, moves) in [(0, false), (1, true)] {
        let item = w.item("ElasticBehavior", number);
        w.set(frame, "ElasticBehavior", item);
        touch(&mut w, TouchPhase::Began, 10.0, 30.0);
        touch(&mut w, TouchPhase::Moved, 10.0, 80.0);
        assert_eq!(top(&mut w) > 5.0, moves);
        touch(&mut w, TouchPhase::Ended, 10.0, 80.0);
    }
}

#[test]
fn a_finger_held_on_a_button_is_a_second_use() {
    let mut w = World::new();
    let screen = w.screen;
    put(&mut w, "TextButton", "B", screen, 0);
    touch(&mut w, TouchPhase::Began, 10.0, 10.0);
    w.gui.glide(&mut w.model, 0.3);
    assert!(w.gui.advance(0.1).is_empty());
    w.gui.glide(&mut w.model, 0.3);
    let fires = w.gui.advance(0.1);
    assert_eq!(w.told(&fires), ["B.SecondaryActivated"]);
    w.gui.glide(&mut w.model, 2.0);
    assert!(w.gui.advance(0.1).is_empty());
}

#[test]
fn the_selection_goes_from_page_to_page() {
    let mut w = World::new();
    let screen = w.screen;
    let pages = w.put(screen, "Frame", &[("Size", px(400, 200))]);
    let layout = w.put(pages, "UIPageLayout", &[("Name", Value::string("L"))]);
    let [one, two] = ["1", "2"].map(|name| {
        let page = w.put(
            pages,
            "Frame",
            &[
                ("Name", Value::string(name)),
                ("Size", crate::support::dim2(1.0, 0, 1.0, 0)),
            ],
        );
        put(&mut w, "TextButton", name, page, 0)
    });
    w.refresh();
    assert_eq!(w.gui.next_choice(&w.model, one, Way::Right), Some(two));
    assert_eq!(w.gui.next_choice(&w.model, one, Way::Left), None);
    w.gui.show_choice(&mut w.model, two);
    let fires = w.gui.advance(0.1);
    assert_eq!(w.told(&fires), ["L.PageLeave", "L.PageEnter"]);
    let (fires, next) = w.gui.turn_choice(&mut w.model, two, false).unwrap();
    assert_eq!((fires.len(), next), (2, Some(one)));
    w.set(layout, "GamepadInputEnabled", Value::Bool(false));
    w.refresh();
    assert!(w.gui.turn_choice(&mut w.model, one, true).is_none());
}

/// As measured in Studio: a tap stops at what is `Active`, whatever it is, and goes on
/// through what is not, a button too.
#[test]
fn what_covers_a_button_stops_a_finger_or_does_not() {
    // The cover, whether it is `Active`, and of the button under it whether it is told of
    // the finger going down, is clicked, and of both when the cover is in a layer above.
    for (class, active, down, clicked, above) in [
        ("Frame", true, true, false, [false, false]),
        ("Frame", false, true, true, [true, true]),
        ("TextButton", true, false, false, [false, false]),
        ("TextButton", false, false, true, [false, true]),
        ("TextBox", true, true, false, [true, false]),
        ("TextBox", false, true, true, [true, true]),
    ] {
        for (is_above, [down, clicked]) in [(false, [down, clicked]), (true, above)] {
            let mut w = World::new();
            let screen = w.screen;
            put(&mut w, "TextButton", "Under", screen, 0);
            let over = if is_above {
                w.another_screen(5.0)
            } else {
                screen
            };
            let cover = put(&mut w, class, "Cover", over, 0);
            w.set(cover, "ZIndex", Value::Int(5));
            w.set(cover, "Active", Value::Bool(active));
            let (mut told, sunk) = touch(&mut w, TouchPhase::Began, 10.0, 10.0);
            assert!(sunk);
            told.extend(touch(&mut w, TouchPhase::Ended, 10.0, 10.0).0);
            let what = format!("{class} {active} above: {is_above}: {told:?}");
            let has = |name: &str| told.contains(&name.to_owned());
            assert!(has("Cover.InputBegan"), "{what}");
            assert_eq!(has("Under.MouseButton1Down"), down, "{what}");
            assert_eq!(has("Under.MouseButton1Up"), down, "{what}");
            for event in ["InputBegan", "InputEnded", "MouseButton1Click", "Activated"] {
                assert_eq!(has(&format!("Under.{event}")), clicked, "{what}");
            }
            assert_eq!(has("Cover.MouseButton1Click"), class == "TextButton");
            assert_eq!(
                w.gui.focused(),
                (class == "TextBox" && active).then_some(cover)
            );
        }
    }
}
