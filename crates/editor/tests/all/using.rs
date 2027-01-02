//! What a person does in the window, by the pointer and the keys.

use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchPhase, Vec2};
use placewright_core::value::vector;
use placewright_core::InstanceId;
use placewright_editor::pick::{self, Surfaces};
use placewright_editor::{Ask, Editor};
use placewright_testkit::places;

use crate::building::press;
use crate::support::{keep, Screen};
use crate::worlds::{find, get, named, with_blocks};

fn screen() -> Option<Screen> {
    Screen::new(Editor::new(None), [1400, 860], 1.0)
}

fn baseplate() -> Option<Screen> {
    let mut screen = screen()?;
    screen.open(&places::path(places::BASEPLATE));
    Some(screen)
}

fn names(screen: &Screen) -> Vec<String> {
    let model = screen.editor.state.document.as_ref().unwrap().model();
    let ids = screen.editor.state.selection.ids().iter();
    ids.map(|id| model.name(*id).unwrap().to_string()).collect()
}

/// A point of the window where the camera sees that part.
fn seen_at(screen: &mut Screen, name: &str) -> Pos2 {
    let state = &mut screen.editor.state;
    let shown = state.shown.unwrap();
    let steps = (1..40).flat_map(|y| (1..40).map(move |x| Vec2::new(x as f32, y as f32) / 40.0));
    for share in steps {
        let at = shown.rect.min + share * shown.rect.size();
        let Some(part) = state.part_under(&shown, at) else {
            continue;
        };
        if *state.document.as_ref().unwrap().model().name(part).unwrap() == *name {
            return at;
        }
    }
    panic!("no `{name}` is in sight");
}

fn selected_row(screen: &Screen, name: &str) -> bool {
    let row = screen.find(Role::TreeItem, name);
    row.and_then(|row| row.toggled()) == Some(Toggled::True)
}

#[test]
fn what_is_selected_in_the_explorer_or_the_view_is_selected_in_both() {
    let Some(mut screen) = baseplate() else {
        return;
    };
    // In the explorer, and it is marked in the view and its properties are shown.
    let before = screen.picture();
    screen.press(Role::TreeItem, "Baseplate");
    screen.rest();
    assert_eq!(names(&screen), ["Baseplate"]);
    assert!(selected_row(&screen, "Baseplate"));
    let marked = screen.picture();
    keep(&marked, "selected-dark.png");
    assert!(screen.find(Role::Label, "100, 16, 100").is_some());
    let [left, top, width, height] = screen.world();
    let pixels = || (0..height).flat_map(|y| (0..width).map(move |x| (left + x, top + y)));
    let changed = pixels().filter(|(x, y)| before.pixel(*x, *y) != marked.pixel(*x, *y));
    assert!(changed.count() > 100, "the view does not show it");

    // In the view, and its row is brought into sight though what held it was folded.
    screen.tap(Key::Escape);
    assert!(names(&screen).is_empty());
    screen.press(Role::DisclosureTriangle, "Fold Workspace");
    screen.rest();
    assert!(screen.find(Role::TreeItem, "SpawnLocation").is_none());
    let at = seen_at(&mut screen, "SpawnLocation");
    screen.click(at, Modifiers::NONE);
    screen.rest();
    assert_eq!(names(&screen), ["SpawnLocation"]);
    assert!(selected_row(&screen, "SpawnLocation"));

    // Another with it, and that one taken back.
    let other = screen.at(Role::TreeItem, "Terrain");
    screen.click(other, Modifiers::COMMAND);
    assert_eq!(names(&screen), ["SpawnLocation", "Terrain"]);
    screen.click(other, Modifiers::COMMAND);
    assert_eq!(names(&screen), ["SpawnLocation"]);

    // And nothing, where there is only sky.
    let rect = screen.editor.state.shown.unwrap().rect;
    screen.click(rect.center_top() + Vec2::new(0.0, 3.0), Modifiers::NONE);
    assert!(names(&screen).is_empty());
}

