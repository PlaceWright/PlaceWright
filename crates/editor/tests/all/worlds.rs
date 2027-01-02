//! Small worlds to change, with no file behind them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_editor::document::Document;
use placewright_editor::{Editor, State};

use crate::support::Screen;

/// Ground that is locked with three blocks in a row on it, and a house of two parts.
pub fn blocks() -> Document {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    for service in [
        "Workspace",
        "Lighting",
        "ReplicatedStorage",
        "ServerStorage",
    ] {
        model.create_service(service).unwrap();
    }
    let world = model.service("Workspace").unwrap();
    let mut part = |name: &str, size: [f32; 3], at: [f32; 3], parent: InstanceId| {
        let id = model.create("Part").unwrap();
        let at = CFrame {
            position: at,
            ..CFrame::IDENTITY
        };
        model.set(id, "Name", name.into()).unwrap();
        model.set(id, "Size", Value::Vector3(size)).unwrap();
        model.set(id, "CFrame", Value::CFrame(at)).unwrap();
        model.set(id, "Anchored", Value::Bool(true)).unwrap();
        model.set_parent(id, Some(parent)).unwrap();
        id
    };
    let ground = part("Ground", [200.0, 2.0, 200.0], [0.0, -1.0, 0.0], world);
    part("One", [4.0, 4.0, 4.0], [-8.0, 2.0, 0.0], world);
    part("Two", [4.0, 4.0, 4.0], [0.0, 2.0, 0.0], world);
    part("Three", [4.0, 4.0, 4.0], [8.0, 2.0, 0.0], world);
    let walls = part("Walls", [6.0, 4.0, 6.0], [0.0, 2.0, -14.0], world);
    let roof = part("Roof", [7.0, 1.0, 7.0], [0.0, 4.5, -14.0], world);
    model.set(ground, "Locked", Value::Bool(true)).unwrap();
    let house = model.create("Model").unwrap();
    model.set(house, "Name", "House".into()).unwrap();
    model.set_parent(house, Some(world)).unwrap();
    for part in [walls, roof] {
        model.set_parent(part, Some(house)).unwrap();
    }
    Document::new(PathBuf::from("blocks/default.project.json"), model)
}

/// An editor with [`blocks`] open.
pub fn with_blocks() -> Option<Screen> {
    let mut screen = Screen::new(Editor::new(None), [1400, 860], 1.0)?;
    screen.editor.state.show(blocks());
    screen.rest();
    Some(screen)
}

pub fn named(state: &State, name: &str) -> InstanceId {
    find(state, name).unwrap_or_else(|| panic!("there is no `{name}`"))
}

pub fn find(state: &State, name: &str) -> Option<InstanceId> {
    let model = state.document.as_ref().unwrap().model();
    let all = model.descendants(model.root()).unwrap();
    all.into_iter()
        .find(|id| *model.name(*id).unwrap() == *name)
}

pub fn get(state: &State, name: &str, property: &str) -> Value {
    let model = state.document.as_ref().unwrap().model();
    model.get(named(state, name), property).unwrap()
}

/// All there is in a place, to compare it with what it was: each instance by its number,
/// with its parent and its place among that one's children.
pub fn whole(model: &DataModel) -> BTreeMap<String, String> {
    let all = model.descendants(model.root()).unwrap();
    let told = all.into_iter().map(|id| {
        let mut properties: Vec<String> = model
            .properties(id)
            .unwrap()
            .map(|(name, value)| format!("{name}: {value:?}"))
            .collect();
        properties.sort();
        let class = model.class_name(id).unwrap();
        let name = model.name(id).unwrap();
        let parent = model.parent(id).unwrap();
        let children = model.children(id).unwrap();
        let words = format!("{class} {name} in {parent:?} with {children:?}: {properties:?}");
        (format!("{id:?}"), words)
    });
    told.collect()
}
