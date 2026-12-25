//! Typing in a `TextBox` as a host serves it: the clipboard, what an input method
//! composes, and what an on-screen keyboard is told.

use std::cell::RefCell;
use std::rc::Rc;

use crate::support::{open, px, World};
use placewright_core::input::{InputEvent, Key, MouseButton, TouchPhase};
use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};
use placewright_gui::{Camera, Clipboard, Edit, Held, ReturnKey, TextKind, INSET};

const PLAIN: Held = Held {
    shift: false,
    control: false,
};
const CONTROL: Held = Held {
    shift: false,
    control: true,
};

struct Board(Rc<RefCell<Option<String>>>);

impl Clipboard for Board {
    fn put(&mut self, text: &str) {
        *self.0.borrow_mut() = Some(text.to_owned());
    }

    fn text(&mut self) -> Option<String> {
        self.0.borrow().clone()
    }
}

fn text_box(w: &mut World, set: &[(&str, Value)]) -> InstanceId {
    let screen = w.screen;
    let first = [
        ("Name", Value::string("Box")),
        ("Size", px(300, 40)),
        ("ClearTextOnFocus", Value::Bool(false)),
    ];
    let set: Vec<_> = first.into_iter().chain(set.iter().cloned()).collect();
    w.put(screen, "TextBox", &set)
}

/// A box with this text, typed in, with the caret at the end.
fn typing(text: &str, set: &[(&str, Value)]) -> (World, InstanceId) {
    let mut w = World::new();
    let set: Vec<_> = [("Text", Value::string(text))]
        .into_iter()
        .chain(set.iter().cloned())
        .collect();
    let id = text_box(&mut w, &set);
    w.refresh();
    let fires = w.gui.capture(&mut w.model, id);
    assert_eq!(w.told(&fires), ["Box.Focused"]);
    w.refresh();
    (w, id)
}

/// Hands an edit over and delivers its event, as the runtime does.
fn make(w: &mut World, edit: Edit) -> bool {
    let InputEvent::Text(letter) = w.gui.hand(edit) else {
        panic!("an edit comes as text");
    };
    assert!(!letter.is_control());
    let took = w.gui.type_text(&mut w.model, &letter.to_string());
    w.refresh();
    took
}

fn compose(w: &mut World, text: &str, clause: Option<(usize, usize)>) {
    let text = text.to_owned();
    assert!(make(w, Edit::Compose { text, clause }));
}

fn whole(w: &World, id: InstanceId, name: &str) -> i64 {
    match w.model.get(id, name).unwrap() {
        Value::Int(n) => n,
        other => panic!("{name} is {other:?}"),
    }
}

fn places(w: &World, id: InstanceId) -> (i64, i64) {
    (
        whole(w, id, "CursorPosition"),
        whole(w, id, "SelectionStart"),
    )
}

/// What shows of the box: its words and its caret.
fn shown(w: &mut World) -> (String, placewright_gui::CaretLook) {
    let layer = w.gui.layers()[0].index;
    let steps = w.gui.steps(layer);
    let looks = steps.iter().filter_map(|step| match step {
        placewright_gui::Step::Object(index) => w.gui.look(*index),
        _ => None,
    });
    let mut found = looks.filter_map(|look| Some((look.words?.content.to_string(), look.caret?)));
    found.next().unwrap()
}

#[test]
fn the_keys_use_the_hosts_clipboard() {
    let (mut w, id) = typing("one two", &[]);
    let board = Rc::new(RefCell::new(None));
    w.gui.clipboard = Some(Box::new(Board(board.clone())));
    // An empty clipboard and an empty selection change nothing.
    w.gui.type_key(&mut w.model, Key::V, CONTROL);
    w.gui.type_key(&mut w.model, Key::C, CONTROL);
    assert_eq!(
        (w.text(id, "Text"), board.borrow().clone()),
        ("one two".into(), None)
    );
    w.gui.type_key(&mut w.model, Key::A, CONTROL);
    assert_eq!(places(&w, id), (8, 1));
    w.gui.type_key(&mut w.model, Key::C, CONTROL);
    assert_eq!(board.borrow().as_deref(), Some("one two"));
    w.gui.type_key(&mut w.model, Key::X, CONTROL);
    assert_eq!(w.text(id, "Text"), "");
    *board.borrow_mut() = Some("from elsewhere".to_owned());
    w.gui.type_key(&mut w.model, Key::V, CONTROL);
    assert_eq!(w.text(id, "Text"), "from elsewhere");
}

