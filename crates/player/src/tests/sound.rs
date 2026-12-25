//! Sounds on both sides of a game: what a character does is heard, and what the server
//! plays is heard by its clients, which each keep their own time.

use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_sound::{Clip, Recording, CHARACTER_SOUNDS, DEATH};

use super::*;
use crate::client::Sounds;

/// A sound of the game's own, two seconds long.
const TUNE: &str = "placewright://assets/7";

/// The client's sounds from a pack that holds the engine's and the tune, heard by
/// `recording`.
pub(super) fn sounds(recording: &Recording) -> Sounds {
    let tune = Clip::mono(100, vec![0.5; 200]).to_wav();
    sounds_with(recording, &[(TUNE.to_owned(), tune)])
}

/// The client's sounds from a pack that holds the engine's and those given.
pub(super) fn sounds_with(recording: &Recording, ours: &[(String, Vec<u8>)]) -> Sounds {
    let mut pack = PackBuilder::new();
    for (id, wav) in CHARACTER_SOUNDS {
        pack.add(id, Kind::Sound, wav.to_vec());
    }
    for (id, bytes) in ours {
        pack.add(id, Kind::Sound, bytes.clone());
    }
    let pack = pack
        .build(placewright_roles::BUILD_ID, Sides::CLIENT)
        .unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("sounds", pack.folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("sounds".to_owned()));
    Sounds::new(loader, Box::new(recording.clone()))
}

/// A pair joined, whose client is heard by the recording.
fn heard() -> (Pair, Recording) {
    let mut pair = Pair::new();
    pair.server.runtime().sound_loaded(TUNE, 2.0);
    pair.join();
    let recording = Recording::new();
    pair.client.set_sounds(sounds(&recording));
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    (pair, recording)
}

pub(super) fn times(recording: &Recording, content: &str) -> usize {
    let played = recording.played();
    played.iter().filter(|played| *played == content).count()
}

/// The voices of `content` that are heard now.
pub(super) fn playing(recording: &Recording, content: &str) -> Vec<placewright_sound::mix::Voice> {
    let mix = recording.playing();
    let voices = mix.voices().filter(|(_, voice)| voice.content == content);
    voices.map(|(_, voice)| voice.clone()).collect()
}

fn kill(pair: &Pair) {
    pair.server
        .run_source("kill", "game.Players.Ada.Character.Humanoid.Health = 0");
}

#[test]
fn the_death_sound_plays_once_for_each_death() {
    let (mut pair, recording) = heard();
    // The character's root part holds the sound, fetched and silent.
    {
        let model = pair.client.runtime.model().borrow();
        let died = find(&model, "Workspace.Ada.HumanoidRootPart.Died").unwrap();
        assert_eq!(&*model.class_name(died).unwrap(), "Sound");
        assert_eq!(model.get(died, "IsLoaded").unwrap(), Value::Bool(true));
    }
    assert_eq!(times(&recording, DEATH), 0);

    kill(&pair);
    pair.frames(5);
    assert_eq!(times(&recording, DEATH), 1);
    let voice = playing(&recording, DEATH).remove(0);
    assert_eq!((voice.volume, voice.from), (0.65, 0.0));
    // It stops at its end, and is not played again.
    pair.frames((voice.end * 60.0).ceil() as usize + 5);
    assert!(playing(&recording, DEATH).is_empty());

    // The next character dies too, and is heard once more.
    pair.frames(30);
    let model = pair.client.runtime.model();
    assert!(find(&model.borrow(), "Workspace.Ada.HumanoidRootPart.Died").is_some());
    kill(&pair);
    pair.frames(60);
    assert_eq!(times(&recording, DEATH), 2);
}

#[test]
fn a_character_that_falls_off_the_world_is_heard_to_die() {
    let (mut pair, recording) = heard();
    // Its parts are destroyed below the kill height, the root part and its sound
    // among them.
    pair.server.run_source(
        "drop",
        "game.Players.Ada.Character.HumanoidRootPart.CFrame = CFrame.new(0, -600, 0)",
    );
    pair.frames(30);
    assert_eq!(times(&recording, DEATH), 1);
}

/// Runs a script on both sides that prints each thing that becomes of the tune.
const LISTEN: &str = r#"
    local tune = workspace:WaitForChild("Tune")
    for _, name in {"Played", "Paused", "Resumed", "Stopped", "Ended", "DidLoop"} do
        tune[name]:Connect(function() print(name) end)
    end
"#;

/// Makes the tune in a part on the server, and listens to it on both sides.
fn with_tune() -> (Pair, Recording) {
    let (mut pair, recording) = heard();
    let make = format!(
        r#"
        local tune = Instance.new("Sound")
        tune.Name = "Tune"
        tune.SoundId = "{TUNE}"
        tune.Parent = workspace
        "#
    );
    pair.server.run_source("make", &make);
    pair.frames(5);
    pair.server.run_source("listen", LISTEN);
    pair.client.runtime.run_source("listen", LISTEN);
    (pair, recording)
}

