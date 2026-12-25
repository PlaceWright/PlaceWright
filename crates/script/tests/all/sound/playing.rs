use placewright_sound::{Command, Mix, Reading};

use super::{World, BELL};

/// Prints each event of the sound with what it is given.
const LISTEN: &str = r#"
    for _, name in {"Played", "Paused", "Resumed", "Stopped", "Ended", "DidLoop", "Loaded"} do
        sound[name]:Connect(function(id, count)
            print(name, id == sound.SoundId, count)
        end)
    end
"#;

fn load(content: &str) -> Command {
    Command::Load {
        content: content.to_owned(),
    }
}

#[test]
fn a_sound_is_a_voice_while_it_plays() {
    let world = World::new();
    world.sound("");
    // One that names a clip has it fetched before it plays.
    assert_eq!(world.commands(), [load(BELL)]);
    assert_eq!(world.mix(), Mix::default());
    let printed = world.sound(
        "sound.Looped = true sound:Play() print(sound.Playing, sound.IsPlaying, sound.IsPaused)",
    );
    assert_eq!(printed, ["true true false"]);
    let (node, voice) = world.voice();
    assert_eq!((voice.content.as_str(), voice.volume), (BELL, 0.8));
    assert_eq!((voice.speed, voice.looped, voice.from), (1.0, true, 0.0));
    assert_eq!((voice.end, voice.round), (10.0, [0.0, 10.0]));
    // While nothing changes nothing is said, and a change is of the same voice.
    world.seconds(0.1);
    assert_eq!(world.inner.runtime.take_sound_commands(), []);
    world.sound("sound.PlaybackSpeed = 2 sound.Volume = 20 print(sound.Volume)");
    let (same, faster) = world.voice();
    assert_eq!((same, faster.cue), (node, voice.cue));
    assert_eq!((faster.volume, faster.speed), (10.0, 2.0));
    // To play again is to begin again.
    world.sound("sound:Play()");
    assert_ne!(world.voice().1.cue, voice.cue);
    let printed = world.sound("sound:Stop() print(sound.Playing, sound.IsPlaying, sound.IsPaused)");
    assert_eq!(printed, ["false false true"]);
    assert_eq!(world.mix().voices().count(), 0);
}

#[test]
fn every_event_fires_with_the_id_and_pause_keeps_the_place() {
    let world = World::new();
    world.sound(LISTEN);
    world.seconds(0.02);
    assert_eq!(world.inner.lines(), ["Loaded true nil"]);
    world.sound("sound:Play()");
    world.seconds(2.5);
    assert_eq!(
        world.sound("sound:Pause() print(string.format('%.2f', sound.TimePosition))"),
        ["2.50", "Paused true nil"]
    );
    world.seconds(1.0);
    assert_eq!(world.sound("sound:Resume()"), ["Resumed true nil"]);
    let from = world.voice().1.from;
    assert!((from - 2.5).abs() < 0.02, "{from}");
    world.seconds(7.6);
    assert_eq!(world.inner.lines().last().unwrap(), "Ended true nil");
    let after = world.sound("print(sound.Playing, sound.TimePosition) sound:Stop()");
    assert_eq!(after, ["false 0", "Stopped true nil"]);
    // It ended once.
    world.seconds(12.0);
    assert_eq!(world.inner.lines().len(), 2);
}

#[test]
fn playing_set_goes_on_from_its_place_and_fires_nothing() {
    let world = World::new();
    world.sound(LISTEN);
    world.sound("sound.Playing = true");
    assert!(world.inner.lines().is_empty());
    world.seconds(1.0);
    world.sound("sound.Playing = false");
    assert_eq!(world.mix().voices().count(), 0);
    world.sound("sound.Playing = true");
    assert!((world.voice().1.from - 1.0).abs() < 0.02);
    assert!(world.inner.lines().is_empty());
}

#[test]
fn a_place_set_is_gone_to_and_played_from() {
    let world = World::new();
    let printed = world.sound(
        r#"
        sound:GetPropertyChangedSignal("TimePosition"):Connect(function()
            print("moved", sound.TimePosition)
        end)
        sound.TimePosition = 4
        sound:Play()
        print(sound.TimePosition)
        "#,
    );
    assert_eq!(printed[0], "4");
    assert_eq!(world.voice().1.from, 4.0);
    // To play it once more is from its start.
    world.sound("sound:Play()");
    assert_eq!(world.voice().1.from, 0.0);
    let before = world.voice().1.cue;
    world.sound("sound.TimePosition = 9.9");
    let (_, voice) = world.voice();
    assert!(voice.cue != before && voice.from == 9.9);
    world.seconds(0.2);
    assert_eq!(world.sound("print(sound.IsPlaying)"), ["false"]);
    // Beyond its end it is over at once.
    world.sound(
        "sound.Ended:Connect(function() print('ended') end) sound.TimePosition = 50 sound:Play()",
    );
    world.seconds(0.05);
    assert_eq!(world.inner.lines(), ["moved 50", "moved 0", "ended"]);
}

#[test]
fn a_loop_says_each_time_round_and_regions_keep_it_to_a_part() {
    let world = World::new();
    world.sound(LISTEN);
    world.sound("sound.Looped = true sound:Play()");
    world.seconds(20.5);
    let lines = world.inner.lines();
    assert_eq!(
        lines,
        ["Played true nil", "DidLoop true 1", "DidLoop true 2"]
    );
    world.sound(
        r#"
        sound:Stop()
        sound.PlaybackRegionsEnabled = true
        sound.PlaybackRegion = NumberRange.new(2, 8)
        sound.LoopRegion = NumberRange.new(4, 5)
        sound:Play()
        print(sound.TimePosition)
        "#,
    );
    assert_eq!(world.inner.lines()[0], "2");
    let (_, voice) = world.voice();
    assert_eq!((voice.from, voice.end, voice.round), (2.0, 8.0, [4.0, 5.0]));
    world.seconds(3.5);
    let printed =
        world.sound("print(string.format('%.1f', sound.TimePosition)) sound.Looped = false");
    assert_eq!(printed, ["4.5"]);
    world.seconds(3.6);
    assert_eq!(world.inner.lines().last().unwrap(), "Ended true nil");
}

