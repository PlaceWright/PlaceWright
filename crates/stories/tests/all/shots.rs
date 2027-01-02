//! Pictures written with no window.

use placewright_stories::shot;
use placewright_stories::{Size, Wanted};
use placewright_testkit::process;

use crate::support::{game, gpu, graphics, project, wanted};

#[test]
fn a_story_is_written_at_each_size() {
    if graphics().is_none() {
        return;
    }
    let folder = game("shots");
    let wanted = Wanted {
        sizes: vec![Size::of([400, 300]), Size::of([300, 400])],
        set: vec![
            ("Back".to_owned(), "#ff8800".to_owned()),
            ("Limits.Count".to_owned(), "0".to_owned()),
        ],
        ..wanted("Shop.window")
    };
    let shots = shot::write(project(&folder), wanted, &folder.join("out"), gpu()).unwrap();
    let [shot] = &shots[..] else {
        panic!("{shots:?}");
    };
    assert!(!shot.is_wrong(), "{:?}", shot.lines);
    // Its name is another story's too.
    let name = "ReplicatedStorage.Interface.Shop.window.story";
    let files = ["400x300", "300x400"].map(|size| folder.join(format!("out/{name}-{size}.png")));
    assert_eq!(shot.files, files);
    for (file, size) in files.iter().zip([[400, 300], [300, 400]]) {
        let picture = process::picture(file);
        assert_eq!([picture.width, picture.height], size);
        let [width, height] = size;
        let story = process::pixel(&picture, width / 4, height - 10);
        assert_eq!(story, [0xff, 0x88, 0]);
        let behind = process::pixel(&picture, width * 3 / 4, height - 10);
        assert!(behind.iter().all(|part| *part < 60), "{behind:?}");
    }
}

/// With none named it is every story, and what is wrong with one is no reason to leave out
/// the others.
#[test]
fn every_story_is_written() {
    if graphics().is_none() {
        return;
    }
    let folder = game("all-shots");
    let wanted = Wanted {
        sizes: vec![Size::of([200, 100])],
        ..Wanted::default()
    };
    let shots = shot::write(project(&folder), wanted, &folder.join("out"), gpu()).unwrap();
    let wrong = shots.iter().filter(|shot| shot.is_wrong());
    let wrong: Vec<&str> = wrong.map(|shot| shot.story.name.as_str()).collect();
    assert_eq!(wrong, ["exported", "fails", "library", "mounts"]);
    for shot in &shots {
        assert_eq!(shot.files.is_empty(), shot.is_wrong(), "{}", shot.story.key);
    }
    assert_eq!(shots.len(), 14);
}
