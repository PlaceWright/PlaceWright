//! A player that cannot join, run hidden: it ends with the fault in words on standard
//! error and a failing exit, waiting for no button, and draws its loading and fault
//! screens to pictures when asked. Skipped where no window or graphics adapter can be
//! had, as on a machine with no graphics card.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("loading")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A loopback address where nothing listens.
fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

/// Joins `coordinator` hidden, with the save folder and any more arguments in `dir`.
fn join(dir: &Path, coordinator: &str, more: &[&str]) -> Option<Output> {
    let output = Command::new(env!("CARGO_BIN_EXE_placewright-player"))
        .args(["--join", coordinator, "--hidden", "--save"])
        .arg(dir.join("save"))
        .args(more)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    if said.contains("no graphics adapter")
        || said.contains("cannot open a window")
        || said.contains("cannot start")
        || said.contains("cannot draw to the window")
    {
        println!("SKIPPED: no window or graphics adapter here: {said}");
        return None;
    }
    Some(output)
}

#[test]
fn a_hidden_join_to_nothing_fails_in_words_at_once() {
    let dir = folder("words");
    let Some(output) = join(&dir, &closed_port(), &[]) else {
        return;
    };
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    let fault = said
        .lines()
        .find(|line| line.starts_with("placewright-player: Cannot reach the game's server."))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(fault.contains("try again"), "{fault}");
    assert!(fault.contains("127.0.0.1"), "{fault}");
    // Said once, not again as the run ends.
    assert_eq!(said.matches("Cannot reach").count(), 1, "{said}");
}

/// The fault screen: the dark background, the red bar, and the accent of **Retry**.
#[test]
fn a_hidden_join_to_nothing_draws_its_loading_and_fault_screens() {
    let dir = folder("pictures");
    let (loading, fault) = (dir.join("loading.png"), dir.join("fault.png"));
    let Some(output) = join(
        &dir,
        &closed_port(),
        &[
            "--frames",
            "1",
            "--screenshot",
            fault.to_str().unwrap(),
            "--loading-screenshot",
            loading.to_str().unwrap(),
        ],
    ) else {
        return;
    };
    assert!(
        !output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let fault = read(&fault);
    let loading = read(&loading);
    let background = [0x14, 0x17, 0x1c];
    let near =
        |pixel: [u8; 3], colour: [u8; 3]| pixel.iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 3);
    for picture in [&fault, &loading] {
        assert!(
            near(picture.pixel(5, 5), background),
            "{:?}",
            picture.pixel(5, 5)
        );
    }
    let has = |picture: &Picture, colour: [u8; 3]| {
        (0..picture.height).any(|y| (0..picture.width).any(|x| near(picture.pixel(x, y), colour)))
    };
    assert!(has(&fault, [0xd9, 0x53, 0x4f]), "the red bar");
    assert!(has(&fault, [0x4d, 0x74, 0xff]), "Retry's accent");
    // The bar's moving part is off its left end for a moment of each crossing, so it
    // is not looked for.
    assert!(!has(&loading, [0xd9, 0x53, 0x4f]), "no fault while loading");
    // Words are drawn: light pixels in the middle of each.
    for picture in [&fault, &loading] {
        assert!(has(picture, [0xe8, 0xea, 0xee]), "the game's name");
    }
}

struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Picture {
    fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * self.width + x) * 4) as usize;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2]]
    }
}

fn read(path: &Path) -> Picture {
    let file =
        std::fs::File::open(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    Picture {
        width: info.width,
        height: info.height,
        rgba,
    }
}
