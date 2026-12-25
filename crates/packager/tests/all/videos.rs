//! Videos the engine does not play, converted by the developer's own `ffmpeg`. A machine
//! may have none, as those that check this code do: what needs a real one says that it
//! was left out.

use crate::common;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{bake, load};
use placewright_pack::Side;
use placewright_packager::assets::{self, Asset, Seen, Status};
use placewright_packager::{inspect, project, videos, Project};

const MP4: &[u8] = include_bytes!("../../../video/tests/clips/h264.mp4");
const VP9: &[u8] = include_bytes!("../../../video/tests/clips/vp9.webm");
const PLAYS: &[u8] = include_bytes!("../../../video/tests/clips/colours.webm");

/// A project whose place plays video 60, with these files and a line of `[assets]`.
fn project_with(name: &str, files: &[(&str, &[u8])], assets: &str) -> Project {
    let folder = common::folder("videos", name);
    let place = "<roblox version=\"4\"><Item class=\"Workspace\" referent=\"W\"><Properties>\
         <string name=\"Name\">Workspace</string></Properties><Item class=\"VideoFrame\" \
         referent=\"V\"><Properties><Content name=\"Video\"><url>rbxassetid://60</url></Content>\
         </Properties></Item></Item></roblox>";
    std::fs::write(folder.join("Test.rbxlx"), place).unwrap();
    std::fs::create_dir_all(folder.join("assets")).unwrap();
    for (name, bytes) in files {
        std::fs::write(folder.join("assets").join(name), bytes).unwrap();
    }
    let text = format!(
        "[game]\nname = \"Test\"\n\n[[places]]\nid = 1\nfile = \"Test.rbxlx\"\n\n[assets]\n{assets}\n"
    );
    let file = folder.join(project::FILE_NAME);
    std::fs::write(&file, text).unwrap();
    project::read(&file).unwrap()
}

fn look(project: &Project) -> Asset {
    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    let looked = assets::of_project(project, &[report], &mut Seen::default());
    let id = |asset: &Asset| asset.id() == Some(60);
    looked.unwrap().0.into_iter().find(id).unwrap()
}

/// This machine's `ffmpeg`, if it has one with what is needed.
fn installed(project: &Project) -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    let found = videos::find(project, path.as_deref()).ok()?;
    let able = look(project).packed().unwrap().is_ok();
    able.then_some(found)
}

fn kept(project: &Project) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(project.out_folder().join(videos::FOLDER)) else {
        return Vec::new();
    };
    read.map(|item| item.unwrap().path()).collect()
}

#[test]
fn the_command_asks_for_vp8_and_vorbis_in_a_webm() {
    let words = videos::arguments(OsStr::new("a b.mp4"), OsStr::new("c.webm"));
    let words: Vec<&str> = words.iter().map(|word| word.to_str().unwrap()).collect();
    let after = |flag: &str| words[words.iter().position(|word| *word == flag).unwrap() + 1];
    assert_eq!(after("-i"), "a b.mp4");
    assert_eq!(after("-c:v"), "libvpx");
    assert_eq!(after("-c:a"), "libvorbis");
    assert_eq!(after("-f"), "webm");
    assert!(words.contains(&"-nostdin"), "it never waits to be answered");
    assert_eq!(*words.last().unwrap(), "c.webm");

    let by_hand = videos::by_hand(Path::new("assets/60.mp4"));
    let codecs = "-c:v libvpx -b:v 2M -c:a libvorbis";
    assert_eq!(
        by_hand,
        format!("ffmpeg -i \"60.mp4\" {codecs} \"60.webm\"")
    );
    let by_hand = videos::by_hand(Path::new("assets/60.webm"));
    assert!(
        by_hand.ends_with("\"60-vp8.webm\""),
        "not over itself: {by_hand}"
    );
}

#[test]
fn ffmpeg_is_found_on_the_path_or_where_the_project_says() {
    let project = project_with("find", &[], "");
    let tools = project.folder().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let program = tools.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
    let path = std::env::join_paths([project.folder(), &tools]).unwrap();
    let why = videos::find(&project, Some(&path)).unwrap_err();
    assert!(why.contains("PATH"), "{why}");
    assert!(videos::find(&project, None).is_err());
    std::fs::write(&program, "").unwrap();
    assert_eq!(videos::find(&project, Some(&path)).unwrap(), program);

    let given = project_with("given", &[], "ffmpeg = \"my/own\"");
    let why = videos::find(&given, Some(&path)).unwrap_err();
    assert!(
        why.contains("assets.ffmpeg"),
        "the path given counts: {why}"
    );
    std::fs::create_dir_all(given.folder().join("my")).unwrap();
    std::fs::write(given.folder().join("my/own"), "").unwrap();
    let found = videos::find(&given, None).unwrap();
    assert_eq!(found, given.folder().join("my/own"));
}

