//! Changing a place: what is done is taken back, and how a person does it in the panels.

use std::collections::BTreeMap;

use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};
use placewright_editor::{Editor, State};
use placewright_testkit::places;

use crate::support::{keep, Screen};
use crate::worlds::{blocks, find, get, named, whole, with_blocks};

/// Numbers that are the same every time from the same seed.
pub struct Chance(pub u64);

impl Chance {
    pub fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most.max(1) as u64) as usize
    }

    pub fn of<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len())])
    }
}

/// Does one thing at random to the place, as a tool would.
pub fn change(state: &mut State, chance: &mut Chance) {
    let document = state.document.as_ref().unwrap();
    let model = document.model();
    let world = model.service("Workspace").unwrap();
    let inside = model.descendants(world).unwrap();
    let parts: Vec<InstanceId> = inside
        .iter()
        .copied()
        .filter(|id| model.is_a(*id, "BasePart") == Ok(true))
        .filter(|id| model.is_a(*id, "Terrain") != Ok(true))
        .collect();
    let Some(any) = chance.of(&inside) else {
        return;
    };
    let other = chance.of(&inside).unwrap();
    let number = chance.below(40) as f32 / 2.0;
    let kind = chance.below(14);
    let part = chance.of(&parts);
    state.edit("Something", |edit| {
        match (kind, part) {
            (0, Some(part)) => edit.set(part, "Size", Value::Vector3([number + 0.5; 3]))?,
            (1, Some(part)) => edit.set(part, "Position", Value::Vector3([number; 3]))?,
            (2, Some(part)) => edit.set(part, "Transparency", Value::Number(0.25))?,
            (3, Some(part)) => edit.reset(part, "Size")?,
            (4, _) => edit.set(any, "Name", Value::string(format!("Named {number}")))?,
            (5, _) => edit.set_attribute(any, "Weight", Some(&Value::Number(number.into())))?,
            (6, _) => edit.set_attribute(any, "Weight", None)?,
            (7, _) => edit.add_tag(any, "Heavy")?,
            (8, _) => edit.remove_tag(any, "Heavy")?,
            (9, _) => {
                let new = edit.create("Part")?;
                edit.set_parent(new, other)?;
                edit.put_among(new, 0)?;
            }
            (10, _) => {
                if let Some(copy) = edit.copy(any)? {
                    edit.set_parent(copy, world)?;
                }
            }
            (11, _) => edit.set_parent(any, other)?,
            (12, _) => edit.remove(any)?,
            (13, Some(part)) => {
                let to = CFrame {
                    position: [number, 3.0, 0.0],
                    ..CFrame::IDENTITY
                };
                edit.pivot_to(part, to)?;
            }
            _ => {}
        }
        Ok(())
    });
}

#[test]
fn any_mix_of_changes_is_taken_back_and_done_again_to_the_same_place() {
    for seed in 1..=12 {
        let mut editor = Editor::new(None);
        editor.state.show(blocks());
        let state = &mut editor.state;
        let mut chance = Chance(seed * 7919);
        let all = |state: &State| whole(state.document.as_ref().unwrap().model());
        let number = |state: &State| state.document.as_ref().unwrap().history().state();
        // What the place was in each of its states, to be the same whenever it is in one again.
        let mut states = BTreeMap::from([(number(state), all(state))]);
        for _ in 0..150 {
            match chance.below(10) {
                0 | 1 => state.undo(),
                2 => state.redo(),
                3 => {
                    // Several in one go, which may be called off.
                    state.begin("Several");
                    for _ in 0..4 {
                        change(state, &mut chance);
                    }
                    match chance.below(2) {
                        0 => state.cancel(),
                        _ => state.finish(),
                    }
                }
                _ => change(state, &mut chance),
            }
            let now = all(state);
            let before = states.entry(number(state)).or_insert_with(|| now.clone());
            assert_eq!(*before, now, "seed {seed}");
        }
        let last = number(state);
        while !state.document.as_ref().unwrap().history().is_empty() {
            state.undo();
            assert_eq!(states[&number(state)], all(state), "seed {seed}");
        }
        assert_eq!(number(state), 0);
        while number(state) != last {
            let before = number(state);
            state.redo();
            assert_ne!(number(state), before);
        }
        assert_eq!(states[&last], all(state), "seed {seed}");
    }
}