#[test]
fn a_box_that_cannot_be_edited_is_only_copied_from() {
    let (mut w, id) = typing("kept", &[("TextEditable", Value::Bool(false))]);
    let board = Rc::new(RefCell::new(Some("new".to_owned())));
    w.gui.clipboard = Some(Box::new(Board(board.clone())));
    w.gui.type_key(&mut w.model, Key::V, CONTROL);
    w.gui.type_key(&mut w.model, Key::A, CONTROL);
    w.gui.type_key(&mut w.model, Key::X, CONTROL);
    assert_eq!(board.borrow().as_deref(), Some("kept"));
    for edit in [
        Edit::Cut,
        Edit::Paste("no".to_owned()),
        Edit::Commit("no".to_owned()),
    ] {
        assert!(make(&mut w, edit));
    }
    let clause = None;
    let text = "no".to_owned();
    make(&mut w, Edit::Compose { text, clause });
    assert!(!w.gui.is_composing());
    assert_eq!(w.text(id, "Text"), "kept");
    assert!(!w.gui.entry().unwrap().editable);
}

#[test]
fn a_host_with_its_own_clipboard_cuts_and_pastes_by_itself() {
    let (mut w, id) = typing("abc", &[]);
    w.gui.clipboard = None;
    assert_eq!(w.gui.selected(), None);
    w.gui.type_key(&mut w.model, Key::A, CONTROL);
    // The keys leave it to the host.
    w.gui.type_key(&mut w.model, Key::X, CONTROL);
    w.gui.type_key(&mut w.model, Key::V, CONTROL);
    assert_eq!(w.text(id, "Text"), "abc");
    assert_eq!(w.gui.selected().as_deref(), Some("abc"));
    make(&mut w, Edit::Cut);
    assert_eq!(w.text(id, "Text"), "");
    make(&mut w, Edit::Paste("xyz".to_owned()));
    assert_eq!(w.text(id, "Text"), "xyz");
}

#[test]
fn lines_pasted_into_a_box_of_one_line_have_spaces_between() {
    let pasted = "one\r\ntwo\rthree\tfour\u{7}\n";
    let (mut w, id) = typing("", &[]);
    make(&mut w, Edit::Paste(pasted.to_owned()));
    assert_eq!(w.text(id, "Text"), "one two three\tfour");
    let (mut w, id) = typing("", &[("MultiLine", Value::Bool(true))]);
    make(&mut w, Edit::Paste(pasted.to_owned()));
    assert_eq!(w.text(id, "Text"), "one\ntwo\nthree\tfour\n");
}

#[test]
fn what_is_composed_shows_with_its_underline_and_is_text_once_committed() {
    let (mut w, id) = typing("ab", &[]);
    w.gui.type_key(&mut w.model, Key::Left, PLAIN);
    // Three letters of three bytes, the second being chosen.
    compose(&mut w, "にほん", Some((3, 6)));
    assert!(w.gui.is_composing());
    assert_eq!(w.text(id, "Text"), "ab", "not text yet");
    assert_eq!(places(&w, id), (2, -1));
    let (words, caret) = shown(&mut w);
    assert_eq!(words, "aにほんb");
    let [thin, thick] = caret.composed[..] else {
        panic!("{:?}", caret.composed);
    };
    assert!(thin[0] < thick[0] && thick[2] < thin[2], "{caret:?}");
    assert_eq!((thin[3] - thin[1], thick[3] - thick[1]), (1.0, 2.0));
    let bar = caret.bar.unwrap();
    assert_eq!(
        bar[0], thick[2],
        "the caret is at the end of what is chosen"
    );
    // The keys are the input method's.
    for key in [Key::Backspace, Key::Return, Key::Escape, Key::Left] {
        assert!(w.gui.type_key(&mut w.model, key, PLAIN).is_empty());
    }
    assert!(w.gui.is_composing());
    assert_eq!(w.text(id, "Text"), "ab");
    compose(&mut w, "日本", None);
    assert_eq!(
        shown(&mut w).1.bar,
        None,
        "the input method hides the caret"
    );
    // As winit has it: what was composed is taken back, and then comes for good.
    compose(&mut w, "", None);
    make(&mut w, Edit::Commit("日本".to_owned()));
    assert_eq!(w.text(id, "Text"), "a日本b");
    assert_eq!(places(&w, id), (8, -1));
    assert!(shown(&mut w).1.composed.is_empty());
}

