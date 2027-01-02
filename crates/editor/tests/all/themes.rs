//! The themes: the computer's setting followed while the editor is open, and a person's own.

use std::fs;
use std::path::Path;

use egui::{Color32, Theme as System};
use placewright_editor::theme::{Theme, Use};
use placewright_editor::{settings, Editor};
use placewright_testkit::places;

use crate::support::{folder, keep, Screen};

fn screen(folder: &Path) -> Option<Screen> {
    let mut screen = Screen::new(Editor::new(Some(folder.to_owned())), [1400, 860], 1.0)?;
    screen.open(&places::path(places::BASEPLATE));
    Some(screen)
}

/// The colour of the properties' panel, which are none.
fn panel(screen: &mut Screen) -> Color32 {
    let picture = screen.picture();
    let [r, g, b, a] = picture.pixel(1300, 700);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

fn write(folder: &Path, name: &str, text: &str) {
    let themes = folder.join("themes");
    fs::create_dir_all(&themes).unwrap();
    fs::write(themes.join(name), text).unwrap();
}

/// Long enough for the folder to be looked at again.
fn wait(screen: &mut Screen) {
    for _ in 0..40 {
        screen.step(Vec::new());
    }
}

/// What went wrong with the themes, a line each.
fn said_of_themes(screen: &Screen) -> String {
    let said = screen.troubles().into_iter();
    let of_themes = said.filter(|line| line.starts_with("theme "));
    of_themes.collect::<Vec<_>>().join("\n")
}

#[test]
fn the_computer_going_from_light_to_dark_is_followed_while_the_editor_is_open() {
    let Some(mut screen) = screen(&folder("follows")) else {
        return;
    };
    screen.theme = System::Light;
    screen.rest();
    assert_eq!(screen.editor.state.theme(), Theme::light());
    assert_eq!(panel(&mut screen), Theme::light().get(Use::Panel));
    keep(&screen.picture(), "baseplate-light.png");

    screen.theme = System::Dark;
    screen.rest();
    assert_eq!(screen.editor.state.theme(), Theme::dark());
    assert_eq!(panel(&mut screen), Theme::dark().get(Use::Panel));
    let text = screen.canvas.ctx.global_style().visuals.text_color();
    assert_eq!(text, Theme::dark().get(Use::Text));

    // One chosen by name stays, whatever the computer is set to.
    screen.editor.state.preferences.theme = Some("Light".to_owned());
    screen.rest();
    assert_eq!(panel(&mut screen), Theme::light().get(Use::Panel));
}

#[test]
fn a_theme_of_one_changed_colour_is_used_and_followed_as_it_is_edited() {
    let folder = folder("one-colour");
    let mine = |panel: &str| {
        format!("name = \"Mine\"\nbase = \"dark\"\n\n[colours]\npanel = \"{panel}\"\n")
    };
    write(&folder, "mine.toml", &mine("#102030"));
    let Some(mut screen) = screen(&folder) else {
        return;
    };
    screen.editor.state.preferences.theme = Some("Mine".to_owned());
    wait(&mut screen);
    assert_eq!(panel(&mut screen), Color32::from_rgb(0x10, 0x20, 0x30));
    let theme = screen.editor.state.theme().clone();
    for of in Use::ALL.iter().filter(|of| **of != Use::Panel) {
        assert_eq!(theme.get(*of), Theme::dark().get(*of), "{}", of.name());
    }
    assert!(!said_of_themes(&screen).contains("mine.toml"));

    // Saved with another colour while the editor is open.
    write(&folder, "mine.toml", &mine("#3a1020 "));
    wait(&mut screen);
    let said = said_of_themes(&screen);
    assert!(
        said.contains("mine.toml") && said.contains("line 5"),
        "{said}"
    );
    assert_eq!(
        panel(&mut screen),
        Color32::from_rgb(0x10, 0x20, 0x30),
        "kept"
    );
    write(&folder, "mine.toml", &mine("#3a1020"));
    wait(&mut screen);
    assert_eq!(panel(&mut screen), Color32::from_rgb(0x3a, 0x10, 0x20));

    // Words that can hardly be read are warned of, and shown as they are asked for.
    let faint = format!("{}text = \"#4a2030\"\n", mine("#3a1020"));
    write(&folder, "mine.toml", &faint);
    wait(&mut screen);
    let said = said_of_themes(&screen);
    assert!(said.contains("`text` is hard to read on"), "{said}");

    // Taken away, it is the computer's again.
    fs::remove_file(folder.join("themes/mine.toml")).unwrap();
    wait(&mut screen);
    assert_eq!(panel(&mut screen), Theme::dark().get(Use::Panel));
}

#[test]
fn preferences_are_there_the_next_time() {
    let folder = folder("preferences");
    let mut editor = Editor::new(Some(folder.clone()));
    editor.state.preferences.camera_speed = 75.0;
    editor.state.preferences.theme = Some("Light".to_owned());
    editor.tick(10.0);
    let again = Editor::new(Some(folder.clone()));
    assert_eq!(again.preferences(), editor.preferences());
    drop(again);

    // A file the person broke is said to be, and is not written over.
    let file = folder.join("preferences.toml");
    fs::write(&file, "theme = \"Light\"\ncamera-speed = fast\n").unwrap();
    let mut editor = Editor::new(Some(folder));
    let said = editor.state.output.lines()[0].words.clone();
    assert!(said.contains("line 2"), "{said}");
    assert_eq!(*editor.preferences(), settings::Preferences::default());
    editor.state.preferences.camera_speed = 50.0;
    editor.tick(10.0);
    assert!(fs::read_to_string(&file).unwrap().contains("fast"));
}