#[test]
fn what_fails_changes_nothing_and_says_why() {
    let mut editor = Editor::new(None);
    editor.state.show(blocks());
    let state = &mut editor.state;
    let before = whole(state.document.as_ref().unwrap().model());
    let world = named(state, "Workspace");
    let one = named(state, "One");
    let done = state.edit("Too much", |edit| {
        edit.set(one, "Name", "Other".into())?;
        edit.remove(world)
    });
    assert!(done.is_none());
    assert_eq!(before, whole(state.document.as_ref().unwrap().model()));
    assert!(state.document.as_ref().unwrap().history().is_empty());
    let last = state.output.lines().iter().last().unwrap().words.clone();
    assert_eq!(last, "Too much: Workspace cannot be deleted");
}

#[test]
fn a_place_that_is_a_file_is_only_looked_at() {
    let Some(mut screen) = Screen::new(Editor::new(None), [1400, 860], 1.0) else {
        return;
    };
    screen.open(&places::path(places::BASEPLATE));
    assert!(screen.find(Role::Label, "only to look at").is_some());
    screen.press(Role::TreeItem, "Baseplate");
    screen.tap(Key::Delete);
    screen.rest();
    assert!(screen.find(Role::TreeItem, "Baseplate").is_some());
    assert!(screen.find(Role::TextInput, "Size").is_none());
    assert!(!screen.editor.state.begin("Anything"));
    let said = screen.troubles();
    assert!(
        said.iter()
            .any(|line| line.contains("placewright-cli import")),
        "{said:?}"
    );
}

fn select(screen: &mut Screen, names: &[&str]) {
    for (n, name) in names.iter().enumerate() {
        let at = screen.at(Role::TreeItem, name);
        let with = if n == 0 {
            Modifiers::NONE
        } else {
            Modifiers::COMMAND
        };
        screen.click(at, with);
    }
    screen.rest();
}

/// Types into a box by its name, in place of what is in it.
fn fill(screen: &mut Screen, name: &str, text: &str) {
    screen.press(Role::TextInput, name);
    screen.step(Vec::new());
    screen.step(vec![Event::Text(text.to_owned())]);
}

#[test]
fn properties_are_typed_switched_and_chosen_for_one_or_several() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, &["One"]);
    screen.editor.state.property_filter = "size".to_owned();
    screen.rest();
    fill(&mut screen, "Size", "1, 2.5, 3");
    // Nothing is changed before the person is done.
    assert_eq!(
        get(&screen.editor.state, "One", "Size"),
        Value::Vector3([4.0; 3])
    );
    screen.tap(Key::Enter);
    assert_eq!(
        get(&screen.editor.state, "One", "Size"),
        Value::Vector3([1.0, 2.5, 3.0])
    );
    // Called off, it stays as it was.
    fill(&mut screen, "Size", "9, 9, 9");
    screen.tap(Key::Escape);
    assert_eq!(
        get(&screen.editor.state, "One", "Size"),
        Value::Vector3([1.0, 2.5, 3.0])
    );
    // And what is no size is said to be none.
    fill(&mut screen, "Size", "large");
    screen.tap(Key::Enter);
    assert_eq!(
        get(&screen.editor.state, "One", "Size"),
        Value::Vector3([1.0, 2.5, 3.0])
    );
    assert!(
        screen.troubles()[0].starts_with("Size: "),
        "{:?}",
        screen.troubles()
    );

    // Two that differ, which are then the same. A click elsewhere is being done with it.
    select(&mut screen, &["One", "Two"]);
    keep(&screen.picture(), "mixed-dark.png");
    fill(&mut screen, "Size", "5, 5, 5");
    screen.press(Role::TreeItem, "Three");
    for name in ["One", "Two"] {
        assert_eq!(
            get(&screen.editor.state, name, "Size"),
            Value::Vector3([5.0; 3])
        );
    }
    assert_eq!(
        get(&screen.editor.state, "Three", "Size"),
        Value::Vector3([4.0; 3])
    );
    screen.key(Key::Z, true, Modifiers::COMMAND);
    screen.key(Key::Z, false, Modifiers::COMMAND);
    assert_eq!(
        get(&screen.editor.state, "One", "Size"),
        Value::Vector3([1.0, 2.5, 3.0])
    );
    assert_eq!(
        get(&screen.editor.state, "Two", "Size"),
        Value::Vector3([4.0; 3])
    );

    // A switch that is on for one and not for the other.
    screen.editor.state.property_filter = "canc".to_owned();
    select(&mut screen, &["Two"]);
    let of = |screen: &Screen| screen.find(Role::CheckBox, "CanCollide").unwrap().toggled();
    assert_eq!(of(&screen), Some(Toggled::True));
    screen.press(Role::CheckBox, "CanCollide");
    screen.step(Vec::new());
    assert_eq!(of(&screen), Some(Toggled::False));
    select(&mut screen, &["Two", "Three"]);
    assert_eq!(of(&screen), Some(Toggled::Mixed));
    screen.press(Role::CheckBox, "CanCollide");
    for name in ["Two", "Three"] {
        assert_eq!(
            get(&screen.editor.state, name, "CanCollide"),
            Value::Bool(true)
        );
    }

    // One of a list.
    screen.editor.state.property_filter = "material".to_owned();
    screen.rest();
    screen.press(Role::ComboBox, "Material");
    screen.rest();
    keep(&screen.picture(), "choice-dark.png");
    screen.press(Role::Button, "Wood");
    let model = screen.editor.state.document.as_ref().unwrap().model();
    let wood = model
        .class_db()
        .enum_item("Material", "Wood")
        .unwrap()
        .value;
    for name in ["Two", "Three"] {
        let value = get(&screen.editor.state, name, "Material");
        assert_eq!(value, Value::enum_item("Material", wood));
    }
}

