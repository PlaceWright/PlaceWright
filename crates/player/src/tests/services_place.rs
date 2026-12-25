//! The place in `fixtures/places/16-services`, joined from a German machine, with each
//! of its buttons pressed: what the service behind it answers is on the screen.

use placewright_pack::Side;
use placewright_roles::WordFilter;
use placewright_script::{MouseButton, Outside};

use super::*;
use crate::client::{ContentFeed, FontFeed};

const PLACE: &str = "16-services/Services.rbxlx";
/// How far under the window's top a point of the interface's is.
const INSET: f32 = 58.0;

/// Frames of both sides, with what the client's loaders bring.
fn frames(pair: &mut Pair, count: usize) {
    for _ in 0..count {
        pair.frames(1);
        pair.client.frame(0, 0.0).unwrap();
    }
}

fn read(pair: &Pair, path: &str, property: &str) -> Value {
    let model = pair.client.runtime.model().borrow();
    let whole = format!("Players.Ada.PlayerGui.Services.{path}");
    let id = find(&model, &whole).unwrap_or_else(|| panic!("there is no {path}"));
    model.get(id, property).unwrap()
}

/// Presses a button and gives what the panel says after some frames.
fn press(pair: &mut Pair, name: &str, wait: usize) -> String {
    let path = format!("List.{name}");
    let [at, size] = ["AbsolutePosition", "AbsoluteSize"].map(|property| {
        let Value::Vector2(pair) = read(pair, &path, property) else {
            panic!("{path} has no {property}");
        };
        pair
    });
    let position = [at[0] + size[0] / 2.0, at[1] + size[1] / 2.0 + INSET];
    let runtime = &pair.client.runtime;
    runtime.push_input(InputEvent::MouseMove {
        position,
        delta: [0.0; 2],
    });
    frames(pair, 1);
    for event in [
        InputEvent::MouseButtonDown(MouseButton::Left),
        InputEvent::MouseButtonUp(MouseButton::Left),
    ] {
        pair.client.runtime.push_input(event);
        frames(pair, 1);
    }
    frames(pair, wait);
    match read(pair, "Answer", "Text") {
        Value::String(text) => text.to_string(),
        other => panic!("the panel says {other:?}"),
    }
}

#[test]
fn every_button_of_the_services_place_is_answered() {
    let mut pair = Pair::over(places::load(PLACE), |connection| Box::new(connection));
    let words = std::fs::read_to_string(places::path(PLACE).with_file_name("words.txt")).unwrap();
    pair.server.runtime().set_outside(Outside {
        filter: Some(Box::new(WordFilter::new(&words))),
        ..Outside::default()
    });
    pair.client.set_locale("de-AT");
    let engine = || placewright_assets::built_in("test", Side::Client).unwrap();
    pair.client.set_fonts(FontFeed::new(engine()));
    let content = engine().report_to(pair.client.fetches());
    pair.client.set_content(ContentFeed::new(content));
    pair.join();
    pair.client.runtime.set_viewport_size([1280.0, 720.0]);
    pair.client.start_scripts(Wanted::ALL).unwrap();
    frames(&mut pair, 5);

    for (name, wait, says) in [
        ("Notify", 5, "A card shows"),
        ("Topbar", 2, "TopbarEnabled is false"),
        ("Topbar", 2, "TopbarEnabled is true"),
        ("Reset", 2, "tells this script"),
        ("Language", 5, "Player.LocaleId de-de\nSystemLocaleId de-at\nCountry AT\nDu hast 12.345,50 Münzen.\nEine Mitteilung senden"),
        ("Filter", 10, "Shown: a #### word and a kind one"),
        ("Measure", 5, "Source Sans Pro has 16 faces."),
        ("Json", 2, "Sword has power 7.\na%20b%26c"),
        // A server in a test has no way to the web, and says so.
        ("Web", 10, "It failed"),
        ("Preload", 5, "assets are here, and 0 are on their way"),
        ("Debris", 2, "Ten balls"),
        ("Bound", 90, "Called "),
        ("Bound", 2, "called no more"),
        ("Data", 20, "You pressed this 1 times"),
        ("Data", 20, "You pressed this 2 times"),
        ("Memory", 20, "1. user 42: "),
        ("Message", 40, "A server heard: hello from Ada L"),
    ] {
        let said = press(&mut pair, name, wait);
        assert!(said.contains(says), "{name}: {said}");
    }
    assert!(pair.client.runtime.can_reset());
    pair.client.runtime.reset_character();
    frames(&mut pair, 2);
    let Value::String(said) = read(&pair, "Answer", "Text") else {
        panic!("the panel has no text");
    };
    assert!(said.starts_with("Reset was pressed"), "{said}");
}
