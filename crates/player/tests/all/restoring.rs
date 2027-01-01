//! A graphics device lost while the game goes on, run hidden: the picture after it is the one
//! before it, and a device lost again and again ends the run in words. A device is lost here
//! by the player's own letting go of it, or by the panic `wgpu` answers some losses with: no
//! driver is reset. Skipped where no window or graphics adapter can be had.

use std::path::Path;
use std::process::{Command, Output};

use placewright_testkit::places;
use placewright_testkit::process::{self, apart, pixel};

/// Plays the place of assets, 640 by 360, with what `input` records.
fn play(dir: &Path, input: &str) -> Option<Output> {
    let (script, recorded) = (dir.join("still.luau"), dir.join("input.txt"));
    std::fs::write(&script, places::STILL).unwrap();
    std::fs::write(&recorded, input).unwrap();
    let mut player = Command::new(env!("CARGO_BIN_EXE_placewright-player"));
    player
        .arg(places::path(places::ASSETS))
        .args(["--hidden", "--quality", "5", "--size", "640x360"])
        .arg("--script")
        .arg(&script)
        .arg("--save")
        .arg(dir.join("save"))
        .arg("--input")
        .arg(&recorded);
    process::drawn(&mut player, std::env::var_os)
}

#[test]
fn a_game_goes_on_with_the_same_picture_after_its_device_was_lost() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "restoring", "same");
    let shot = |name: &str| dir.join(name).display().to_string();
    let input = format!(
        "5.0 screenshot {}\n5.1 lose\n5.12 screenshot {}\n10.0 screenshot {}\n\
         10.1 lose panic\n15.0 screenshot {}\n15.1 close\n",
        shot("before.png"),
        // It waits for a device to be there, as the others do on a slow machine.
        shot("soon.png"),
        shot("after.png"),
        shot("again.png")
    );
    let Some(output) = play(&dir, &input) else {
        return;
    };
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}\n{errors}");
    let count = |words: &str| errors.matches(words).count();
    assert_eq!(
        count("the drawing stopped and is made again"),
        2,
        "{errors}"
    );
    assert_eq!(count("the drawing was made again in"), 2, "{errors}");
    assert_eq!(count("drawing with"), 3, "{errors}");
    // Its scripts ran on, and nobody was let in twice.
    let steps = said
        .lines()
        .filter(|line| line.starts_with("steps"))
        .count();
    assert!(steps > 15, "{said}");

    assert!(dir.join("soon.png").exists(), "{errors}");
    let picture = |name: &str| process::picture(&dir.join(name));
    let before = picture("before.png");
    // What the script drew is there to be lost.
    assert_eq!(pixel(&before, 592, 312), [0, 255, 0]);
    assert_eq!(pixel(&before, 564, 284), [255, 0, 255]);
    let most = (before.width * before.height) as usize / 500;
    for name in ["after.png", "again.png"] {
        let apart = apart(&before, &picture(name));
        assert!(apart <= most, "{name}: {apart} pixels of {}", dir.display());
    }
}

#[test]
fn a_device_lost_again_and_again_ends_the_run() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "restoring", "again");
    // The picture has the game wait for its drawing, which on a slow machine may be far
    // behind; and each device is lost before there is anything to draw with it.
    let picture = dir.join("before.png").display().to_string();
    let input = format!("3.0 screenshot {picture}\n3.0 lose again\n600.0 close\n");
    let Some(output) = play(&dir, &input) else {
        return;
    };
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{errors}");
    let count = |words: &str| errors.matches(words).count();
    assert_eq!(
        count("the drawing stopped and is made again"),
        3,
        "{errors}"
    );
    assert!(errors.contains("Nothing more can be drawn"), "{errors}");
    assert!(errors.contains("again and again"), "{errors}");
}
