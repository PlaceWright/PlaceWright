//! Building in the view, by the pointer and the keys alone.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};
use placewright_editor::State;

use crate::support::{keep, Screen};
use crate::worlds::{find, get, named, whole, with_blocks};

pub fn vector(state: &State, name: &str, property: &str) -> [f32; 3] {
    match get(state, name, property) {
        Value::Vector3(v) => v,
        other => panic!("{property} is {other:?}"),
    }
}

fn frame(state: &State, name: &str) -> CFrame {
    match get(state, name, "CFrame") {
        Value::CFrame(at) => at,
        other => panic!("{other:?}"),
    }
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    length(sub(a, b)) < 1e-3
}

pub fn names(screen: &Screen) -> Vec<String> {
    let state = &screen.editor.state;
    let model = state.document.as_ref().unwrap().model();
    let ids = state.selection.ids().iter();
    ids.map(|id| model.name(*id).unwrap().to_string()).collect()
}

fn steps(screen: &Screen) -> usize {
    let document = screen.editor.state.document.as_ref().unwrap();
    document.history().len()
}

pub fn press(screen: &mut Screen, key: Key, modifiers: Modifiers) {
    screen.step(vec![Event::ModifiersChanged(modifiers)]);
    screen.key(key, true, modifiers);
    screen.key(key, false, modifiers);
    screen.step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
}

fn button(at: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    }
}

/// Drags from one point to another with these keys held.
fn drag_and(
    screen: &mut Screen,
    from: Pos2,
    to: Pos2,
    modifiers: Modifiers,
    before_end: impl FnOnce(&mut Screen),
) {
    screen.step(vec![
        Event::ModifiersChanged(modifiers),
        Event::PointerMoved(from),
    ]);
    // Once more: what is under the pointer is known from the picture before.
    screen.step(vec![Event::PointerMoved(from)]);
    screen.step(vec![button(from, true, modifiers)]);
    for n in 1..=10 {
        let at = from + (to - from) * (n as f32 / 10.0);
        screen.step(vec![Event::PointerMoved(at)]);
    }
    before_end(screen);
    screen.step(vec![button(to, false, modifiers)]);
    screen.step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    screen.step(Vec::new());
}

/// Where a point of the world is in the window.
pub fn on_screen(screen: &Screen, at: [f32; 3]) -> Pos2 {
    screen.editor.state.shown.unwrap().point(at).unwrap()
}

/// Pulls a handle by its name so many studs the way it goes.
pub fn pull(screen: &mut Screen, handle: &str, by: [f32; 3], modifiers: Modifiers) {
    pull_and(screen, handle, by, modifiers, |_| {});
}

/// The same, with something done before the handle is let go.
pub fn pull_and(
    screen: &mut Screen,
    handle: &str,
    by: [f32; 3],
    modifiers: Modifiers,
    before_end: impl FnOnce(&mut Screen),
) {
    let from = screen.at(Role::Button, handle);
    let state = &screen.editor.state;
    let model = state.document.as_ref().unwrap().model();
    let group = placewright_editor::building::Group::of(model, state.selection.ids());
    let middle = group.unwrap().middle;
    // The handle is so far along already, and is pulled as much further.
    let shown = state.shown.unwrap();
    let far = length(by);
    let way = by.map(|side| side / far);
    let ray = shown.ray(from).unwrap();
    let along = placewright_editor::handles::along_line(ray, middle, way).unwrap();
    let to = [0, 1, 2].map(|axis| middle[axis] + way[axis] * (along + far));
    let to = on_screen(screen, to);
    drag_and(screen, from, to, modifiers, before_end);
}

pub fn select(screen: &mut Screen, name: &str) {
    let id = named(&screen.editor.state, name);
    screen.editor.state.selection.set([id]);
    screen.step(Vec::new());
    screen.step(Vec::new());
}

#[test]
fn a_part_is_moved_by_its_handles_in_steps_and_one_drag_is_one_step_back() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    let at = |screen: &Screen| vector(&screen.editor.state, "Two", "Position");
    select(&mut screen, "Two");
    press(&mut screen, Key::Num2, Modifiers::COMMAND);
    screen.rest();
    keep(&screen.picture(), "move-dark.png");
    pull(
        &mut screen,
        "Move along +X",
        [2.9, 0.0, 0.0],
        Modifiers::NONE,
    );
    assert_eq!(at(&screen), [3.0, 2.0, 0.0]);
    assert_eq!(steps(&screen), 1);
    pull(
        &mut screen,
        "Move along +Y",
        [0.0, 1.4, 0.0],
        Modifiers::NONE,
    );
    assert_eq!(at(&screen), [3.0, 3.0, 0.0]);
    // With Shift it goes as far as it is pulled.
    pull(
        &mut screen,
        "Move along +Y",
        [0.0, 1.4, 0.0],
        Modifiers::SHIFT,
    );
    let high = at(&screen)[1];
    assert!((high - 4.4).abs() < 0.05, "{high}");
    for _ in 0..3 {
        press(&mut screen, Key::Z, Modifiers::COMMAND);
    }
    assert_eq!(at(&screen), [0.0, 2.0, 0.0]);
    assert_eq!(names(&screen), ["Two"]);
    press(&mut screen, Key::Y, Modifiers::COMMAND);
    assert_eq!(at(&screen), [3.0, 2.0, 0.0]);

    // Called off while it is held.
    let from = screen.at(Role::Button, "Move along +X");
    let to = from + Vec2::new(150.0, 0.0);
    drag_and(&mut screen, from, to, Modifiers::NONE, |screen| {
        keep(&screen.picture(), "moving-dark.png");
        assert_ne!(at(screen), [3.0, 2.0, 0.0]);
        screen.tap(Key::Escape);
    });
    assert_eq!(at(&screen), [3.0, 2.0, 0.0]);
    assert_eq!(names(&screen), ["Two"]);
}