#[test]
fn a_click_in_the_view_selects_a_model_and_with_alt_a_part_of_it() {
    let Some(mut screen) = screen() else {
        return;
    };
    screen.open(&places::path("19-car-driving/CarDriving.rbxlx"));
    let state = &mut screen.editor.state;
    let shown = state.shown.unwrap();
    let rect = shown.rect;
    let steps = (1..40).flat_map(|y| (1..40).map(move |x| Vec2::new(x as f32, y as f32) / 40.0));
    let in_model = |state: &mut placewright_editor::State, at: Pos2| {
        let part = state.part_under(&shown, at)?;
        let model = state.document.as_ref().unwrap().model();
        let above = model.parent(part).unwrap()?;
        let is = model.is_a(above, "Model").unwrap()
            && model.class_name(above) != Ok("Workspace".into());
        is.then_some(part)
    };
    let found: Option<(Pos2, InstanceId)> = steps
        .map(|share| rect.min + share * rect.size())
        .find_map(|at| in_model(state, at).map(|part| (at, part)));
    let (at, part) = found.expect("no model is in sight");
    screen.click(at, Modifiers::NONE);
    let whole = screen.editor.state.selection.last().unwrap();
    let model = screen.editor.state.document.as_ref().unwrap().model();
    assert!(model.is_a(whole, "Model").unwrap());
    assert_ne!(whole, part);
    screen.click(at, Modifiers::ALT);
    assert_eq!(screen.editor.state.selection.ids(), [part]);
}

#[test]
fn a_search_lists_what_has_the_words_and_what_holds_it() {
    let Some(mut screen) = baseplate() else {
        return;
    };
    screen.press(Role::TextInput, "Search, or is:Part");
    screen.step(vec![Event::Text("basepl".to_owned())]);
    screen.rest();
    assert_eq!(screen.editor.state.explorer.search, "basepl");
    assert!(screen.find(Role::TreeItem, "Workspace").is_some());
    assert!(screen.find(Role::TreeItem, "Baseplate").is_some());
    assert!(screen.find(Role::TreeItem, "Lighting").is_none());
    screen.press(Role::TreeItem, "Baseplate");
    screen.editor.state.explorer.search = "is:sky".to_owned();
    screen.rest();
    assert!(screen.find(Role::TreeItem, "Sky").is_some());
    assert!(screen.find(Role::TreeItem, "Baseplate").is_none());
    // What was selected is kept, though it is not listed.
    assert_eq!(names(&screen), ["Baseplate"]);
}

#[test]
fn the_arrow_keys_walk_the_explorer() {
    let Some(mut screen) = baseplate() else {
        return;
    };
    screen.press(Role::TreeItem, "Workspace");
    screen.tap(Key::ArrowDown);
    let first = names(&screen);
    assert_ne!(first, ["Workspace"]);
    screen.tap(Key::ArrowLeft);
    assert_eq!(names(&screen), ["Workspace"]);
    screen.tap(Key::ArrowLeft);
    screen.tap(Key::ArrowDown);
    assert_eq!(names(&screen), ["Players"], "Workspace was folded");
    screen.tap(Key::ArrowUp);
    screen.tap(Key::ArrowRight);
    screen.tap(Key::ArrowRight);
    assert_eq!(names(&screen), first);
}