#[test]
fn attributes_and_tags_are_added_changed_and_taken_away() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, &["One", "Two"]);
    // The groups above folded, so that these are in sight.
    for group in [
        "Appearance",
        "Data",
        "Transform",
        "Pivot",
        "Behavior",
        "Collision",
        "Part",
    ] {
        if screen.find(Role::DisclosureTriangle, group).is_some() {
            screen.press(Role::DisclosureTriangle, group);
            screen.step(Vec::new());
        }
    }
    let held = |screen: &Screen, name: &str| {
        let state = &screen.editor.state;
        let model = state.document.as_ref().unwrap().model();
        let id = named(state, name);
        (
            placewright_classdata::attributes(model, id),
            model.tags(id).unwrap().iter().count(),
        )
    };
    screen.rest();
    screen.press(Role::TextInput, "New tag");
    screen.step(vec![Event::Text("Heavy".to_owned())]);
    screen.tap(Key::Enter);
    screen.rest();
    assert_eq!(held(&screen, "One").1, 1);
    assert_eq!(held(&screen, "Two").1, 1);
    screen.press(Role::TextInput, "New attribute");
    screen.step(vec![Event::Text("Owner".to_owned())]);
    screen.press(Role::Button, "Add attribute");
    screen.rest();
    keep(&screen.picture(), "attributes-dark.png");
    fill(&mut screen, "Owner", "Somebody");
    screen.tap(Key::Enter);
    for name in ["One", "Two"] {
        let owner = ("Owner".to_owned(), Value::string("Somebody"));
        assert_eq!(held(&screen, name).0, [owner]);
    }
    screen.press(Role::Button, "Remove Owner");
    screen.rest();
    screen.press(Role::Button, "Remove Heavy");
    assert_eq!(held(&screen, "One"), (Vec::new(), 0));
}