#[test]
fn what_the_server_plays_every_client_does_and_each_ends_it() {
    let (mut pair, recording) = with_tune();
    let serve = |pair: &Pair, source: &str| {
        pair.server
            .run_source("do", &format!("local tune = workspace.Tune {source}"));
    };
    serve(&pair, "tune:Play()");
    pair.frames(3);
    assert_eq!(times(&recording, TUNE), 1);
    serve(&pair, "tune:Pause()");
    pair.frames(3);
    assert!(playing(&recording, TUNE).is_empty());
    serve(&pair, "tune:Resume()");
    pair.frames(3);
    serve(&pair, "tune.TimePosition = 1.5");
    pair.frames(3);
    assert_eq!(playing(&recording, TUNE)[0].from, 1.5);
    pair.frames(40);
    let expected = ["Played", "Paused", "Resumed", "Ended"];
    assert_eq!(pair.printed(), expected);
    assert_eq!(pair.server_printed(), expected);
    assert!(playing(&recording, TUNE).is_empty());
    // To play again while it plays begins again on both.
    serve(&pair, "tune:Play()");
    pair.frames(10);
    serve(&pair, "tune:Play()");
    pair.frames(3);
    assert_eq!(playing(&recording, TUNE)[0].from, 0.0);
    serve(&pair, "tune:Stop()");
    pair.frames(3);
    assert_eq!(pair.printed()[4..], ["Played", "Played", "Stopped"]);
}

#[test]
fn a_client_plays_for_itself_and_where_it_may_for_everyone() {
    let (mut pair, recording) = with_tune();
    pair.client
        .runtime
        .run_source("play", "workspace.Tune:Play()");
    pair.frames(5);
    assert_eq!(times(&recording, TUNE), 1);
    assert!(pair.server_printed().is_empty());
    pair.server.run_source(
        "let",
        "game:GetService('SoundService').RespectFilteringEnabled = false",
    );
    pair.frames(2);
    pair.client
        .runtime
        .run_source("play", "workspace.Tune:Play()");
    pair.frames(5);
    assert_eq!(pair.server_printed(), ["Played"]);
    // It does not hear of its own again.
    assert_eq!(times(&recording, TUNE), 2);
    assert_eq!(pair.printed(), ["Played", "Played"]);
}

#[test]
fn a_client_that_comes_later_hears_a_loop_from_where_it_has_got_to() {
    let mut pair = Pair::new();
    pair.server.runtime().sound_loaded(TUNE, 2.0);
    let make = format!(
        r#"
        local tune = Instance.new("Sound")
        tune.SoundId = "{TUNE}"
        tune.Looped = true
        tune.Parent = workspace
        tune:Play()
        local short = tune:Clone()
        short.Looped = false
        short.Parent = workspace
        short:Play()
        "#
    );
    pair.server.run_source("make", &make);
    pair.join();
    // The server's clock stands still here, so it is said to be later.
    let later = NOW as f64 / 1000.0 + 5.5;
    pair.client.runtime.hear_server_time(later);
    let recording = Recording::new();
    pair.client.set_sounds(sounds(&recording));
    pair.frames(10);
    let voices = playing(&recording, TUNE);
    assert_eq!(voices.len(), 1, "what has ended is not heard");
    assert!((voices[0].from - 1.5).abs() < 0.3, "{}", voices[0].from);
}

#[test]
fn an_audio_player_the_server_plays_is_heard_through_the_clients_listener() {
    let (mut pair, recording) = heard();
    pair.server.run_source(
        "make",
        &format!(
            r#"
            game:GetService("SoundService").DefaultListenerLocation = Enum.ListenerLocation.Camera
            local part = Instance.new("Part")
            part.Anchored = true
            part.CFrame = CFrame.new(0, 10, 0)
            part.Parent = workspace
            local player = Instance.new("AudioPlayer")
            player.Asset = "{TUNE}"
            player.Parent = part
            local emitter = Instance.new("AudioEmitter")
            emitter.Parent = part
            local wire = Instance.new("Wire")
            wire.SourceInstance = player
            wire.TargetInstance = emitter
            wire.Parent = part
            player.Ended:Connect(function() print("ended") end)
            player:Play()
            "#
        ),
    );
    pair.frames(5);
    assert_eq!(playing(&recording, TUNE).len(), 1);
    let mix = recording.playing();
    let (voice, _) = mix
        .voices()
        .find(|(_, voice)| voice.content == TUNE)
        .unwrap();
    let to = |from| mix.links.iter().find(|link| link.from == from).cloned();
    let emitter = to(voice).unwrap().to;
    let air = to(emitter).unwrap();
    assert!(air.place.unwrap().gain > 0.0);
    let output = to(air.to).unwrap().to;
    assert_eq!(
        mix.node(to(output).unwrap().to),
        Some(&placewright_sound::mix::Kind::Output)
    );
    pair.frames(130);
    assert!(playing(&recording, TUNE).is_empty());
    assert_eq!(pair.server_printed(), ["ended"]);
}

#[test]
fn characters_may_be_heard_through_the_newer_instances() {
    let mut place = place();
    let service = place.create_service("SoundService").unwrap();
    let enabled = Value::enum_item("RolloutState", 2);
    place
        .set(service, "CharacterSoundsUseNewApi", enabled)
        .unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    let recording = Recording::new();
    pair.client.set_sounds(sounds(&recording));
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    {
        let model = pair.client.runtime.model().borrow();
        let died = find(&model, "Workspace.Ada.HumanoidRootPart.Died").unwrap();
        assert_eq!(&*model.class_name(died).unwrap(), "AudioPlayer");
        assert!(find(&model, "Workspace.Ada.HumanoidRootPart.AudioEmitter").is_some());
    }
    kill(&pair);
    pair.frames(5);
    assert_eq!(times(&recording, DEATH), 1);
}
