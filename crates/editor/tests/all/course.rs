//! An obstacle course built by the pointer and the keys alone, as a person would.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use placewright_core::value::vector::{length, sub};
use placewright_core::Value;

use crate::building::{on_screen, press, pull, select, vector};
use crate::support::{keep, Screen};
use crate::worlds::{find, get, named, with_ground};

const KEYS: Modifiers = Modifiers::NONE;

/// Chooses something in a menu of the bar.
fn choose(screen: &mut Screen, menu: &str, entry: &str) {
    screen.press(Role::Button, menu);
    screen.rest();
    screen.press(Role::Button, entry);
    screen.rest();
}

fn point_at(screen: &mut Screen, at: [f32; 3]) {
    let at = on_screen(screen, at);
    screen.step(vec![Event::PointerMoved(at)]);
    screen.step(vec![Event::PointerMoved(at)]);
}

/// Puts one of a class on what is at a point of the world, from the list of classes.
fn insert(screen: &mut Screen, class: &str, at: [f32; 3]) {
    point_at(screen, at);
    press(screen, Key::I, Modifiers::COMMAND);
    screen.rest();
    screen.step(vec![Event::Text(class.to_owned())]);
    screen.rest();
    screen.tap(Key::Enter);
    screen.rest();
}

fn rename(screen: &mut Screen, name: &str) {
    screen.tap(Key::F2);
    screen.rest();
    screen.step(vec![Event::Text(name.to_owned())]);
    screen.tap(Key::Enter);
    screen.rest();
}

/// Types a property of what is selected.
fn fill(screen: &mut Screen, property: &str, value: &str) {
    screen.press(Role::TextInput, "Filter properties");
    screen.step(vec![Event::Text(property.to_lowercase())]);
    screen.rest();
    screen.press(Role::TextInput, property);
    screen.step(Vec::new());
    screen.step(vec![Event::Text(value.to_owned())]);
    screen.tap(Key::Enter);
    screen.rest();
    screen.press(Role::Button, "Clear");
    screen.rest();
}

/// Builds the course: a start, three platforms each higher than the last, a wall to go round,
/// a ball that burns whoever touches it and a finish.
pub fn build(screen: &mut Screen) {
    let world = screen.world();
    insert(screen, "SpawnLocation", [-16.0, 0.0, 0.0]);
    rename(screen, "Start");

    // One platform made and the others copied from it.
    insert(screen, "Part", [-8.0, 0.0, 0.0]);
    rename(screen, "Step1");
    press(screen, Key::A, Modifiers::ALT);
    press(screen, Key::Num3, Modifiers::COMMAND);
    screen.rest();
    pull(screen, "Resize +Z", [0.0, 0.0, 2.0], KEYS);
    fill(screen, "Color", "80, 160, 240");
    for name in ["Step2", "Step3"] {
        press(screen, Key::D, Modifiers::COMMAND);
        rename(screen, name);
        press(screen, Key::Num2, Modifiers::COMMAND);
        screen.rest();
        pull(screen, "Move along +X", [7.0, 0.0, 0.0], KEYS);
        pull(screen, "Move along +Y", [0.0, 2.0, 0.0], KEYS);
    }

    choose(screen, "Insert", "Wedge");
    rename(screen, "Wall");
    fill(screen, "Size", "1, 6, 8");
    fill(screen, "Position", "12, 3, 0");
    press(screen, Key::R, Modifiers::COMMAND);
    press(screen, Key::A, Modifiers::ALT);

    press(screen, Key::Num1, Modifiers::COMMAND);
    choose(screen, "Insert", "Ball");
    rename(screen, "Lava");
    fill(screen, "Position", "0, 2, 10");
    fill(screen, "Reflectance", "0.4");
    insert(screen, "Script", [0.0, 0.0, 10.0]);
    rename(screen, "Burn");

    insert(screen, "Part", [16.0, 0.0, 10.0]);
    rename(screen, "Finish");
    press(screen, Key::A, Modifiers::ALT);

    // The steps are a model, and all of the course is in a folder.
    screen.press(Role::TreeItem, "Step1");
    let last = screen.at(Role::TreeItem, "Step3");
    screen.click(last, Modifiers::SHIFT);
    press(screen, Key::G, Modifiers::COMMAND);
    screen.rest();
    rename(screen, "Steps");
    for name in ["Start", "Wall", "Lava", "Finish"] {
        let at = screen.at(Role::TreeItem, name);
        screen.click(at, Modifiers::COMMAND);
    }
    press(screen, Key::G, Modifiers::COMMAND | Modifiers::ALT);
    screen.rest();
    rename(screen, "Course");
    assert_eq!(screen.world(), world, "a panel grew by itself");
}

/// Looks whether a place holds the course.
pub fn check(screen: &Screen) {
    let state = &screen.editor.state;
    let child = |name: &str, parent: &str| {
        let of = Value::Instance(Some(named(state, parent)));
        assert_eq!(get(state, name, "Parent"), of, "{name}");
    };
    for name in ["Start", "Steps", "Wall", "Lava", "Finish"] {
        child(name, "Course");
    }
    child("Burn", "Lava");
    let steps = ["Step1", "Step2", "Step3"].map(|name| {
        child(name, "Steps");
        assert_eq!(get(state, name, "Anchored"), Value::Bool(true));
        assert_eq!(vector(state, name, "Size"), [4.0, 1.0, 4.0]);
        vector(state, name, "Position")
    });
    for pair in steps.windows(2) {
        assert!(length(sub(sub(pair[1], pair[0]), [7.0, 2.0, 0.0])) < 1e-3);
    }
    assert_eq!(steps[0][1], 0.5, "on the ground");
    assert_eq!(vector(state, "Lava", "Position")[1], 2.0);
}

#[test]
fn an_obstacle_course_is_built_by_the_pointer_and_the_keys() {
    let Some(mut screen) = with_ground() else {
        return;
    };
    build(&mut screen);
    keep(&screen.picture(), "course-dark.png");
    check(&screen);
    assert!(screen.troubles().is_empty(), "{:?}", screen.troubles());
    // All of it taken back, and done again.
    for _ in 0..100 {
        press(&mut screen, Key::Z, Modifiers::COMMAND);
    }
    assert!(find(&screen.editor.state, "Start").is_none());
    for _ in 0..100 {
        press(&mut screen, Key::Y, Modifiers::COMMAND);
    }
    check(&screen);
    select(&mut screen, "Course");
    press(&mut screen, Key::Num2, Modifiers::COMMAND);
    screen.theme = egui::Theme::Light;
    screen.rest();
    keep(&screen.picture(), "course-light.png");
    press(&mut screen, Key::I, Modifiers::COMMAND);
    screen.rest();
    keep(&screen.picture(), "insert-light.png");
}
