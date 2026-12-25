//! A player that cannot join, run hidden: it ends with the fault in words on standard
//! error and a failing exit, waiting for no button, and draws its loading and fault
//! screens to pictures when asked. Skipped where no window or graphics adapter can be
//! had, as on a machine with no graphics card.

use std::net::TcpListener;
use std::process::Command;

use placewright_pack::image::Rgba;
use placewright_testkit::process::{self, pixel};

/// A loopback address where nothing listens.
fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

/// The fault screen has the dark background, the red bar, and the accent of **Retry**.
#[test]
fn a_hidden_join_to_nothing_fails_in_words_and_draws_its_screens() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "loading", "nothing");
    let (loading, fault) = (dir.join("loading.png"), dir.join("fault.png"));
    let mut player = Command::new(env!("CARGO_BIN_EXE_placewright-player"));
    player
        .args(["--join", &closed_port(), "--hidden", "--save"])
        .arg(dir.join("save"))
        .args(["--frames", "1", "--screenshot"])
        .arg(&fault)
        .arg("--loading-screenshot")
        .arg(&loading);
    let Some(output) = process::drawn(&mut player, std::env::var_os) else {
        return;
    };
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    let words = said
        .lines()
        .find(|line| line.starts_with("placewright-player: Cannot reach the game's server."))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(words.contains("try again"), "{words}");
    assert!(words.contains("127.0.0.1"), "{words}");
    // Said once, not again as the run ends.
    assert_eq!(said.matches("Cannot reach").count(), 1, "{said}");

    let (fault, loading) = (process::picture(&fault), process::picture(&loading));
    let near =
        |pixel: [u8; 3], colour: [u8; 3]| pixel.iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 3);
    let has = |picture: &Rgba, colour: [u8; 3]| {
        (0..picture.height).any(|y| (0..picture.width).any(|x| near(pixel(picture, x, y), colour)))
    };
    for picture in [&fault, &loading] {
        let corner = pixel(picture, 5, 5);
        assert!(near(corner, [0x14, 0x17, 0x1c]), "{corner:?}");
        // Words are drawn: light pixels in the middle of each.
        assert!(has(picture, [0xe8, 0xea, 0xee]), "the game's name");
    }
    assert!(has(&fault, [0xd9, 0x53, 0x4f]), "the red bar");
    assert!(has(&fault, [0x4d, 0x74, 0xff]), "Retry's accent");
    // The bar's moving part is off its left end for a moment of each crossing, so it
    // is not looked for.
    assert!(!has(&loading, [0xd9, 0x53, 0x4f]), "no fault while loading");
}