#[test]
fn a_handle_is_come_to_and_pulled_by_the_keys() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, "Two");
    press(&mut screen, Key::Num2, Modifiers::COMMAND);
    screen.rest();
    for _ in 0..200 {
        screen.tap(Key::Tab);
        if screen.focused().as_deref() == Some("Move along +Z") {
            break;
        }
    }
    assert_eq!(screen.focused().as_deref(), Some("Move along +Z"));
    screen.tap(Key::ArrowUp);
    screen.tap(Key::ArrowUp);
    screen.tap(Key::ArrowLeft);
    assert_eq!(
        vector(&screen.editor.state, "Two", "Position"),
        [0.0, 2.0, 1.0]
    );
    assert_eq!(steps(&screen), 3);
}

#[test]
fn parts_are_turned_together_and_each_alone() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, "Two");
    press(&mut screen, Key::Num4, Modifiers::COMMAND);
    screen.rest();
    keep(&screen.picture(), "turn-dark.png");
    // The knob of the ring about Y is towards +Z; a quarter round from there is +X.
    let from = screen.at(Role::Button, "Turn about Y");
    let middle = [0.0, 2.0, 0.0];
    let shown = screen.editor.state.shown.unwrap();
    let reach = shown.studs(middle, 84.0).unwrap();
    let to = on_screen(&screen, [reach, 2.0, 0.0]);
    drag_and(&mut screen, from, to, Modifiers::NONE, |screen| {
        keep(&screen.picture(), "turning-dark.png");
    });
    let at = frame(&screen.editor.state, "Two");
    assert!(close(at.look_vector(), [-1.0, 0.0, 0.0]), "{at:?}");
    assert_eq!(at.position, middle);

    // Two round the middle of both, by the keys.
    let ids = ["One", "Three"].map(|name| named(&screen.editor.state, name));
    screen.editor.state.selection.set(ids);
    press(&mut screen, Key::R, Modifiers::COMMAND);
    let at = |screen: &Screen, name| vector(&screen.editor.state, name, "Position");
    assert!(close(at(&screen, "One"), [0.0, 2.0, 8.0]));
    assert!(close(at(&screen, "Three"), [0.0, 2.0, -8.0]));
    press(&mut screen, Key::R, Modifiers::COMMAND);
    assert!(close(at(&screen, "One"), [8.0, 2.0, 0.0]));
}

#[test]
fn sides_are_pulled_out_and_models_keep_their_shape() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, "Two");
    press(&mut screen, Key::Num3, Modifiers::COMMAND);
    screen.rest();
    keep(&screen.picture(), "resize-dark.png");
    let before = whole(screen.editor.state.document.as_ref().unwrap().model());
    let of = |screen: &Screen, name: &str| {
        let state = &screen.editor.state;
        (vector(state, name, "Size"), vector(state, name, "Position"))
    };
    pull(&mut screen, "Resize +X", [2.0, 0.0, 0.0], Modifiers::NONE);
    assert_eq!(of(&screen, "Two"), ([6.0, 4.0, 4.0], [1.0, 2.0, 0.0]));
    pull(
        &mut screen,
        "Resize +Y",
        [0.0, 1.0, 0.0],
        Modifiers::COMMAND,
    );
    assert_eq!(of(&screen, "Two"), ([6.0, 6.0, 4.0], [1.0, 2.0, 0.0]));
    pull(&mut screen, "Resize +X", [6.0, 0.0, 0.0], Modifiers::SHIFT);
    assert_eq!(of(&screen, "Two"), ([12.0, 12.0, 8.0], [4.0, 2.0, 0.0]));

    // A house twice as high is twice as wide, and stands where it stood.
    select(&mut screen, "House");
    pull(&mut screen, "Resize +Y", [0.0, 5.0, 0.0], Modifiers::NONE);
    let (size, at) = of(&screen, "Walls");
    assert!(close(size, [12.0, 8.0, 12.0]), "{size:?}");
    assert!(close(at, [0.0, 4.0, -14.0]), "{at:?}");
    let (size, _) = of(&screen, "Roof");
    assert!(close(size, [14.0, 2.0, 14.0]), "{size:?}");
    for _ in 0..4 {
        press(&mut screen, Key::Z, Modifiers::COMMAND);
    }
    let now = whole(screen.editor.state.document.as_ref().unwrap().model());
    assert_eq!(now, before);
}

