//! What is inserted, copied, grouped, turned and held fast, in the menus and by the keys. What
//! each does is in [`building`](crate::building).

use std::rc::Rc;

use egui::{Key, KeyboardShortcut, Modifiers, Ui};

use crate::building::is_group;
use crate::document::Document;
use crate::icons::Icon;
use crate::registry::{Action, Adding, Button, MenuEntry, MenuItem, Registry, Shortcut};
use crate::state::State;

/// The parts that are inserted by name: the action, what each is called, its class and shape.
type Part = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const PARTS: &[Part] = &[
    ("insert-part", "Part", "Part", None),
    ("insert-ball", "Ball", "Part", Some("Ball")),
    ("insert-cylinder", "Cylinder", "Part", Some("Cylinder")),
    ("insert-wedge", "Wedge", "WedgePart", None),
    ("insert-corner", "Corner wedge", "CornerWedgePart", None),
];

fn selected(state: &State) -> bool {
    state.can_change() && !state.selection.is_empty() && !state.is_changing()
}

pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    inserting(to)?;
    copying(to)?;
    arranging(to)?;
    for (action, icon) in [("insert-part", Icon::Part), ("snap", Icon::Snap)] {
        to.button(Button {
            id: action.to_owned(),
            action: action.to_owned(),
            icon,
        })?;
    }
    entries(to)?;
    keys(to)
}

fn inserting(to: &mut Adding<'_>) -> Result<(), String> {
    for (id, name, class, shape) in PARTS.iter().copied() {
        let insert = move |state: &mut State| state.insert(class, shape);
        let about = "Put one on what is under the pointer, or in the middle of the view";
        to.action(
            Action::new(id, name, insert)
                .about(about)
                .can(State::can_change),
        )?;
    }
    to.action(
        Action::new("insert-object", "Object\u{2026}", |state| {
            state.inserting = Some(String::new());
        })
        .about("Put any class in what is selected")
        .can(State::can_change),
    )
}

fn copying(to: &mut Adding<'_>) -> Result<(), String> {
    let copies = |state: &mut State| {
        let copied = state.copy_selected();
        state.give_clipboard(copied);
    };
    to.action(Action::new("copy", "Copy", copies).can(|state| !state.selection.is_empty()))?;
    let cuts = |state: &mut State| {
        let Some(copied) = state.copy_selected() else {
            return;
        };
        state.give_clipboard(Some(copied));
        let ids = state.outermost_selected();
        state.edit("Cut", |edit| ids.iter().try_for_each(|id| edit.remove(*id)));
    };
    to.action(Action::new("cut", "Cut", cuts).can(selected))?;
    let pastes = |state: &State| state.can_change() && state.clipboard.is_some();
    to.action(
        Action::new("paste", "Paste", |state| state.paste(false))
            .about("Put what was copied on what is under the pointer")
            .can(pastes),
    )?;
    to.action(
        Action::new("paste-into", "Paste into", |state| state.paste(true))
            .about("Put what was copied in what is selected, where it was in the world")
            .can(move |state| pastes(state) && !state.selection.is_empty()),
    )?;
    to.action(
        Action::new("duplicate", "Duplicate", State::duplicate_selected)
            .about("Copy what is selected, where it is")
            .can(selected),
    )
}

fn arranging(to: &mut Adding<'_>) -> Result<(), String> {
    to.action(
        Action::new("select-all", "Select all", State::select_all)
            .can(|state| state.document.is_some()),
    )?;
    to.action(
        Action::new("group", "Group as a model", |state| {
            state.group_selected("Model");
        })
        .can(selected),
    )?;
    to.action(
        Action::new("group-folder", "Group as a folder", |state| {
            state.group_selected("Folder");
        })
        .can(selected),
    )?;
    to.action(
        Action::new("ungroup", "Ungroup", State::ungroup_selected).can(|state| {
            let model = state.document.as_ref().map(Document::model);
            let mut ids = state.selection.ids().iter();
            selected(state) && model.is_some_and(|model| ids.any(|id| is_group(model, *id)))
        }),
    )?;
    for (id, name, property, about) in [
        (
            "anchor",
            "Anchor",
            "Anchored",
            "Hold parts fast, or let them go",
        ),
        (
            "lock",
            "Lock",
            "Locked",
            "Have clicks in the view pass through parts, or not",
        ),
    ] {
        let switch = move |state: &mut State| state.switch_selected(property);
        to.action(Action::new(id, name, switch).about(about).can(selected))?;
    }
    to.action(
        Action::new("turn-quarter", "Turn a quarter", |state| {
            state.turn_selected([0.0, 1.0, 0.0]);
        })
        .can(selected),
    )?;
    to.action(
        Action::new("tilt-quarter", "Tilt a quarter", |state| {
            state.turn_selected(beside(state));
        })
        .can(selected),
    )?;
    to.action(
        Action::new("snap", "Move and turn in steps", |state| {
            state.preferences.snap = !state.preferences.snap;
        })
        .about("Shift does the other while something is dragged")
        .on(|state| state.preferences.snap),
    )?;
    to.action(
        Action::new("own-axes", "Handles on its own axes", |state| {
            state.preferences.own_axes = !state.preferences.own_axes;
        })
        .about("The handles go the way the thing is turned, and not the world's ways")
        .on(|state| state.preferences.own_axes),
    )
}

