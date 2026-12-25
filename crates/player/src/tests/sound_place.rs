//! The place in `fixtures/places/12-sound`, joined and gone through station by station:
//! what is played at each can be heard, from the mix through to its samples.

use std::collections::HashSet;
use std::sync::Arc;

use placewright_sound::mix::Kind;
use placewright_sound::{read, Engine, Mix, Recording};

use super::sound::sounds_with;
use super::*;

const PLACE: &str = "12-sound/Sound.rbxlx";
const RATE: u32 = 24_000;

fn clips() -> Vec<(String, Vec<u8>)> {
    let assets = places::path(PLACE).with_file_name("assets");
    let one = |number: u32| {
        let id = 900_120_000_000_000 + u64::from(number);
        let bytes = std::fs::read(assets.join(format!("{id}.wav"))).unwrap();
        (format!("rbxassetid://{id}"), bytes)
    };
    (1..=7).map(one).collect()
}

/// How loud the left and the right of a mix are over its first second.
fn loudness(mix: &Mix, clips: &[(String, Vec<u8>)]) -> [f32; 2] {
    let mut engine = Engine::new(RATE, 2);
    for (id, bytes) in clips {
        engine.clip(id.clone(), Arc::new(read(bytes).unwrap()));
    }
    engine.apply(mix);
    let mut out = vec![0.0; RATE as usize * 2];
    engine.fill(&mut out);
    [0, 1].map(|side| {
        let all: f32 = out.chunks(2).map(|frame| frame[side].powi(2)).sum();
        (all / RATE as f32).sqrt()
    })
}

/// The stations that show one effect after another, which takes them most of a minute, and
/// so have a test each.
const LONG: [&str; 2] = ["SoundEffects", "AudioEffects"];

#[test]
fn every_station_of_the_sound_place_is_heard() {
    assert_eq!(stations_heard(|name| !LONG.contains(&name)), 18);
}

#[test]
fn every_station_of_the_sound_place_is_heard_sound_effects() {
    assert_eq!(stations_heard(|name| name == LONG[0]), 1);
}

#[test]
fn every_station_of_the_sound_place_is_heard_audio_effects() {
    assert_eq!(stations_heard(|name| name == LONG[1]), 1);
}

/// Goes to each station whose name, without its number, is `wanted`, and listens there.
/// Gives how many there were.
fn stations_heard(wanted: impl Fn(&str) -> bool) -> usize {
    let clips = clips();
    let mut pair = Pair::on(places::load(PLACE));
    pair.join();
    let recording = Recording::new();
    pair.client.set_sounds(sounds_with(&recording, &clips));
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(20);
    let ours = |mix: &Mix| {
        mix.voices()
            .filter(|(_, voice)| voice.content.contains("90012"))
            .count()
    };
    assert_eq!(ours(&recording.playing()), 0, "it is quiet at the start");

    let names: Vec<String> = {
        let model = pair.client.runtime.model().borrow();
        let folder = find(&model, "Workspace.Stations").unwrap();
        let stations = model.children(folder).unwrap();
        let names = stations.iter().map(|id| model.name(*id).unwrap());
        names
            .filter(|name| &**name != "Go" && wanted(&name[3..]))
            .map(|name| name.to_string())
            .collect()
    };
    for name in &names {
        let go = format!("workspace.Stations.Go:FireServer(workspace.Stations['{name}'])");
        pair.client.runtime.run_source("go", &go);
        // Until the copy that is played as it is destroyed is, at its station.
        let long = if name.ends_with("PlayOnRemove") {
            95
        } else {
            12
        };
        pair.frames(long);
        let mix = recording.playing();
        assert!(ours(&mix) >= 1, "{name}: {mix:?}");
        let [left, right] = loudness(&mix, &clips);
        assert!(left.max(right) > 0.005, "{name}: {left} {right}");
        assert!(left.max(right) < 1.5, "{name}: {left} {right}");
        // The stations that show one thing after another, to the last of them.
        let (seconds, effects) = match &name[3..] {
            "SoundEffects" => (41, 9),
            "AudioEffects" => (57, 12),
            "AmbientReverb" => (25, 1),
            "SoundGroups" | "AudioWalls" => (13, 0),
            _ => (0, 0),
        };
        let mut seen = HashSet::new();
        for _ in 0..seconds {
            pair.frames(60);
            let mix = recording.playing();
            seen.extend(mix.nodes.iter().filter_map(|node| match &node.kind {
                Kind::Effect { effect, .. } => Some(std::mem::discriminant(effect)),
                _ => None,
            }));
        }
        assert!(seen.len() >= effects, "{name}: {}", seen.len());
        assert!(pair.printed().is_empty(), "{:?}", pair.printed());
    }
    pair.server
        .run_source("leave", "workspace.Ada:PivotTo(CFrame.new(0, 5, 40))");
    pair.frames(10);
    assert_eq!(ours(&recording.playing()), 0, "it is quiet away from them");
    names.len()
}