#[test]
fn the_camera_flies_by_the_keys_and_looks_about_by_the_mouse() {
    let Some(mut screen) = baseplate() else {
        return;
    };
    let middle = screen.editor.state.shown.unwrap().rect.center();
    let camera = |screen: &Screen| screen.editor.state.camera.camera();
    let apart = |a: [f32; 3], b: [f32; 3]| vector::length([0, 1, 2].map(|n| a[n] - b[n]));
    screen.step(vec![Event::PointerMoved(middle)]);
    let start = camera(&screen);
    assert!(!screen.editor.state.flown);

    let fly = |screen: &mut Screen, modifiers: Modifiers| {
        let from = camera(screen).transform.position;
        screen.step(vec![Event::ModifiersChanged(modifiers)]);
        screen.key(Key::W, true, modifiers);
        for _ in 0..29 {
            screen.step(Vec::new());
        }
        screen.key(Key::W, false, modifiers);
        screen.step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        apart(camera(screen).transform.position, from)
    };
    let quick = fly(&mut screen, Modifiers::NONE);
    let speed = screen.editor.state.preferences.camera_speed;
    assert!((quick - speed / 2.0).abs() < 2.0, "{quick}");
    let slow = fly(&mut screen, Modifiers::SHIFT);
    assert!(slow > 0.1 && slow < quick / 2.0, "{slow}");
    assert!(screen.editor.state.flown);
    assert_eq!(camera(&screen).transform.rotation, start.transform.rotation);

    let button = |pressed| Event::PointerButton {
        pos: middle,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let at = camera(&screen);
    screen.step(vec![button(true)]);
    for n in 1..10 {
        let to = middle + Vec2::new(10.0 * n as f32, 0.0);
        screen.step(vec![Event::PointerMoved(to)]);
    }
    screen.step(vec![button(false)]);
    assert_ne!(camera(&screen).transform.rotation, at.transform.rotation);
    assert_eq!(camera(&screen).transform.position, at.transform.position);

    let at = camera(&screen);
    screen.step(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        source: egui::MouseWheelSource::Wheel,
        delta: Vec2::new(0.0, 1.0),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    }]);
    screen.rest();
    assert!(apart(camera(&screen).transform.position, at.transform.position) > 1.0);

    // A key that types is typed, and the camera stays.
    screen.press(Role::TextInput, "Search, or is:Part");
    let at = camera(&screen);
    screen.key(Key::W, true, Modifiers::NONE);
    screen.step(vec![Event::Text("w".to_owned())]);
    screen.key(Key::W, false, Modifiers::NONE);
    assert_eq!(camera(&screen), at);
    assert_eq!(screen.editor.state.explorer.search, "w");
}

