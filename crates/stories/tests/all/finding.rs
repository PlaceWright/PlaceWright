//! Which stories a game has, and what is said of those that cannot be shown.

use placewright_stories::{Stands, Wanted};

use crate::support::{errors, game, project, wanted, Shown};

#[test]
fn stories_are_found_by_storybook_and_folder() {
    let listing = placewright_stories::shot::list(project(&game("found"))).unwrap();
    let [broken, shop] = &listing.books[..] else {
        panic!("{:?}", listing.books);
    };
    assert_eq!(broken.name, "Broken");
    assert!(broken.wrong.as_ref().unwrap().contains("storyRoots"));
    assert_eq!((shop.name.as_str(), &shop.wrong), ("The shop", &None));
    let keys: Vec<&str> = shop
        .stories
        .iter()
        .map(|story| story.key.as_str())
        .collect();
    assert_eq!(keys, ["ReplicatedStorage.Interface.Shop.window.story"]);

    // The others are in the order of their folders, and a package's are none of them.
    let others: Vec<String> = listing
        .others
        .iter()
        .map(|story| format!("{}/{}", story.path.join("/"), story.name))
        .collect();
    let in_folder = |folder: &str| {
        let folder = format!("ReplicatedStorage/Interface/{folder}/");
        let names = others.iter().filter_map(|name| name.strip_prefix(&folder));
        names.map(str::to_owned).collect::<Vec<String>>()
    };
    let kinds = [
        "function", "fusion", "fusion2", "generic", "iris", "react", "roact", "vide",
    ];
    assert_eq!(in_folder("Kinds"), kinds);
    let wrong = ["exported", "fails", "library", "mounts", "window"];
    assert_eq!(in_folder("Wrong"), wrong);
    assert_eq!(others.len(), kinds.len() + wrong.len());

    // By its module, by any end of its full name, and never by one that is two stories'.
    let found = |name: &str| listing.find(name).map(|story| story.key.as_str());
    let vide = Ok("ReplicatedStorage.Interface.Kinds.vide.story");
    assert_eq!(found("vide"), vide);
    assert_eq!(found("vide.story"), vide);
    assert_eq!(found("Kinds.vide"), vide);
    assert_eq!(found("Shop.window"), Ok(keys[0]));
    assert!(found("window").unwrap_err().contains("several"));
    assert!(found("win").unwrap_err().contains("no story"));
}

/// The first is shown where none is named, and one that is not there is said.
#[test]
fn a_story_is_chosen_to_begin_with() {
    let folder = game("first");
    let mut shown = Shown::new(&folder, Wanted::default());
    shown.until_mounted();
    assert_eq!(shown.stories.chosen().unwrap().name, "window");
    assert_eq!(shown.stories.kind, "React");
    assert_eq!(
        shown.stories.summary.as_deref(),
        Some("What a player may buy")
    );

    let mut shown = Shown::new(&folder, wanted("door"));
    shown.until("looked for", |stories| stories.listing.is_some());
    let trouble = shown.stories.trouble.clone().unwrap();
    assert!(trouble.contains("there is no story `door`"), "{trouble}");
}

#[test]
fn what_cannot_be_shown_says_why() {
    let folder = game("wrong");
    for (story, why) in [
        ("fails", "no story today"),
        ("library", "a story gives a function, or a table"),
        ("exported", "the story is a default export"),
        ("mounts", "it cannot be shown"),
    ] {
        let mut shown = Shown::new(&folder, wanted(story));
        shown.until("wrong", |stories| {
            let mut panes = stories.panes.iter();
            panes.all(|pane| matches!(pane.stands, Stands::Wrong(_)))
        });
        for pane in &shown.stories.panes {
            let Stands::Wrong(said) = &pane.stands else {
                unreachable!();
            };
            assert!(said.contains(why), "{story}: {said}");
        }
        // Once, and not for each size.
        assert_eq!(errors(&shown.stories).len(), 1, "{story}");
    }
}
