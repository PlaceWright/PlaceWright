//! What the constraints that show are drawn as, in the constraints place.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::Shape;

/// The place with one station and nothing else, and that station.
fn station(number: usize) -> (DataModel, InstanceId) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/08-constraints/Constraints.rbxlx");
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = placewright_place::load(&std::fs::read(path).unwrap(), &classes).unwrap();
    let workspace = model.service("Workspace").unwrap();
    let all = model.find_first_child(workspace, "Stations").unwrap();
    let all = model.children(all.unwrap()).unwrap();
    for (at, station) in all.iter().enumerate() {
        if at + 1 != number {
            model.destroy(*station).unwrap();
        }
    }
    (model, all[number - 1])
}

/// How many more blocks the station takes with a constraint shown than hidden.
fn drawn(number: usize, name: &str) -> usize {
    let (mut model, station) = station(number);
    let id = model.find_first_child(station, name).unwrap().unwrap();
    let shown = placewright_scene::blocks(&model).len();
    model.set(id, "Visible", Value::Bool(false)).unwrap();
    shown - placewright_scene::blocks(&model).len()
}

#[test]
fn a_taut_rope_is_one_bar_and_a_slack_one_hangs() {
    assert_eq!(drawn(11, "Swing"), 1);
    assert_eq!(drawn(11, "Drop"), 12);
}

#[test]
fn joints_and_springs_are_drawn_where_they_show() {
    assert_eq!(drawn(14, "Swing"), 1);
    assert_eq!(drawn(2, "Cone"), 1);
    assert_eq!(drawn(4, "Hinge"), 1);
    // Its block and the axis it turns about: it has not slid yet, so there is no bar.
    assert_eq!(drawn(9, "Cross"), 2);
    // Eight turns of twelve pieces, and the two ends.
    assert_eq!(drawn(10, "Free"), 98);
}

#[test]
fn a_rod_runs_from_end_to_end_in_its_colour() {
    let (model, station) = station(14);
    let rod = model.find_first_child(station, "Swing").unwrap().unwrap();
    let blocks = placewright_scene::blocks(&model);
    let bar = blocks
        .iter()
        .find(|block| block.shape == Shape::Cylinder && (block.size[0] - 10.0).abs() < 1e-3)
        .expect("the rod");
    assert!((bar.size[1] - 0.3).abs() < 1e-6);
    let color = placewright_classdata::brick_rgb(&model.get(rod, "Color").unwrap()).unwrap();
    assert_eq!([bar.color.r, bar.color.g, bar.color.b], color);
}

#[test]
fn a_constraint_that_is_off_is_not_drawn() {
    let (mut model, station) = station(14);
    let rod = model.find_first_child(station, "Swing").unwrap().unwrap();
    let with = placewright_scene::blocks(&model).len();
    model.set(rod, "Enabled", Value::Bool(false)).unwrap();
    assert_eq!(placewright_scene::blocks(&model).len(), with - 1);
}