/// The check and the build both say it, and the game is built without the video.
#[test]
fn without_ffmpeg_it_says_where_to_get_it_and_what_to_run() {
    for (name, bytes, why) in [
        ("60.mp4", MP4, "MP4 or MOV"),
        ("60.webm", VP9, "decodes VP8 alone"),
        (
            "60.avi",
            b"RIFF\x10\0\0\0AVI LIST",
            "does not play its type",
        ),
    ] {
        let project = project_with("absent", &[(name, bytes)], "ffmpeg = \"none\"");
        let said = look(&project).to_string();
        let built = bake(&project);
        assert!(built.client.index.resolve("rbxassetid://60").is_none());
        let report = assets::report(&built.assets).join("\n");
        for said in [said, report] {
            for part in [
                why,
                "is not there",
                videos::SITE,
                "ffmpeg -i \"60.",
                "-c:v libvpx",
            ] {
                assert!(said.contains(part), "{name}: no {part} in {said}");
            }
        }
        assert!(kept(&project).is_empty());
    }
}

#[test]
fn a_program_that_is_no_ffmpeg_is_said_to_fail() {
    let project = project_with("not-one", &[("60.mp4", MP4)], "ffmpeg = \"other\"");
    std::fs::write(project.folder().join("other"), "nothing that runs").unwrap();
    let why = look(&project).packed().unwrap().unwrap_err();
    assert!(
        why.contains("cannot run") || why.contains("failed"),
        "{why}"
    );
    assert!(why.contains(videos::SITE), "{why}");
}

#[test]
fn a_result_kept_from_before_is_used_with_no_ffmpeg() {
    let project = project_with("kept", &[("60.mp4", MP4)], "ffmpeg = \"none\"");
    let mut files = assets::Files::read(&project.assets_folder(), &mut Seen::default()).unwrap();
    assert_eq!(files.unconverted(), 1);
    let conversion = files.by_id[&60][0].conversion.clone().unwrap();
    let at = conversion.kept_at(&project);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, PLAYS).unwrap();
    assert!(look(&project).to_string().contains("converted to WebM"));
    let built = bake(&project);
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://60"), PLAYS);

    // Another file under the same name is another video.
    std::fs::write(
        project.assets_folder().join("60.mp4"),
        [MP4, b"more"].concat(),
    )
    .unwrap();
    assert!(look(&project).packed().unwrap().is_err());
}

#[test]
fn a_real_ffmpeg_converts_each_type_once() {
    for (name, bytes) in [("60.mp4", MP4), ("60.webm", VP9)] {
        let project = project_with("real", &[(name, bytes)], "");
        if installed(&project).is_none() {
            eprintln!("left out: this machine has no ffmpeg with libvpx and libvorbis");
            return;
        }
        let said = look(&project).to_string();
        assert!(said.contains("a build converts it"), "{said}");
        assert!(kept(&project).is_empty(), "looking converts nothing");
        let built = bake(&project);
        let video = load(&built.client, Side::Client, "rbxassetid://60");
        placewright_video::check(video.clone()).unwrap();
        let theirs = std::fs::read(project.assets_folder().join(name)).unwrap();
        assert!(theirs == bytes, "the developer's file is as it was");

        let [one] = kept(&project).try_into().unwrap();
        let time = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
        let first = time(&one);
        let again = bake(&project);
        assert_eq!(time(&one), first, "it is not converted again");
        assert_eq!(built.game.index.build, again.game.index.build);
        std::fs::remove_file(&one).unwrap();
        bake(&project);
        assert_eq!(
            std::fs::read(&one).unwrap(),
            video,
            "the same file, the same bytes"
        );
    }
}

/// The clip kept here has no sound, so one that has is made first.
#[test]
fn the_sound_of_a_video_is_converted_too() {
    let project = project_with("sound", &[("60.mp4", MP4)], "");
    let Some(ffmpeg) = installed(&project) else {
        eprintln!("left out: this machine has no ffmpeg with libvpx and libvorbis");
        return;
    };
    let file = project.assets_folder().join("60.mp4");
    let made = std::process::Command::new(ffmpeg)
        .args(["-nostdin", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc=size=64x48:rate=10:duration=1"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=1"])
        .args(["-c:v", "mpeg4", "-c:a", "aac"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(made.success());
    let built = bake(&project);
    let video = load(&built.client, Side::Client, "rbxassetid://60");
    let film = Arc::new(placewright_video::Film::open(video).unwrap());
    assert_eq!(film.size(), [64, 48]);
    assert!((film.length() - 1.0).abs() < 0.2, "{}", film.length());
    let mut sound = film.soundtrack().unwrap().expect("it has its sound");
    let clip = loop {
        if let Some(clip) = sound.step().unwrap() {
            break clip;
        }
    };
    assert!((clip.seconds() - 1.0).abs() < 0.2, "{}", clip.seconds());
}

#[test]
fn a_damaged_video_says_what_ffmpeg_said() {
    let project = project_with("damaged", &[("60.mp4", &MP4[..200])], "");
    if installed(&project).is_none() {
        eprintln!("left out: this machine has no ffmpeg with libvpx and libvorbis");
        return;
    }
    let built = bake(&project);
    let asset = built.assets.iter().find(|asset| asset.id() == Some(60));
    let Status::Supplied(file) = &asset.unwrap().status else {
        panic!("its file is there");
    };
    let why = file.packed.clone().unwrap_err();
    assert!(why.contains("ffmpeg failed"), "{why}");
    assert!(kept(&project).is_empty(), "nothing half made is left");
}