#[test]
fn a_thing_is_given_another_name_in_its_row() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, &["One"]);
    screen.tap(Key::F2);
    screen.rest();
    assert!(screen
        .find(Role::TextInput, "Name in the explorer")
        .is_some());
    screen.step(vec![Event::Text("First".to_owned())]);
    keep(&screen.picture(), "rename-dark.png");
    screen.tap(Key::Enter);
    screen.rest();
    assert!(screen.find(Role::TreeItem, "First").is_some());
    assert!(find(&screen.editor.state, "One").is_none());
    assert!(screen
        .find(Role::TextInput, "Name in the explorer")
        .is_none());
    screen.key(Key::Z, true, Modifiers::COMMAND);
    assert!(find(&screen.editor.state, "One").is_some());
}

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// Drags from one point to another, in steps as a mouse does.
fn drag(screen: &mut Screen, from: Pos2, to: Pos2, before_end: impl FnOnce(&mut Screen)) {
    screen.step(vec![Event::PointerMoved(from)]);
    screen.step(vec![button(from, true)]);
    for n in 1..=8 {
        let at = from + (to - from) * (n as f32 / 8.0);
        screen.step(vec![Event::PointerMoved(at)]);
    }
    before_end(screen);
    screen.step(vec![button(to, false)]);
    screen.rest();
}

#[test]
fn rows_dragged_in_the_explorer_go_into_another() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, &["One", "Two"]);
    let from = screen.at(Role::TreeItem, "Two");
    let to = screen.at(Role::TreeItem, "House");
    drag(&mut screen, from, to, |screen| {
        keep(&screen.picture(), "drag-dark.png");
    });
    let state = &screen.editor.state;
    let house = named(state, "House");
    for name in ["One", "Two"] {
        assert_eq!(get(state, name, "Parent"), Value::Instance(Some(house)));
    }
    assert_eq!(state.document.as_ref().unwrap().history().len(), 1);
    // A thing does not go into itself.
    let (from, to) = (
        screen.at(Role::TreeItem, "House"),
        screen.at(Role::TreeItem, "One"),
    );
    drag(&mut screen, from, to, |_| {});
    assert_eq!(
        screen
            .editor
            .state
            .document
            .as_ref()
            .unwrap()
            .history()
            .len(),
        1
    );
    // Called off, nothing moves.
    let from = screen.at(Role::TreeItem, "Three");
    let to = screen.at(Role::TreeItem, "House");
    drag(&mut screen, from, to, |screen| screen.tap(Key::Escape));
    let world = named(&screen.editor.state, "Workspace");
    let three = get(&screen.editor.state, "Three", "Parent");
    assert_eq!(three, Value::Instance(Some(world)));
}

#[test]
fn a_box_in_the_view_selects_what_is_in_it() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    let state = &screen.editor.state;
    let shown = state.shown.unwrap();
    let at = |name: &str| {
        let Value::Vector3(at) = get(state, name, "Position") else {
            unreachable!()
        };
        shown.point(at).unwrap()
    };
    let room = Vec2::splat(60.0);
    let (one, two, three) = (at("One"), at("Two"), at("Three"));
    drag(&mut screen, one - room, two + room, |screen| {
        keep(&screen.picture(), "box-dark.png");
    });
    let names = |screen: &Screen| {
        let state = &screen.editor.state;
        let model = state.document.as_ref().unwrap().model();
        let ids = state.selection.ids().iter();
        ids.map(|id| model.name(*id).unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&screen), ["One", "Two"]);
    screen.step(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
    drag(&mut screen, three - room, three + room, |_| {});
    assert_eq!(names(&screen), ["One", "Two", "Three"]);
}

#[test]
fn a_property_that_names_an_instance_is_picked_in_the_view() {
    let Some(mut screen) = with_blocks() else {
        return;
    };
    select(&mut screen, &["House"]);
    screen.editor.state.property_filter = "primary".to_owned();
    screen.rest();
    keep(&screen.picture(), "instance-dark.png");
    screen.press(Role::Button, "Pick PrimaryPart");
    screen.rest();
    // What is not in the model is refused by the engine, and what is, is taken.
    let house = named(&screen.editor.state, "House");
    screen.press(Role::DisclosureTriangle, "Unfold House");
    screen.rest();
    screen.press(Role::TreeItem, "Roof");
    screen.rest();
    let roof = named(&screen.editor.state, "Roof");
    let primary = get(&screen.editor.state, "House", "PrimaryPart");
    assert_eq!(primary, Value::Instance(Some(roof)));
    assert_eq!(screen.editor.state.selection.ids(), [house]);
    screen.press(Role::Button, "Clear PrimaryPart");
    let primary = get(&screen.editor.state, "House", "PrimaryPart");
    assert!(matches!(primary, Value::Nil | Value::Instance(None)));
}