#[test]
fn what_is_dragged_rests_on_what_is_under_the_pointer() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    // By its front, onto the top of the block beside it.
    let from = on_screen(&screen, [-8.0, 2.0, 2.0]);
    let to = on_screen(&screen, [0.0, 4.0, 0.0]);
    drag_and(&mut screen, from, to, Modifiers::NONE, |screen| {
        keep(&screen.picture(), "carried-dark.png");
    });
    let at = vector(&screen.editor.state, "One", "Position");
    assert_eq!(at[1], 6.0, "{at:?}");
    assert_eq!(names(&screen), ["One"]);
    assert_eq!(steps(&screen), 1);
    assert_eq!(at, at.map(f32::round), "in steps");
}

fn count(state: &State, class: &str) -> usize {
    let model = state.document.as_ref().unwrap().model();
    let world = model.service("Workspace").unwrap();
    model.under(world, class).len()
}

#[test]
fn things_are_copied_pasted_grouped_and_taken_apart() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    // A weld inside what is copied joins the copies.
    let state = &mut screen.editor.state;
    let house = named(state, "House");
    let (walls, roof) = (named(state, "Walls"), named(state, "Roof"));
    state.edit("Weld", |edit| {
        let weld = edit.create("WeldConstraint")?;
        edit.set(weld, "Part0", walls.into())?;
        edit.set(weld, "Part1", roof.into())?;
        edit.set_parent(weld, walls)
    });
    state.selection.set([walls, roof]);
    let parts = count(state, "Part");
    press(&mut screen, Key::D, Modifiers::COMMAND);
    let state = &screen.editor.state;
    assert_eq!(count(state, "Part"), parts + 2);
    let copies: Vec<InstanceId> = state.selection.ids().to_vec();
    assert!(!copies.contains(&walls));
    let model = state.document.as_ref().unwrap().model();
    let weld = model.under(copies[0], "WeldConstraint")[0];
    assert_eq!(model.get(weld, "Part0"), Ok(copies[0].into()));
    assert_eq!(model.get(weld, "Part1"), Ok(copies[1].into()));
    press(&mut screen, Key::Delete, Modifiers::NONE);
    assert_eq!(count(&screen.editor.state, "Part"), parts);

    // Cut, and put down where the pointer is.
    select(&mut screen, "House");
    screen.step(vec![Event::Cut]);
    assert!(find(&screen.editor.state, "House").is_none());
    let there = on_screen(&screen, [14.0, 0.0, 8.0]);
    screen.step(vec![Event::PointerMoved(there)]);
    screen.step(vec![Event::PointerMoved(there)]);
    screen.step(vec![Event::Paste("House".to_owned())]);
    screen.rest();
    let state = &screen.editor.state;
    assert_ne!(named(state, "House"), house);
    let at = vector(state, "Walls", "Position");
    assert_eq!(at[1], 2.0, "on the ground");
    let [x, _, z] = at;
    assert!((x - 14.0).abs() < 1.1 && (z - 8.0).abs() < 1.1, "{at:?}");
    assert_eq!(names(&screen), ["House"]);

    // Taken apart, put together and held fast.
    press(&mut screen, Key::U, Modifiers::COMMAND);
    assert!(find(&screen.editor.state, "House").is_none());
    assert_eq!(names(&screen), ["Walls", "Roof"]);
    press(&mut screen, Key::G, Modifiers::COMMAND);
    assert_eq!(names(&screen), ["Model"]);
    let held = |screen: &Screen, name| get(&screen.editor.state, name, "Anchored");
    assert_eq!(held(&screen, "Roof"), Value::Bool(true));
    press(&mut screen, Key::A, Modifiers::ALT);
    assert_eq!(held(&screen, "Roof"), Value::Bool(false));
    press(&mut screen, Key::A, Modifiers::ALT);
    assert_eq!(held(&screen, "Walls"), Value::Bool(true));
}

#[test]
fn any_class_is_inserted_from_the_list() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, "Two");
    press(&mut screen, Key::I, Modifiers::COMMAND);
    screen.rest();
    screen.step(vec![Event::Text("pointl".to_owned())]);
    screen.rest();
    keep(&screen.picture(), "insert-dark.png");
    screen.tap(Key::Enter);
    screen.rest();
    let two = named(&screen.editor.state, "Two");
    let parent = get(&screen.editor.state, "PointLight", "Parent");
    assert_eq!(parent, Value::Instance(Some(two)));
    assert_eq!(names(&screen), ["PointLight"]);
    press(&mut screen, Key::I, Modifiers::COMMAND);
    screen.rest();
    screen.tap(Key::Escape);
    screen.rest();
    assert!(screen.editor.state.inserting.is_none());
}