#[test]
fn the_camera_turns_on_while_the_cursor_is_held_where_it_is() {
    let Some(mut screen) = baseplate() else {
        return;
    };
    let middle = screen.editor.state.shown.unwrap().rect.center();
    let turned = |screen: &Screen| screen.editor.state.camera.camera().transform.rotation;
    let button = |pressed| Event::PointerButton {
        pos: middle,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let right = |by: f32| middle + Vec2::new(by, 0.0);
    screen.step(vec![Event::PointerMoved(middle)]);
    screen.step(vec![button(true)]);
    // A click alone asks for nothing: it opens the menu.
    assert!(!screen.editor.state.wants_cursor_held());
    screen.step(vec![Event::PointerMoved(right(20.0))]);
    assert!(screen.editor.state.wants_cursor_held());
    // Drawn at the display's pace, and not when the mouse next moves.
    screen.step(vec![]);
    screen.step(vec![]);
    assert!(screen.canvas.ctx.has_requested_repaint());

    // Held, it goes by the mouse's own movement, all of it and once.
    screen.editor.state.set_cursor_held(true);
    let mouse = |x: f32| Event::MouseMoved(Vec2::new(x, 0.0));
    let before = turned(&screen);
    screen.step(vec![Event::PointerMoved(right(300.0))]);
    assert_eq!(turned(&screen), before, "the cursor is not what turns it");
    screen.step(vec![mouse(30.0), mouse(50.0)]);
    let by_mouse = turned(&screen);
    assert_ne!(by_mouse, before);

    // As far as a cursor that is not held turns it.
    screen.editor.state.set_cursor_held(false);
    screen.step(vec![Event::PointerMoved(right(220.0))]);
    let close = |a: [[f32; 3]; 3], b: [[f32; 3]; 3]| {
        let mut pairs = a.iter().flatten().zip(b.iter().flatten());
        pairs.all(|(a, b)| (a - b).abs() < 1e-4)
    };
    assert!(close(turned(&screen), before), "back by as much");

    screen.step(vec![button(false)]);
    assert!(!screen.editor.state.wants_cursor_held());
    let after = turned(&screen);
    screen.step(vec![mouse(50.0)]);
    assert_eq!(turned(&screen), after);
}

#[test]
fn the_camera_is_brought_to_what_is_selected() {
    let Some(mut screen) = baseplate() else {
        return;
    };
    screen.press(Role::TreeItem, "SpawnLocation");
    let before = screen.editor.state.camera.camera();
    screen.tap(Key::F);
    screen.step(Vec::new());
    assert_ne!(screen.editor.state.camera.camera(), before);
    let shown = screen.editor.state.shown.unwrap();
    let state = &mut screen.editor.state;
    let part = state.part_under(&shown, shown.rect.center());
    assert_eq!(part, state.selection.last());
}

#[test]
fn with_nothing_open_there_is_a_way_to_open_a_project_and_those_opened_lately() {
    let Some(mut screen) = screen() else {
        return;
    };
    let lately = places::path("../projects/two-places");
    let lately = std::path::absolute(lately).unwrap();
    screen.editor.state.preferences.recent = vec![lately.clone(), lately.with_file_name("Gone")];
    screen.rest();
    keep(&screen.picture(), "first-dark.png");
    screen.press(Role::Button, "Open a project\u{2026}");
    assert_eq!(screen.editor.state.take_ask(), Some(Ask::ChooseProject));

    // One that is gone is said to be, and is listed no more.
    screen.press(Role::Button, "Gone");
    screen.rest();
    assert!(screen.editor.state.document.is_none());
    assert_eq!(screen.troubles().len(), 1);
    assert_eq!(
        screen.editor.state.preferences.recent,
        std::slice::from_ref(&lately)
    );

    screen.press(Role::Button, "two-places");
    screen.rest();
    assert!(screen.editor.state.document.is_some());
    let title = screen.editor.state.title();
    assert_eq!(title, "Two Places: lobby - PlaceWright");
    screen.editor.act("close");
    screen.rest();
    assert!(screen
        .find(Role::Button, "Open a project\u{2026}")
        .is_some());
}

#[test]
fn a_panel_put_away_comes_back_from_the_menu() {
    let Some(mut screen) = baseplate() else {
        return;
    };
    let wide = screen.editor.state.shown.unwrap().rect.width();
    screen.press(Role::Button, "Hide Explorer");
    screen.rest();
    assert!(screen.find(Role::TreeItem, "Workspace").is_none());
    assert!(screen.editor.state.shown.unwrap().rect.width() > wide + 100.0);
    screen.press(Role::Button, "View");
    screen.rest();
    keep(&screen.picture(), "menu-dark.png");
    screen.press(Role::CheckBox, "Explorer");
    screen.rest();
    assert!(screen.find(Role::TreeItem, "Workspace").is_some());
}

/// How many points of the window have a part's box under them and that part, by its shape,
/// not; and how many have the ground first.
fn passed_by(screen: &Screen, steps: usize) -> (usize, usize) {
    let state = &screen.editor.state;
    let model = state.document.as_ref().unwrap().model();
    let shown = state.shown.unwrap();
    let (mut past, mut ground) = (0, 0);
    for n in 0..steps * steps {
        let share = Vec2::new((n % steps) as f32, (n / steps) as f32) / steps as f32;
        let Some(ray) = shown.ray(shown.rect.min + share * shown.rect.size()) else {
            continue;
        };
        let by = |surfaces: &Surfaces| pick::first_at(model, surfaces, ray, &|_| false);
        let (boxed, real) = (by(&Surfaces::default()), by(&state.surfaces));
        let is_ground = real.is_some_and(|hit| model.is_a(hit.id, "Terrain") == Ok(true));
        ground += usize::from(is_ground);
        past += usize::from(!is_ground && boxed.map(|hit| hit.id) != real.map(|hit| hit.id));
    }
    (past, ground)
}

#[test]
fn a_mesh_is_hit_where_it_is_drawn_and_the_ground_hides_what_is_behind_it() {
    let Some(mut screen) = screen() else {
        return;
    };
    screen.open(&places::path("19-car-driving/CarDriving.rbxlx"));
    screen.picture();
    let (past, _) = passed_by(&screen, 30);
    assert!(past > 3, "{past} points are past a mesh and in its box");
    screen.open(&places::path("04-terrain/Terrain.rbxlx"));
    screen.picture();
    let (_, ground) = passed_by(&screen, 30);
    assert!(ground > 60, "{ground} points are on the ground");
}

#[test]
fn preferences_are_set_in_their_window() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    press(&mut screen, Key::Comma, Modifiers::COMMAND);
    screen.rest();
    for group in ["Appearance", "Building", "View"] {
        screen.press(Role::Tab, group);
        screen.rest();
        keep(&screen.picture(), &format!("preferences-{group}.png"));
    }
    let at = screen.at(Role::SpinButton, "Camera speed");
    screen.click(at, Modifiers::NONE);
    screen.step(vec![Event::Text("75".to_owned())]);
    screen.tap(Key::Enter);
    screen.rest();
    let prefers = &screen.editor.state.preferences;
    assert!((prefers.camera_speed - 75.0).abs() < 0.01, "{prefers:?}");
    let is_by_itself = prefers.auto_save;
    screen.press(Role::Tab, "General");
    screen.rest();
    screen.press(Role::CheckBox, "Save by itself, as things are changed");
    assert_ne!(screen.editor.state.preferences.auto_save, is_by_itself);
    screen.tap(Key::Escape);
    screen.rest();
    assert!(!screen.editor.state.preferring);
}