#[test]
fn composing_can_be_cancelled_and_takes_the_place_of_a_selection() {
    let (mut w, id) = typing("abc", &[]);
    w.gui.type_key(&mut w.model, Key::A, CONTROL);
    compose(&mut w, "x", Some((1, 1)));
    assert_eq!(w.text(id, "Text"), "");
    assert_eq!(shown(&mut w).0, "x", "and no placeholder");
    make(&mut w, Edit::Commit(String::new()));
    assert!(!w.gui.is_composing());
    assert_eq!(w.text(id, "Text"), "");
    // A place inside a letter is taken to be before it.
    compose(&mut w, "é", Some((1, 99)));
    assert!(shown(&mut w).1.bar.is_some());
}

#[test]
fn a_box_left_or_pressed_keeps_what_was_composed() {
    let (mut w, id) = typing("ab", &[]);
    let session = w.gui.entry().unwrap().session;
    compose(&mut w, "x", Some((1, 1)));
    assert_eq!(w.gui.entry().unwrap().session, session);
    w.gui
        .pointer_moved(&mut w.model, [5.0, 10.0 + INSET], &open);
    w.gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    w.gui.button_up(MouseButton::Left, &open);
    assert_eq!(w.text(id, "Text"), "abx");
    assert!(
        w.gui.entry().unwrap().session > session,
        "the host starts its input method again"
    );
    compose(&mut w, "y", None);
    let fires = w.gui.release_now(&mut w.model, true);
    assert_eq!(w.told(&fires), ["Box.FocusLost"]);
    assert!(w.text(id, "Text").contains('y'));
    assert_eq!(places(&w, id), (-1, -1));
    assert_eq!(w.gui.entry(), None);
    // What comes too late is nobody's, and does not wait for the next box.
    assert!(!make(&mut w, Edit::Commit("late".to_owned())));
    w.gui.capture(&mut w.model, id);
    assert!(w.gui.type_text(&mut w.model, "z"));
    assert!(!w.text(id, "Text").contains("late"));
}

#[test]
fn a_script_moves_the_caret_and_the_text_under_what_is_composed() {
    let (mut w, id) = typing("abcd", &[]);
    w.set(id, "CursorPosition", Value::Int(2));
    w.set(id, "SelectionStart", Value::Int(4));
    w.refresh();
    assert_eq!(w.gui.selected().as_deref(), Some("bc"));
    assert_eq!(shown(&mut w).1.selected.len(), 1);
    // Beyond the end is the end.
    w.set(id, "Text", Value::string("a"));
    w.refresh();
    assert_eq!(places(&w, id), (2, 2));
    w.set(id, "SelectionStart", Value::Int(-1));
    compose(&mut w, "x", None);
    w.set(id, "Text", Value::string("12"));
    w.refresh();
    assert_eq!(shown(&mut w).0, "1x2");
}

#[test]
fn a_selection_drawn_with_the_mouse_is_told_as_it_grows() {
    let (mut w, id) = typing("some words", &[]);
    let at = |x: f32| [x, 20.0 + INSET];
    w.gui.pointer_moved(&mut w.model, at(1.0), &open);
    w.gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    assert_eq!(places(&w, id), (1, -1));
    w.gui.pointer_moved(&mut w.model, at(299.0), &open);
    assert_eq!(places(&w, id), (11, 1));
}

#[test]
fn only_so_many_letters_show_of_what_is_typed_and_composed() {
    let (mut w, _) = typing("abc", &[("MaxVisibleGraphemes", Value::Int(4))]);
    compose(&mut w, "xyz", Some((3, 3)));
    let layer = w.gui.layers()[0].index;
    let steps = w.gui.steps(layer);
    let glyphs = steps.iter().find_map(|step| match step {
        placewright_gui::Step::Object(index) => Some(w.gui.look(*index)?.words?.glyphs.len()),
        _ => None,
    });
    assert_eq!(glyphs, Some(4));
    // The caret stands where it would with all of them.
    let caret = shown(&mut w).1;
    assert_eq!(caret.bar.unwrap()[0], caret.composed[0][2]);
}

#[test]
fn a_box_is_cleared_when_focused_though_it_cannot_be_edited() {
    let mut w = World::new();
    let id = text_box(
        &mut w,
        &[
            ("Text", Value::string("old")),
            ("TextEditable", Value::Bool(false)),
            ("ClearTextOnFocus", Value::Bool(true)),
        ],
    );
    w.gui.capture(&mut w.model, id);
    assert_eq!(w.text(id, "Text"), "");
}