fn keys(to: &mut Adding<'_>) -> Result<(), String> {
    let (command, shift, alt) = (Modifiers::COMMAND, Modifiers::SHIFT, Modifiers::ALT);
    for (modifiers, key, action) in [
        (command, Key::I, "insert-object"),
        (command, Key::C, "copy"),
        (command, Key::X, "cut"),
        (command, Key::V, "paste"),
        (command | shift, Key::V, "paste-into"),
        (command, Key::D, "duplicate"),
        (command, Key::A, "select-all"),
        (command, Key::G, "group"),
        (command | alt, Key::G, "group-folder"),
        (command, Key::U, "ungroup"),
        (alt, Key::A, "anchor"),
        (alt, Key::L, "lock"),
        (command, Key::R, "turn-quarter"),
        (command, Key::T, "tilt-quarter"),
        (command, Key::L, "own-axes"),
    ] {
        to.shortcut(Shortcut {
            keys: KeyboardShortcut::new(modifiers, key),
            action: action.to_owned(),
        })?;
    }
    Ok(())
}

fn entries(to: &mut Adding<'_>) -> Result<(), String> {
    for (menu, group, id) in [
        ("Edit", "copies", "cut"),
        ("Edit", "copies", "copy"),
        ("Edit", "copies", "paste"),
        ("Edit", "copies", "paste-into"),
        ("Edit", "copies", "duplicate"),
        ("Edit", "groups", "group"),
        ("Edit", "groups", "group-folder"),
        ("Edit", "groups", "ungroup"),
        ("Edit", "selection", "select-all"),
        ("Insert", "parts", "insert-part"),
        ("Insert", "parts", "insert-ball"),
        ("Insert", "parts", "insert-cylinder"),
        ("Insert", "parts", "insert-wedge"),
        ("Insert", "parts", "insert-corner"),
        ("Insert", "any", "insert-object"),
        ("Build", "parts", "anchor"),
        ("Build", "parts", "lock"),
        ("Build", "turns", "turn-quarter"),
        ("Build", "turns", "tilt-quarter"),
        ("Build", "handles", "own-axes"),
        ("Build", "handles", "snap"),
    ] {
        to.menu(MenuEntry {
            id: id.to_owned(),
            menu: menu.to_owned(),
            group: group.to_owned(),
            item: MenuItem::Action(id.to_owned()),
        })?;
    }
    to.menu(MenuEntry {
        id: "steps".to_owned(),
        menu: "Build".to_owned(),
        group: "handles".to_owned(),
        item: MenuItem::Drawn(Rc::new(steps)),
    })
}

/// How large the steps are.
fn steps(ui: &mut Ui, state: &mut State, _: &Registry) {
    let prefers = &mut state.preferences;
    egui::Grid::new("steps").num_columns(2).show(ui, |ui| {
        for (name, value, unit, speed, most) in [
            ("Move by", &mut prefers.move_step, " studs", 0.05, 1000.0),
            ("Turn by", &mut prefers.turn_step, "\u{b0}", 1.0, 180.0),
        ] {
            let label = ui.label(name);
            let step = egui::DragValue::new(value)
                .range(0.01..=most)
                .speed(speed)
                .suffix(unit);
            ui.add(step).labelled_by(label.id);
            ui.end_row();
        }
    });
}

/// The axis of the world that is most to the camera's right.
fn beside(state: &State) -> [f32; 3] {
    let turned = state.camera.camera().transform.rotation;
    let right = [0, 1, 2].map(|row| turned[row][0]);
    match right[0].abs() >= right[2].abs() {
        true => [right[0].signum(), 0.0, 0.0],
        false => [0.0, 0.0, right[2].signum()],
    }
}
