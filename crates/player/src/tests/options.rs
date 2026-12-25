//! The command line.

use placewright_render::{Level, Quality};

use crate::startup::options::parse;

/// `--timings` asks for the load's timeline.
#[test]
fn timings_are_asked_for_with_a_flag() {
    let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    assert!(parse(&args(&["place.rbxlx", "--timings"])).unwrap().timings);
    assert!(!parse(&args(&["place.rbxlx"])).unwrap().timings);
}

/// `--quality` fixes a level or has it picked. Without it a window's is picked, and a
/// hidden run draws all there is, so its pictures are the same on any machine.
#[test]
fn the_quality_is_automatic_unless_fixed_or_hidden() {
    let quality = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| options.quality)
    };
    let place = "place.rbxlx";
    assert_eq!(quality(&[place]), Ok(Quality::Automatic));
    let all = Ok(Quality::Fixed(Level::HIGHEST));
    assert_eq!(quality(&[place, "--hidden"]), all);
    let auto = quality(&[place, "--hidden", "--quality", "auto"]);
    assert_eq!(auto, Ok(Quality::Automatic));
    let three = Quality::Fixed(Level::new(3).unwrap());
    assert_eq!(quality(&[place, "--quality", "3"]), Ok(three));
    assert!(quality(&[place, "--quality", "11"]).is_err());
    assert!(quality(&[place, "--quality"]).is_err());
}

/// `--locale` says the player's language. A hidden run without it is in English, so its
/// pictures are the same on any machine.
#[test]
fn the_locale_is_the_systems_unless_given_or_hidden() {
    let locale = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| options.locale)
    };
    let place = "place.rbxlx";
    assert_eq!(locale(&[place, "--hidden"]).as_deref(), Ok("en-us"));
    let given = locale(&[place, "--hidden", "--locale", "de-at"]);
    assert_eq!(given.as_deref(), Ok("de-at"));
    assert_eq!(locale(&[place]), Ok(crate::machine::locale::system()));
    assert!(locale(&[place, "--locale"]).is_err());
}

/// `--scale` shows the interface as a display set to that scale does.
#[test]
fn the_displays_scale_can_be_given() {
    let scale = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        parse(&args).map(|options| options.scale)
    };
    let place = "place.rbxlx";
    assert_eq!(scale(&[place]), Ok(None));
    assert_eq!(scale(&[place, "--scale", "1.75"]), Ok(Some(1.75)));
    for wrong in ["0", "9", "large", "NaN"] {
        assert!(scale(&[place, "--scale", wrong]).is_err(), "{wrong}");
    }
}
