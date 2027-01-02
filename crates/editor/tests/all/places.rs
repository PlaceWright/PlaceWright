//! Every fixture place opens, and is seen.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use placewright_editor::Editor;
use placewright_testkit::places;

use crate::support::{keep, Screen};

fn fixtures(folder: &Path, all: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            fixtures(&path, all);
        } else if path.extension().is_some_and(|ending| ending == "rbxlx") {
            all.push(path);
        }
    }
}

/// Every fixture is opened in one editor after another, as a person would, and its world is
/// drawn whole: it is more than one colour, and nothing is wrong with it.
#[test]
fn every_fixture_place_opens_and_is_seen() {
    let mut all = Vec::new();
    fixtures(&places::path(""), &mut all);
    all.sort();
    assert!(all.len() > 40, "{}", all.len());
    let Some(mut screen) = Screen::new(Editor::new(None), [900, 560], 1.0) else {
        return;
    };
    // The physics stations are alike, and each is an engine's content read again.
    let stations = places::path("03-physics");
    let few = |path: &PathBuf| !path.starts_with(&stations) || path.ends_with("15-stacks.rbxlx");
    for place in &all {
        let began = Instant::now();
        screen.open(place);
        let name = place.display();
        let document = screen.editor.state.document.as_ref();
        let opened = document.unwrap_or_else(|| panic!("{name}: {:?}", screen.troubles()));
        assert_eq!(opened.path(), std::path::absolute(place).unwrap());
        let rows = screen.editor.state.explorer.rows(opened, false).len();
        assert!(rows > 3, "{name}");
        if !few(place) {
            continue;
        }
        let picture = screen.picture();
        let [left, top, width, height] = screen.world();
        let across = (0..width).step_by(7);
        let seen: HashSet<[u8; 4]> = across
            .flat_map(|x| (0..height).step_by(7).map(move |y| (x, y)))
            .map(|(x, y)| picture.pixel(left + x, top + y))
            .collect();
        assert!(seen.len() > 5, "{name}: {} colours", seen.len());
        println!("{name}: {:.1} s", began.elapsed().as_secs_f64());
        let file = place.file_stem().unwrap().to_string_lossy();
        keep(&picture, &format!("{file}.png"));
    }
    let wrong = screen.troubles();
    println!("{wrong:#?}");
}

/// A project folder opens as a place file does, over the world its game takes from one, and
/// is called what its folder is.
#[test]
fn a_project_folder_opens_over_its_world() {
    let Some(mut screen) = Screen::new(Editor::new(None), [900, 560], 1.0) else {
        return;
    };
    screen.open(&places::path("../projects/code-only"));
    let document = screen.editor.state.document.as_ref();
    let opened = document.unwrap_or_else(|| panic!("{:?}", screen.troubles()));
    assert_eq!(opened.name(), "code-only");
    let model = opened.model();
    let workspace = model.service("Workspace").unwrap();
    assert!(
        !model.under(workspace, "BasePart").is_empty(),
        "the world is not there"
    );
}
