//! The client's sounds, heard through a recording: the default death sound plays
//! once for each death of the client's own character.

use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_sound::{Heard, Recording, Settings, DEATH, DEATH_WAV};

use super::*;
use crate::client::Sounds;

/// The client's sounds from a pack that holds the death sound alone, heard by
/// `recording`.
fn sounds(recording: &Recording) -> Sounds {
    let mut pack = PackBuilder::new();
    pack.add(DEATH, Kind::Sound, DEATH_WAV.to_vec());
    let pack = pack
        .build(placewright_roles::BUILD_ID, Sides::CLIENT)
        .unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("sounds", pack.folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("sounds".to_owned()));
    Sounds::new(loader, Box::new(recording.clone()))
}

fn kill(pair: &Pair) {
    pair.server
        .run_source("kill", "game.Players.Ada.Character.Humanoid.Health = 0");
}

#[test]
fn the_death_sound_plays_once_for_each_death() {
    let mut pair = Pair::new();
    pair.join();
    let recording = Recording::new();
    pair.client.set_sounds(sounds(&recording));
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    // The character's root part holds the sound, fetched and silent.
    {
        let model = pair.client.runtime.model().borrow();
        let died = find(&model, "Workspace.Ada.HumanoidRootPart.Died").unwrap();
        assert_eq!(&*model.class_name(died).unwrap(), "Sound");
        assert_eq!(model.get(died, "IsLoaded").unwrap(), Value::Bool(true));
    }
    assert_eq!(recording.heard(), []);

    kill(&pair);
    pair.frames(5);
    assert_eq!(recording.played(), [DEATH]);
    let Heard::Play {
        voice,
        settings,
        from,
        seconds,
        ..
    } = recording.heard()[0].clone()
    else {
        panic!("{:?}", recording.heard());
    };
    let expected = Settings {
        volume: 0.5,
        ..Settings::default()
    };
    assert_eq!((settings, from), (expected, 0.0));
    // It stops at its end, and is not played again.
    let frames = (seconds * 60.0).ceil() as usize + 5;
    pair.frames(frames);
    assert_eq!(recording.heard()[1..], [Heard::Stop { voice }]);

    // The next character dies too, and is heard once more.
    pair.frames(30);
    let model = pair.client.runtime.model();
    assert!(find(&model.borrow(), "Workspace.Ada.HumanoidRootPart.Died").is_some());
    kill(&pair);
    pair.frames(60);
    assert_eq!(recording.played(), [DEATH, DEATH]);
}

#[test]
fn a_character_that_falls_off_the_world_is_heard_to_die() {
    let mut pair = Pair::new();
    pair.join();
    let recording = Recording::new();
    pair.client.set_sounds(sounds(&recording));
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);

    // Its parts are destroyed below the kill height, the root part and its sound
    // among them.
    pair.server.run_source(
        "drop",
        "game.Players.Ada.Character.HumanoidRootPart.CFrame = CFrame.new(0, -600, 0)",
    );
    pair.frames(30);
    assert_eq!(recording.played(), [DEATH]);
}
