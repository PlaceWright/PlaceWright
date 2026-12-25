//! Small videos made with FFmpeg: half a second each of red, green and blue at ten
//! pictures a second with a tone over them, and one of each kind that is turned away.

use std::sync::Arc;

use placewright_video::{check, Film, Picture, Projector};

const COLOURS: &[u8] = include_bytes!("clips/colours.webm");

fn colours() -> Arc<Film> {
    Arc::new(Film::open(COLOURS.to_vec()).unwrap())
}

/// The colour in the middle of a picture, each part of it to the nearest quarter.
fn middle(picture: &Picture) -> [u32; 3] {
    let [width, height] = picture.size.map(|side| side as usize);
    let at = (height / 2 * width + width / 2) * 4;
    assert_eq!(picture.rgba.len(), width * height * 4);
    assert_eq!(picture.rgba[at + 3], 255);
    [0, 1, 2].map(|part| (u32::from(picture.rgba[at + part]) + 32) / 64)
}

const RED: [u32; 3] = [4, 0, 0];
const GREEN: [u32; 3] = [0, 4, 0];
const BLUE: [u32; 3] = [0, 0, 4];

#[test]
fn a_video_knows_its_size_and_length() {
    let film = colours();
    assert_eq!(film.size(), [64, 48]);
    assert!((film.length() - 1.5).abs() < 0.06, "{}", film.length());
    check(COLOURS.to_vec()).unwrap();
}

#[test]
fn a_projector_gives_the_picture_of_each_moment_once() {
    let mut projector = Projector::new(colours());
    assert_eq!(middle(&projector.turn_to(0.0, 99).unwrap()), RED);
    assert!(!projector.is_due(0.05));
    assert_eq!(projector.turn_to(0.05, 99), None);
    assert!(projector.is_due(0.7));
    assert_eq!(middle(&projector.turn_to(0.7, 99).unwrap()), GREEN);
    assert_eq!(middle(&projector.turn_to(1.2, 99).unwrap()), BLUE);
    // Back, which starts again from the last picture that needs none before it.
    assert_eq!(middle(&projector.turn_to(0.7, 99).unwrap()), GREEN);
    // Past the end the last stays.
    assert_eq!(middle(&projector.turn_to(99.0, 99).unwrap()), BLUE);
    assert_eq!(projector.turn_to(100.0, 99), None);
}

#[test]
fn a_projector_far_behind_catches_up_over_several_calls() {
    let mut projector = Projector::new(colours());
    let seen: Vec<_> = std::iter::from_fn(|| projector.turn_to(0.4, 2))
        .map(|picture| middle(&picture))
        .collect();
    assert_eq!(seen, [RED, RED, RED]);
    // A new shot needs none before it, so what was not seen before it is passed over.
    assert_eq!(middle(&projector.turn_to(1.0, 1).unwrap()), BLUE);
}

#[test]
fn the_sound_is_read_a_stretch_at_a_time() {
    let mut sound = colours().soundtrack().unwrap().unwrap();
    let clip = loop {
        if let Some(clip) = sound.step().unwrap() {
            break clip;
        }
    };
    assert_eq!((clip.rate, clip.channels), (22_050, 1));
    assert!((clip.seconds() - 1.5).abs() < 0.1, "{}", clip.seconds());
    let loudest = clip
        .samples
        .iter()
        .fold(0.0_f32, |most, s| most.max(s.abs()));
    assert!(loudest > 0.05 && loudest < 0.5, "{loudest}");
    assert!(sound.step().is_err());
}

#[test]
fn other_codecs_are_turned_away_with_what_to_do() {
    let why = |bytes: &[u8]| Film::open(bytes.to_vec()).unwrap_err();
    let mp4 = why(include_bytes!("clips/h264.mp4"));
    assert!(mp4.contains("MP4") && mp4.contains("ffmpeg"), "{mp4}");
    let vp9 = why(include_bytes!("clips/vp9.webm"));
    assert!(vp9.contains("VP9") && vp9.contains("ffmpeg"), "{vp9}");
    assert!(!why(b"nothing of the kind").is_empty());
}

fn find(bytes: &[u8]) -> usize {
    let mut windows = COLOURS.windows(bytes.len());
    windows.position(|window| window == bytes).unwrap()
}

/// Whatever is wrong with a file, it is an error or a poorer video, and never a panic.
/// The tables the sound is packed by are left as they are: `lewton` makes room for
/// whatever size they give, and a pack's files are checked against their hashes.
#[test]
fn damaged_files_do_no_harm() {
    let tables = find(b"\x05vorbis")..find(&[0x1F, 0x43, 0xB6, 0x75]);
    for end in (0..COLOURS.len()).step_by(37) {
        let _ = check(COLOURS[..end].to_vec());
    }
    let places = (0..COLOURS.len()).step_by(11);
    for at in places.filter(|at| !tables.contains(at)) {
        for change in [0xFF, 0x80, 0x01] {
            let mut bytes = COLOURS.to_vec();
            bytes[at] ^= change;
            if check(bytes.clone()).is_ok() {
                let film = Arc::new(Film::open(bytes).unwrap());
                let mut projector = Projector::new(film);
                for moment in 0..15 {
                    projector.turn_to(f64::from(moment) / 10.0, 99);
                }
            }
        }
    }
}
