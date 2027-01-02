//! Every kind of story is mounted, told of a control, and taken away.

use placewright_stories::{Kind, Size, Wanted};

use crate::support::{control, errors, game, lines, text, texts, wanted, Shown};

fn of_kind(folder: &std::path::Path, story: &str) -> Shown {
    let wanted = Wanted {
        sizes: vec![Size::of([400, 300])],
        ..wanted(story)
    };
    let mut shown = Shown::new(folder, wanted);
    shown.until_mounted();
    shown
}

#[test]
fn every_kind_is_shown_and_changed_and_ended() {
    let folder = game("kinds");
    for (story, kind, over) in [
        ("react", "React", "unmounted"),
        ("roact", "Roact", "unmounted"),
        ("fusion", "Fusion", "cleaned up"),
        ("fusion2", "Fusion", ""),
        ("vide", "Vide", "root destroyed"),
        ("iris", "Iris", "shut down"),
        ("generic", "generic", "generic is over"),
    ] {
        let mut shown = of_kind(&folder, story);
        assert_eq!(shown.stories.kind, kind);
        assert_eq!(texts(&shown.stories, ""), ["first"], "{story}");

        *control(&mut shown.stories.controls, "Text") = Kind::Text("second".to_owned());
        shown.rest();
        assert_eq!(texts(&shown.stories, ""), ["second"], "{story}");
        assert!(errors(&shown.stories).is_empty(), "{story}");

        // What it writes as it ends is heard though its runtime goes with it.
        shown.stories.set_sizes(Vec::new());
        let over: Vec<&str> = [over].into_iter().filter(|over| !over.is_empty()).collect();
        assert_eq!(lines(&shown.stories), over, "{story}");
    }
}

/// A function is given no controls, and the screen is the size that was asked for.
#[test]
fn a_function_is_a_story() {
    let folder = game("function");
    let mut shown = of_kind(&folder, "function");
    assert_eq!(shown.stories.kind, "function");
    assert!(shown.stories.controls.is_empty());
    assert_eq!(
        text(&shown.stories.panes[0], ""),
        Some("400, 300".to_owned())
    );
    shown.stories.set_sizes(Vec::new());
    assert_eq!(lines(&shown.stories), ["function is over"]);
}
