//! The window: a story chosen, its controls set, and its picture clicked and typed in.

use egui::accesskit::Role;
use egui::{Event, Key, MouseWheelUnit, Vec2};
use placewright_stories::{Backdrop, Kind, Size};

use crate::support::{control, game, keep, text, texts, Screen, Shown};

const PHONE: &str = "Phone, 844 x 390";

fn screen(name: &str) -> Option<Screen> {
    let shown = Shown::of(&game(name), "Shop.window");
    let mut screen = Screen::new(shown, [1400, 860])?;
    screen.settle();
    Some(screen)
}

/// The colour of the window at a place in a picture, from 0 to 1 each way.
fn colour(screen: &mut Screen, picture: &str, at: [f32; 2]) -> [u8; 3] {
    let at = screen.inside(picture, at);
    let [r, g, b, _] = screen.picture().pixel(at.x as u32, at.y as u32);
    [r, g, b]
}

#[test]
fn a_story_is_seen_at_each_size() {
    let Some(mut screen) = screen("seen") else {
        return;
    };
    keep(&screen.picture(), "three-sizes.png");
    let sizes = ["Tablet, 1180 x 820", "Desktop, 1920 x 1080"];
    for picture in [PHONE, sizes[0], sizes[1]] {
        // Half of it is the story, and half what is behind.
        assert_eq!(colour(&mut screen, picture, [0.45, 0.9]), [0, 0, 255]);
        let behind = colour(&mut screen, picture, [0.75, 0.9]);
        assert!(behind.iter().all(|part| *part < 60), "{behind:?}");
    }
    screen.press(Role::Button, "Light");
    screen.settle();
    assert_eq!(screen.shown.stories.backdrop, Backdrop::Light);
    let behind = colour(&mut screen, PHONE, [0.75, 0.9]);
    assert!(behind.iter().all(|part| *part > 200), "{behind:?}");

    // One that is taken away is seen no more.
    screen.shown.stories.set_sizes(vec![Size::of([1920, 1080])]);
    screen.settle();
    assert_eq!(colour(&mut screen, sizes[1], [0.45, 0.9]), [0, 0, 255]);
}

#[test]
fn a_control_is_set_in_the_window() {
    let Some(mut screen) = screen("set") else {
        return;
    };
    screen.press(Role::CheckBox, "Open");
    screen.settle();
    let open = control(&mut screen.shown.stories.controls, "Open");
    assert_eq!(*open, Kind::Flag(false));
    let behind = colour(&mut screen, PHONE, [0.45, 0.9]);
    assert!(behind.iter().all(|part| *part < 60), "{behind:?}");
    keep(&screen.picture(), "closed.png");

    screen.press(Role::TextInput, "Title");
    screen.step(vec![Event::Text("s".to_owned())]);
    screen.settle();
    assert_eq!(texts(&screen.shown.stories, "Title"), ["Shops 0"; 3]);
    screen.press(Role::Button, "Reset all");
    screen.settle();
    assert_eq!(texts(&screen.shown.stories, "Title"), ["Shop 0"; 3]);
}

#[test]
fn another_story_is_chosen_and_the_first_keeps_what_was_set() {
    let Some(mut screen) = screen("chosen") else {
        return;
    };
    *control(&mut screen.shown.stories.controls, "Title") = Kind::Text("Market".to_owned());
    screen.press(Role::Button, "vide");
    screen.settle();
    assert_eq!(texts(&screen.shown.stories, ""), ["first"; 3]);
    let story = screen.shown.stories.listing.as_ref().unwrap();
    let story = story.find("Shop.window").unwrap().clone();
    screen.shown.stories.choose(story, Vec::new());
    screen.settle();
    assert_eq!(texts(&screen.shown.stories, "Title"), ["Market 0"; 3]);
}

/// Each size is a game of its own, which the pointer and the keys are in once it is clicked.
#[test]
fn a_picture_is_clicked_and_typed_in() {
    let Some(mut screen) = screen("clicked") else {
        return;
    };
    let title = |screen: &Screen, at: usize| text(&screen.shown.stories.panes[at], "Title");
    let buy = screen.inside(PHONE, [0.1, 60.0 / 390.0]);
    screen.click(buy);
    screen.click(buy);
    screen.step(Vec::new());
    assert_eq!(title(&screen, 0).as_deref(), Some("Shop 2"));
    assert_eq!(title(&screen, 1).as_deref(), Some("Shop 0"));

    let name = screen.inside(PHONE, [0.35, 60.0 / 390.0]);
    screen.click(name);
    screen.step(vec![Event::Text("hey".to_owned())]);
    screen.key(Key::Backspace);
    screen.step(vec![Event::Paste("llo".to_owned())]);
    screen.step(Vec::new());
    let typed = text(&screen.shown.stories.panes[0], "Name");
    assert_eq!(typed.as_deref(), Some("hello"));
    screen.settle();
    keep(&screen.picture(), "typed.png");

    // Once something else has the keyboard, the story has it no more.
    screen.press(Role::TextInput, "Title");
    screen.step(vec![Event::Text("s".to_owned())]);
    screen.step(Vec::new());
    let typed = text(&screen.shown.stories.panes[0], "Name");
    assert_eq!(typed.as_deref(), Some("hello"));
    assert_eq!(title(&screen, 0).as_deref(), Some("Shops 2"));
}

/// The wheel is the story's that was clicked, and does not move the pictures under the hand.
#[test]
fn the_wheel_goes_to_the_picture_that_was_clicked() {
    let Some(mut screen) = screen("wheel") else {
        return;
    };
    let source = "game:GetService('UserInputService').InputChanged:Connect(function(input)
        if input.UserInputType == Enum.UserInputType.MouseWheel then
            print('wheel', input.Position.Z)
        end
    end)";
    let runtime = screen.shown.stories.panes[0].runtime().unwrap();
    runtime.run_source("listens", source);
    screen.panel.zoom = placewright_stories::panel::Zoom::Times(1.0);
    screen.settle();
    let turn = || Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: Vec2::new(0.0, -1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    let top = |screen: &Screen| screen.place(Role::Canvas, PHONE).min.y;
    let before = top(&screen);
    screen.click(screen.inside(PHONE, [0.5, 0.5]));
    screen.step(vec![turn()]);
    screen.settle();
    assert_eq!(top(&screen), before);
    let said = crate::support::lines(&screen.shown.stories);
    assert_eq!(said, ["wheel -1"]);

    // Not clicked, it is the list's of pictures.
    screen.key(Key::Escape);
    screen.step(vec![turn()]);
    screen.settle();
    assert!(top(&screen) < before);
}
