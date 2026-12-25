//! The place in `fixtures/places/16-services`, joined from a German machine, with each
//! of its buttons pressed: what the service behind it answers is on the screen.

use placewright_pack::Side;
use placewright_roles::WordFilter;
use placewright_script::Outside;

use super::*;
use crate::client::{ContentFeed, FontFeed};

const PLACE: &str = "16-services/Services.rbxlx";
const SCREEN: &str = "Players.Ada.PlayerGui.Services";

fn read(pair: &Pair, path: &str, property: &str) -> Value {
    let model = pair.client.runtime.model().borrow();
    let whole = format!("{SCREEN}.{path}");
    let id = find(&model, &whole).unwrap_or_else(|| panic!("there is no {path}"));
    model.get(id, property).unwrap()
}

/// The most frames an answer is waited for: what a loader brings comes in its own time.
const PATIENCE: usize = 300;

/// Presses a button and gives what the panel says once that holds `says`, or in the end.
fn press(pair: &mut Pair, name: &str, says: &str) -> String {
    pair.click(&format!("{SCREEN}.List.{name}"));
    let mut said = String::new();
    for _ in 0..PATIENCE {
        pair.fed_frames(1);
        let Value::String(text) = read(pair, "Answer", "Text") else {
            panic!("the panel has no text");
        };
        said = text.to_string();
        if said.contains(says) {
            break;
        }
    }
    said
}

#[test]
fn every_button_of_the_services_place_is_answered() {
    let mut pair = Pair::on(places::load(PLACE));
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
    pair.fed_frames(5);

    for (name, says) in [
        ("Notify", "A card shows"),
        ("Topbar", "TopbarEnabled is false"),
        ("Topbar", "TopbarEnabled is true"),
        ("Reset", "tells this script"),
        ("Language", "Player.LocaleId de-de\nSystemLocaleId de-at\nCountry AT\nDu hast 12.345,50 Münzen.\nEine Mitteilung senden"),
        ("Filter", "Shown: a #### word and a kind one"),
        ("Measure", "Source Sans Pro has 16 faces."),
        ("Json", "Sword has power 7.\na%20b%26c"),
        // A server in a test has no way to the web, and says so.
        ("Web", "It failed"),
        ("Preload", "assets are here, and 0 are on their way"),
        ("Debris", "Ten balls"),
        ("Bound", "Called "),
        ("Bound", "called no more"),
        ("Data", "You pressed this 1 times"),
        ("Data", "You pressed this 2 times"),
        ("Memory", "1. user 42: "),
        ("Message", "A server heard: hello from Ada L"),
    ] {
        let said = press(&mut pair, name, says);
        assert!(said.contains(says), "{name}: {said}");
    }
    assert!(pair.client.runtime.can_reset());
    pair.client.runtime.reset_character();
    pair.fed_frames(2);
    let Value::String(said) = read(&pair, "Answer", "Text") else {
        panic!("the panel has no text");
    };
    assert!(said.starts_with("Reset was pressed"), "{said}");
}