#[test]
fn the_return_key_of_a_keyboard_on_the_screen_is_told_of() {
    let (mut w, _) = typing("", &[]);
    w.gui.screen_keyboard = true;
    let fires = w.gui.type_key(&mut w.model, Key::Return, PLAIN);
    assert_eq!(
        w.told(&fires),
        ["Box.ReturnPressedFromOnScreenKeyboard", "Box.FocusLost"]
    );
    let (mut w, id) = typing("", &[("MultiLine", Value::Bool(true))]);
    w.gui.screen_keyboard = true;
    let fires = w.gui.type_key(&mut w.model, Key::Return, PLAIN);
    assert_eq!(w.told(&fires), ["Box.ReturnPressedFromOnScreenKeyboard"]);
    assert_eq!(w.text(id, "Text"), "\n");
}

#[test]
fn a_tap_asks_for_the_keyboard_of_the_box() {
    let mut w = World::new();
    let id = text_box(&mut w, &[]);
    for (name, item, number) in [
        ("TextInputType", "TextInputType", 2),
        ("ReturnKeyType", "ReturnKeyType", 4),
    ] {
        let item = w.item(item, number);
        w.set(id, name, item);
    }
    w.refresh();
    let at = [10.0, 10.0 + INSET];
    let style = w.gui.box_at(at, &open).unwrap();
    assert_eq!(style.kind, TextKind::Number);
    assert!(w.gui.box_at([700.0, 500.0], &open).is_none());
    let tap = |w: &mut World| {
        for phase in [TouchPhase::Began, TouchPhase::Ended] {
            w.gui.touch(&mut w.model, 1, phase, at, &open);
        }
        w.gui.entry().unwrap()
    };
    let first = tap(&mut w);
    assert_eq!(
        (first.id, first.kind, first.return_key, first.multi_line),
        (id, TextKind::Number, ReturnKey::Search, false)
    );
    assert!(first.taps > 0);
    let again = tap(&mut w);
    assert!(again.taps > first.taps, "a second tap asks again");
    assert_eq!(again.session, first.session);
    // The mouse asks for none.
    w.gui.release_now(&mut w.model, false);
    w.gui.pointer_moved(&mut w.model, at, &open);
    w.gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    assert_eq!(w.gui.entry().unwrap().taps, 0);
}

#[test]
fn the_caret_is_told_in_the_windows_pixels() {
    let (mut w, id) = typing("ab", &[("Position", px(100, 50))]);
    let [x, y, wide, high] = w.gui.entry().unwrap().caret.unwrap();
    assert!(x > 100.0 && x < 400.0, "{x}");
    assert!(y >= 50.0 + INSET && y + high <= 90.0 + INSET, "{y} {high}");
    assert!(wide >= 1.0);
    // It goes along with what is composed.
    compose(&mut w, "wide", Some((4, 4)));
    let after = w.gui.entry().unwrap().caret.unwrap();
    assert!(after[0] > x);
    // Out of sight there is none.
    let screen = w.screen;
    w.set(screen, "Enabled", Value::Bool(false));
    w.refresh();
    assert_eq!(
        w.gui.entry().map(|entry| (entry.id, entry.caret)),
        Some((id, None))
    );
}

#[test]
fn the_caret_of_a_box_in_the_world_is_where_the_camera_sees_it() {
    let mut w = World::new();
    let workspace = w.model.service("Workspace").unwrap();
    let part = w.put(
        workspace,
        "Part",
        &[
            ("Size", Value::Vector3([8.0, 6.0, 1.0])),
            ("CFrame", Value::CFrame(CFrame::from_position([0.0; 3]))),
        ],
    );
    let gui = w.put(part, "SurfaceGui", &[("Face", w.item("NormalId", 2))]);
    let id = w.put(
        gui,
        "TextBox",
        &[("Size", crate::support::dim2(1.0, 0, 1.0, 0))],
    );
    w.view.camera = Some(Camera {
        cframe: CFrame::from_position([0.0, 0.0, 10.0]),
        field_of_view: 70.0,
        parallel: None,
        takes_in: [1.0; 2],
    });
    w.refresh();
    w.gui.capture(&mut w.model, id);
    w.refresh();
    let [x, y, _, high] = w.gui.entry().unwrap().caret.unwrap();
    // The part, and the box on it, is in the middle of the window.
    let middle = [400.0, 300.0 + INSET / 2.0];
    assert!((x - middle[0]).abs() < 60.0, "{x}");
    assert!((y + high / 2.0 - middle[1]).abs() < 3.0, "{y} {high}");
}