#[test]
fn time_waits_for_the_clip_and_for_the_game() {
    let world = World::new();
    world.printed(&format!(
        r#"
        local sound = Instance.new("Sound")
        sound.Name = "Bell"
        sound.SoundId = "{BELL}"
        sound:Play()
        sound.Parent = workspace
        print(sound.IsLoaded, sound.TimeLength)
        "#
    ));
    assert_eq!(world.inner.lines(), ["false 0"]);
    world.seconds(1.0);
    assert_eq!(world.mix().voices().count(), 0);
    let printed = world.sound("print(sound.IsLoaded, sound.TimeLength, sound.TimePosition)");
    assert_eq!(printed, ["true 10 0"]);
    world.seconds(1.0);
    let printed = world.sound(
        r#"
        sound.Loaded:Connect(function() print("again") end)
        sound.Parent = nil
        _G.sound = sound
        print(sound.IsPlaying)
        "#,
    );
    assert_eq!(printed, ["true"]);
    assert_eq!(world.mix().voices().count(), 0);
    world.seconds(1.0);
    world.inner.clear();
    world.printed("print(string.format('%.1f', _G.sound.TimePosition), _G.sound.IsLoaded) _G.sound.Parent = workspace");
    assert_eq!(world.inner.lines(), ["1.0 false"]);
    world.seconds(0.1);
    assert_eq!(world.inner.lines().last().unwrap(), "again");
    assert!((world.voice().1.from - 1.0).abs() < 0.03);
    world.printed("_G.sound:Destroy()");
    assert_eq!(world.mix().voices().count(), 0);
}

#[test]
fn another_clip_begins_at_its_start_and_one_id_has_one_spelling() {
    let world = World::new();
    world.sound("sound:Play()");
    world.seconds(1.0);
    world.commands();
    world.sound(r#"sound.SoundId = "rbxassetid://0042" print(sound.IsLoaded)"#);
    assert_eq!(world.commands(), [load("rbxassetid://42")]);
    world.loaded("rbxassetid://42", 3.0);
    let (_, voice) = world.voice();
    assert_eq!(
        (voice.content.as_str(), voice.from),
        ("rbxassetid://42", 0.0)
    );
    assert_eq!(
        world.sound("print(sound.TimeLength, sound.IsPlaying)"),
        ["3 true"]
    );
}

#[test]
fn a_sound_that_plays_as_it_is_removed_plays_on_alone() {
    let world = World::new();
    world.sound(
        r#"
        local part = Instance.new("Part", workspace)
        part.CFrame = CFrame.new(0, 0, -20)
        sound.PlayOnRemove = true
        sound.Parent = part
        sound.Played:Connect(function() print("played") end)
        _G.sound = sound
        part:Destroy()
        print(sound.Playing)
        "#,
    );
    assert_eq!(world.inner.lines(), ["false"]);
    world.seconds(0.1);
    assert_eq!(world.voice().1.volume, 0.8);
    assert!(super::near(world.place().gain, 0.5));
    world.seconds(10.0);
    assert_eq!(world.mix().voices().count(), 0);
}

#[test]
fn how_loud_it_is_comes_from_the_output() {
    let world = World::new();
    world.sound("sound:Play()");
    let (node, _) = world.voice();
    world.measured(Reading {
        time: 1.0,
        loudness: vec![(node, 0.25)],
        levels: Vec::new(),
    });
    assert_eq!(world.sound("print(sound.PlaybackLoudness)"), ["250"]);
}

#[test]
fn numbers_are_held_to_their_range_and_older_names_are_the_same() {
    let world = World::new();
    let printed = world.sound(
        r#"
        sound.Volume = -1 sound.PlaybackSpeed = 50
        print(sound.Volume, sound.PlaybackSpeed, sound.Pitch)
        sound.Pitch = 0.5
        sound.MaxDistance = 70 sound.EmitterSize = 3
        print(sound.PlaybackSpeed, sound.RollOffMaxDistance, sound.RollOffMinDistance)
        sound:play() print(sound.isPlaying)
        local copy = sound:Clone()
        print(copy.Playing, copy.PlaybackSpeed)
        "#,
    );
    assert_eq!(printed, ["0 20 20", "0.5 70 3", "true", "true 0.5"]);
}

#[test]
fn a_host_that_does_not_hear_is_given_nothing() {
    let world = crate::support::World::real();
    world.printed(
        "local s = Instance.new('Sound', workspace) s.SoundId = 'rbxassetid://1' s:Play()",
    );
    world.steps(2);
    assert_eq!(world.runtime.take_sound_commands(), []);
}

#[test]
fn an_animation_track_still_plays_and_a_part_has_no_play() {
    let world = World::new();
    let printed = world.printed(
        r#"
        local animator = Instance.new("Animator")
        animator.Parent = workspace
        local animation = Instance.new("Animation")
        animation.AnimationId = "placewright://animations/idle"
        local track = animator:LoadAnimation(animation)
        track:Play()
        print(track.IsPlaying)
        track:Stop()
        Instance.new("Sound"):Pause()
        print(pcall(function() return Instance.new("Part").Play end))
        "#,
    );
    assert_eq!(printed[0], "true");
    let refused = "Play is not a valid member of Part";
    assert!(printed[1].contains(refused), "{printed:?}");
}
