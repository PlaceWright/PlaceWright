//! The lists of tools, added to as a plugin will.

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use egui::accesskit::Role;
use egui::{Key, KeyboardShortcut, Modifiers};
use placewright_editor::icons::Icon;
use placewright_editor::registry::{
    Action, Adding, Button, Field, MenuEntry, MenuItem, Panel, Shortcut, Side, ViewTool,
};
use placewright_editor::theme::Use;
use placewright_editor::{Editor, OURS};
use placewright_testkit::places;

use crate::support::Screen;

const PLUGIN: &str = "Counter";

/// A plugin of one tool of every kind, which count what is done with them.
fn add(to: &mut Adding<'_>, count: &Rc<Cell<u32>>, drawn: &Rc<Cell<u32>>) -> Result<(), String> {
    let (counts, draws) = (Rc::clone(count), Rc::clone(drawn));
    to.action(Action::new("counter.count", "Count", move |_| {
        counts.set(counts.get() + 1);
    }))?;
    to.button(Button {
        id: "counter.button".to_owned(),
        action: "counter.count".to_owned(),
        icon: Icon::Focus,
    })?;
    to.menu(MenuEntry {
        id: "counter.entry".to_owned(),
        menu: "Counter".to_owned(),
        group: String::new(),
        item: MenuItem::Action("counter.count".to_owned()),
    })?;
    to.shortcut(Shortcut {
        keys: KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::O),
        action: "counter.count".to_owned(),
    })?;
    to.panel(Panel {
        id: "counter.panel".to_owned(),
        name: "Counted".to_owned(),
        side: Side::Right,
        size: 300.0,
        draw: Rc::new(|ui, state, _| {
            ui.colored_label(state.colour(Use::Done), "counted so far");
        }),
    })?;
    to.tool(ViewTool {
        id: "counter.tool".to_owned(),
        name: "Count parts".to_owned(),
        about: "Counts a picture".to_owned(),
        icon: Icon::Focus,
        run: Rc::new(move |_, _| draws.set(draws.get() + 1)),
    })?;
    to.field(Field {
        id: "counter.anchored".to_owned(),
        of: Rc::new(|property| property.name == "Anchored"),
        draw: Rc::new(|ui, _, _| {
            ui.label("held fast");
        }),
    })
}

#[test]
fn a_tool_of_every_kind_is_added_used_and_taken_away_as_the_editors_own_are() {
    let Some(mut screen) = Screen::new(Editor::new(None), [1400, 860], 1.0) else {
        return;
    };
    let (count, drawn) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    add(&mut screen.editor.registry.adding(PLUGIN), &count, &drawn).unwrap();
    screen.open(&places::path(places::BASEPLATE));

    screen.press(Role::Button, "Count");
    assert_eq!(count.get(), 1, "the button");
    screen.press(Role::Button, "Counter");
    screen.rest();
    // The menu's entry is the later of the two of that name.
    assert!(screen.editor.act("counter.count"));
    assert_eq!(count.get(), 2, "the action");
    let keys = Modifiers::COMMAND | Modifiers::SHIFT;
    screen.key(Key::O, true, keys);
    screen.key(Key::O, false, keys);
    assert_eq!(count.get(), 3, "the shortcut");
    assert_eq!(screen.editor.state.take_ask(), None, "Ctrl+O is another");

    screen.press(Role::Button, "Count parts");
    screen.rest();
    assert!(drawn.get() > 0, "the view's tool");

    screen.press(Role::TreeItem, "Baseplate");
    screen.rest();
    assert!(screen.find(Role::Label, "held fast").is_some(), "the field");
    screen.press(Role::Tab, "Counted");
    screen.rest();
    assert!(
        screen.find(Role::Label, "counted so far").is_some(),
        "the panel"
    );

    screen.editor.registry.remove(PLUGIN);
    screen.rest();
    assert!(screen.find(Role::Label, "counted so far").is_none());
    assert!(screen.find(Role::Label, "held fast").is_none());
    assert!(screen.find(Role::Button, "Counter").is_none());
    assert!(!screen.editor.act("counter.count"));
}

#[test]
fn an_entry_that_another_has_is_refused() {
    let mut editor = Editor::new(None);
    let registry = &mut editor.registry;
    assert!(registry.panels.iter().count() >= 3);
    for panel in registry.panels.iter() {
        assert_eq!(registry.panels.owner(&panel.id), Some(OURS));
    }
    let taken = registry.adding(PLUGIN).shortcut(Shortcut {
        keys: KeyboardShortcut::new(Modifiers::COMMAND, Key::O),
        action: "close".to_owned(),
    });
    assert!(taken.unwrap_err().contains(OURS));
    let taken = registry
        .adding(PLUGIN)
        .action(Action::new("open", "Mine", |_| {}));
    assert_eq!(taken.unwrap_err(), "`open` is taken by PlaceWright");
}

/// The editor is a program over the engine: nothing of the engine's knows of it.
#[test]
fn no_other_crate_depends_on_the_editor() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut read = 0;
    for entry in fs::read_dir(crates).unwrap() {
        let manifest = entry.unwrap().path().join("Cargo.toml");
        let Ok(text) = fs::read_to_string(&manifest) else {
            continue;
        };
        read += 1;
        let named = text.contains("placewright-editor");
        let own = manifest.parent().unwrap().ends_with("editor");
        assert_eq!(named, own, "{}", manifest.display());
    }
    assert!(read > 20, "{read}");
}
