//! What the constraints that show are drawn as, in the constraints place.

use placewright_core::Value;
use placewright_render::Shape;
use placewright_testkit::places::constraints_station;

/// How many more blocks the station takes with a constraint shown than hidden.
fn drawn(number: usize, name: &str) -> usize {
    let (mut model, station) = constraints_station(number);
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
    let (model, station) = constraints_station(14);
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
    let (mut model, station) = constraints_station(14);
    let rod = model.find_first_child(station, "Swing").unwrap().unwrap();
    let with = placewright_scene::blocks(&model).len();
    model.set(rod, "Enabled", Value::Bool(false)).unwrap();
    assert_eq!(placewright_scene::blocks(&model).len(), with - 1);
}
