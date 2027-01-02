//! A file that is saved loads the story again, with its controls as they were set.

use std::path::Path;

use placewright_stories::{Kind, Size, Stands};

use crate::support::{control, errors, game, text, texts, Shown};

const WINDOW: &str = "src/Shop/window.story.luau";

/// Saves a file with something in it another.
fn save(folder: &Path, file: &str, from: &str, to: &str) {
    let file = folder.join(file);
    let source = std::fs::read_to_string(&file).unwrap();
    assert!(source.contains(from), "{from}");
    std::fs::write(&file, source.replace(from, to)).unwrap();
}

/// The check of the slice, but for what is seen: a React story at three sizes.
#[test]
fn a_story_keeps_its_values_when_its_file_is_saved() {
    let folder = game("saved");
    let mut shown = Shown::of(&folder, "Shop.window");
    let sizes: Vec<[u32; 2]> = shown
        .stories
        .panes
        .iter()
        .map(|it| it.size.pixels)
        .collect();
    assert_eq!(sizes, [[844, 390], [1180, 820], [1920, 1080]]);
    assert_eq!(texts(&shown.stories, "Title"), ["Shop 0"; 3]);

    let controls = &mut shown.stories.controls;
    *control(controls, "Title") = Kind::Text("Market".to_owned());
    if let Kind::Number { value, .. } = control(controls, "Count") {
        *value = 1.0;
    }
    shown.rest();
    assert_eq!(texts(&shown.stories, "Title"), ["Market 0"; 3]);

    // What is written anew is seen, a default nobody had changed is the new one, and what
    // was set is as it was.
    save(
        &folder,
        WINDOW,
        "{now.Title} {bought}",
        "{now.Title}! {bought} of {now.Columns}",
    );
    shown.until("loaded again", |stories| stories.reloads() == 1);
    shown.until_mounted();
    assert_eq!(texts(&shown.stories, "Title"), ["Market! 0 of 2"; 3]);
    save(
        &folder,
        WINDOW,
        "ControlValue = 2, Min = 1",
        "ControlValue = 4, Min = 1",
    );
    shown.until("loaded again", |stories| stories.reloads() == 2);
    shown.until_mounted();
    assert_eq!(texts(&shown.stories, "Title"), ["Market! 0 of 4"; 3]);
    let count = control(&mut shown.stories.controls, "Count");
    assert!(
        matches!(count, Kind::Number { value: 1.0, .. }),
        "{count:?}"
    );
    assert!(errors(&shown.stories).is_empty());

    // A size that is added has them too, and leaves the others as they stand.
    let before = shown.stories.panes[0].id();
    let sizes = vec![Size::of([844, 390]), Size::of([500, 500])];
    shown.stories.set_sizes(sizes);
    shown.until_mounted();
    assert_eq!(shown.stories.panes[0].id(), before);
    assert_eq!(texts(&shown.stories, "Title"), ["Market! 0 of 4"; 2]);
}

/// A module the story uses is as good as its own, and a mistake is put right by saving again.
#[test]
fn a_mistake_is_shown_until_it_is_put_right() {
    let folder = game("mistake");
    let mut shown = Shown::of(&folder, "react");
    *control(&mut shown.stories.controls, "Text") = Kind::Text("mine".to_owned());

    save(
        &folder,
        "libraries/React.luau",
        "return React",
        "return React +",
    );
    shown.until("loaded again", |stories| stories.reloads() == 1);
    shown.until("wrong", |stories| {
        let mut panes = stories.panes.iter();
        panes.all(|pane| matches!(pane.stands, Stands::Wrong(_)))
    });
    save(
        &folder,
        "libraries/React.luau",
        "return React +",
        "return React",
    );
    shown.until("loaded again", |stories| stories.reloads() == 2);
    shown.until_mounted();
    assert_eq!(text(&shown.stories.panes[0], "").as_deref(), Some("mine"));

    // So is one in the project file, which leaves no place to show.
    save(&folder, "default.project.json", "\"tree\":", "\"tree\"");
    shown.until("in trouble", |stories| stories.trouble.is_some());
    save(&folder, "default.project.json", "\"tree\"", "\"tree\":");
    shown.until("out of it", |stories| stories.trouble.is_none());
    shown.until_mounted();
    assert_eq!(text(&shown.stories.panes[0], "").as_deref(), Some("mine"));
}

/// A project that is wrong to begin with is read once it is not, and a story that is new is
/// in the list.
#[test]
fn what_was_wrong_from_the_start_is_put_right() {
    let folder = game("started");
    save(&folder, "default.project.json", "\"tree\":", "\"tree\"");
    let mut shown = Shown::new(&folder, crate::support::wanted("vide"));
    shown.until("in trouble", |stories| stories.trouble.is_some());
    save(&folder, "default.project.json", "\"tree\"", "\"tree\":");
    shown.until_mounted();
    assert_eq!(shown.stories.chosen().unwrap().name, "vide");

    std::fs::write(folder.join("src/new.story.luau"), "return function() end").unwrap();
    shown.until("listed", |stories| {
        let listing = stories.listing.as_ref();
        listing.is_some_and(|listing| listing.find("new").is_ok())
    });
    assert_eq!(shown.stories.chosen().unwrap().name, "vide");
}