#[test]
fn the_plus_of_a_row_puts_something_in_it() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    // It is there for the row under the pointer, selected or not.
    assert!(screen.find(Role::Button, "Insert into Two").is_none());
    let row = screen.at(Role::TreeItem, "Two");
    screen.step(vec![Event::PointerMoved(row)]);
    screen.rest();
    screen.press(Role::Button, "Insert into Two");
    screen.rest();
    keep(&screen.picture(), "plus-dark.png");
    screen.step(vec![Event::Text("pointl".to_owned())]);
    screen.rest();
    screen.press(Role::ListBoxOption, "PointLight");
    screen.rest();
    let state = &screen.editor.state;
    let two = named(state, "Two");
    assert_eq!(get(state, "PointLight", "Parent"), two.into());
    assert_eq!(names(&screen), ["PointLight"]);

    // A part goes in there too, and a click beside the list puts it away.
    let row = screen.at(Role::TreeItem, "Two");
    screen.step(vec![Event::PointerMoved(row)]);
    screen.rest();
    screen.press(Role::Button, "Insert into Two");
    screen.rest();
    screen.step(vec![Event::Text("wedgepart".to_owned())]);
    screen.rest();
    screen.tap(Key::Enter);
    screen.rest();
    let state = &screen.editor.state;
    let wedge = find(state, "WedgePart").or_else(|| find(state, "Wedge"));
    let model = state.document.as_ref().unwrap().model();
    assert_eq!(model.parent(wedge.unwrap()), Ok(Some(two)));
    screen.press(Role::Button, "Insert into WedgePart");
    screen.rest();
    assert!(screen.editor.state.inserting.is_some());
    screen.click(Pos2::new(700.0, 700.0), Modifiers::NONE);
    screen.rest();
    assert!(screen.editor.state.inserting.is_none());
}

#[test]
fn another_place_of_the_project_is_chosen_over_the_tree() {
    let Some(mut screen) = screen() else {
        return;
    };
    let project = crate::support::folder("switching");
    places::copy_of_project("two-places", &project);
    screen.editor.state.open(project);
    screen.rest();
    let title = |screen: &Screen| screen.editor.state.title();
    assert_eq!(title(&screen), "Two Places: lobby - PlaceWright");
    screen.editor.state.camera.slide([0.0, 0.0, 30.0]);
    let camera = screen.editor.state.camera.camera();
    screen.press(Role::ComboBox, "Place");
    screen.rest();
    keep(&screen.picture(), "places-dark.png");
    screen.press(Role::Button, "arena");
    screen.rest();
    assert_eq!(title(&screen), "Two Places: arena - PlaceWright");
    assert_ne!(screen.editor.state.camera.camera(), camera);
    // Back where it was left.
    screen.press(Role::ComboBox, "Place");
    screen.rest();
    screen.press(Role::Button, "lobby");
    screen.rest();
    assert_eq!(title(&screen), "Two Places: lobby - PlaceWright");
    assert_eq!(screen.editor.state.camera.camera(), camera);
}
