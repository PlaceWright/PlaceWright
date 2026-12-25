use std::rc::Rc;

use placewright_sound::mix::{Effect, Input, Kind, Shape, Window};
use placewright_sound::{Command, Layout, Level, Reading, Speaker};

use super::space::Wall;
use super::wires::TOOLS;
use super::{near, path, World, BELL};

/// Makes `player`, an `AudioPlayer` of the ten seconds' clip wired to an `out`.
fn wired(world: &World, more: &str) -> Vec<String> {
    world.loaded(BELL, 10.0);
    world.printed(&format!(
        r#"{TOOLS}
        local player = new("AudioPlayer")
        player.Name = "Player"
        player.Asset = "{BELL}"
        local out = new("AudioDeviceOutput")
        out.Name = "Out"
        {more}
        "#
    ))
}

const HAVE: &str = "local player = workspace.Player";

#[test]
fn a_player_plays_stops_and_goes_on_from_where_it_was() {
    let world = World::new();
    wired(
        &world,
        r#"
        wire(player, out)
        player.Ended:Connect(function() print("ended", player.TimePosition) end)
        player.Looped:Connect(function() print("round") end)
        print(player.AssetId, player:Play(), player.IsPlaying)
        player.Volume = 0.5
        "#,
    );
    assert_eq!(world.inner.lines(), [format!("{BELL} nil true")]);
    let (node, voice) = world.voice();
    assert_eq!((voice.volume, voice.from), (0.5, 0.0));
    assert_eq!(
        path(&world.mix(), node),
        [Kind::Sum { gain: 1.0 }, Kind::Output]
    );
    world.seconds(3.0);
    let ready = format!("{HAVE} print(player.IsReady, player.TimeLength)");
    assert_eq!(world.printed(&ready), ["true 10"]);
    world.printed(&format!(
        "{HAVE} player:Stop() print(string.format('%.1f', player.TimePosition))"
    ));
    assert_eq!(world.inner.lines(), ["3.0"]);
    assert_eq!(world.mix().voices().count(), 0);
    world.printed(&format!("{HAVE} player:Play()"));
    assert!((world.voice().1.from - 3.0).abs() < 0.02);
    world.seconds(7.1);
    assert_eq!(world.inner.lines(), ["ended 0"]);
    world.printed(&format!(
        "{HAVE} player.Looping = true player.LoopRegion = NumberRange.new(1, 2) player:Play()"
    ));
    world.seconds(3.1);
    assert_eq!(world.inner.lines(), ["round", "round"]);
}

#[test]
fn a_player_that_plays_by_itself_does_as_it_comes() {
    let world = World::new();
    world.loaded(BELL, 10.0);
    world.printed(&format!(
        r#"
        local player = Instance.new("AudioPlayer")
        player.Asset = "{BELL}"
        player.AutoPlay = true
        player.Parent = workspace
        "#
    ));
    world.seconds(0.1);
    assert_eq!(world.mix().voices().count(), 1);
    assert_eq!(
        world.printed("print(workspace.AudioPlayer.IsPlaying)"),
        ["true"]
    );
}

#[test]
fn playing_is_planned_by_the_mixers_time() {
    let world = World::new();
    world.measured(Reading {
        time: 50.0,
        ..Reading::default()
    });
    wired(
        &world,
        r#"
        local service = game:GetService("SoundService")
        local now = service:GetMixerTime()
        local first = player:Play(now + 1)
        local last = player:Stop(now + 3)
        print(last > first, player.IsPlaying, player.TimePosition)
        _G.last = last
        "#,
    );
    assert_eq!(world.inner.lines(), ["true true 0"]);
    let (_, voice) = world.voice();
    // The voice is told in the output's own time.
    assert_eq!((voice.starts, voice.stops), (Some(51.0), Some(53.0)));
    let at = |time| {
        world.measured(Reading {
            time,
            ..Reading::default()
        });
        world.inner.steps(1);
        let printed = world.printed(&format!("{HAVE} print(player.IsPlaying)"));
        printed[0] == "true"
    };
    assert!(at(50.5) && at(51.01));
    // The cue is as it was, so the output plays on.
    assert_eq!(world.voice().1.cue, voice.cue);
    assert!(at(52.9) && !at(53.1));
    let printed = world.printed(&format!(
        r#"{HAVE}
        local now = game:GetService("SoundService"):GetMixerTime()
        local plan = player:Play(now + 5)
        print(player:Cancel(plan), player:Cancel(plan), player:Cancel(nil), player.IsPlaying)
        "#
    ));
    assert_eq!(printed, ["true false false false"]);
    world.inner.refuses(&[(
        "workspace.Player:Play(1e9)",
        "AudioPlayer:Play(atTime) can only use times based on SoundService:GetMixerTime()",
    )]);
}

#[test]
fn every_effect_is_a_node_between_its_wires() {
    let world = World::new();
    wired(
        &world,
        r#"
        local last = player
        for _, class in {
            "AudioChorus", "AudioCompressor", "AudioDistortion", "AudioEcho", "AudioEqualizer",
            "AudioFilter", "AudioFlanger", "AudioGate", "AudioLimiter", "AudioPitchShifter",
            "AudioReverb", "AudioTremolo", "AudioFader",
        } do
            local made = new(class)
            made.Bypass = class == "AudioEcho"
            wire(last, made)
            last = made
        end
        wire(last, out)
        workspace.AudioFader.Volume = 0.25
        workspace.AudioFilter.FilterType = Enum.AudioFilterType.Notch
        workspace.AudioDistortion.Level = 4
        print(workspace.AudioDistortion.Level)
        player:Play()
        "#,
    );
    assert_eq!(world.inner.lines(), ["1"]);
    let (node, _) = world.voice();
    let path = path(&world.mix(), node);
    let mut bypassed = Vec::new();
    let effects: Vec<Effect> = path
        .iter()
        .filter_map(|kind| match kind {
            Kind::Effect { effect, bypass } => {
                bypassed.push(*bypass);
                Some(*effect)
            }
            _ => None,
        })
        .collect();
    assert!(
        matches!(
            effects[..],
            [
                Effect::Chorus { .. },
                Effect::Compressor { .. },
                Effect::Distortion { level: 1.0 },
                Effect::Echo { .. },
                Effect::Equalizer { .. },
                Effect::Filter {
                    shape: Shape::Notch,
                    ..
                },
                Effect::Flanger { .. },
                Effect::Gate { .. },
                Effect::Limiter { .. },
                Effect::Pitch { .. },
                Effect::Reverb(_),
                Effect::Tremolo { .. },
            ]
        ),
        "{effects:?}"
    );
    assert_eq!(bypassed.iter().position(|on| *on), Some(3));
    assert_eq!(path[12], Kind::Sum { gain: 0.25 });
}

#[test]
fn channels_are_split_and_put_together_and_a_side_goes_into_a_compressor() {
    let world = World::new();
    wired(
        &world,
        r#"
        local split, mixer = new("AudioChannelSplitter"), new("AudioChannelMixer")
        split.Layout = Enum.AudioChannelLayout.Stereo
        wire(player, split)
        wire(split, mixer, "Right", "Left")
        local press = new("AudioCompressor")
        wire(mixer, press)
        wire(player, press, "Sidechain")
        wire(press, out)
        player:Play()
        "#,
    );
    let mix = world.mix();
    assert!(mix.nodes.iter().any(|node| node.kind
        == Kind::Splitter {
            layout: Layout::Stereo
        }));
    let crossed = mix
        .links
        .iter()
        .find(|link| link.channel.is_some())
        .unwrap();
    assert_eq!(crossed.channel, Some(Speaker::Left));
    assert_eq!(crossed.input, Input::Channel(Speaker::Right));
    assert!(mix.links.iter().any(|link| link.input == Input::Sidechain));
}

/// A player wired to an emitter at the origin, and a listener ten studs in front of it.
const ACROSS: &str = r#"
    local function at(class, z)
        local part = new("Part")
        part.CFrame = CFrame.new(0, 0, z)
        local made = Instance.new(class)
        made.Parent = part
        return made
    end
    local emitter, listener = at("AudioEmitter", 0), at("AudioListener", -10)
    emitter.Name, listener.Name = "E", "L"
    wire(player, emitter)
    wire(listener, out)
    player:Play()
"#;
const FIND: &str = r#"
    local emitter = workspace:FindFirstChild("E", true)
    local listener = workspace:FindFirstChild("L", true)
"#;

#[test]
fn what_is_round_a_listener_echoes_unless_an_end_says_no() {
    let world = World::new();
    wired(&world, ACROSS);
    let part = {
        let model = world.inner.model.borrow();
        model.service("Workspace").unwrap()
    };
    world.inner.runtime.set_world(Rc::new(Wall(part)));
    let echoes = |source: &str| {
        world.printed(&format!("{FIND} {source}"));
        let mix = world.mix();
        let echo = |node: &&placewright_sound::mix::Node| {
            matches!(
                &node.kind,
                Kind::Effect {
                    effect: Effect::Reverb(_),
                    ..
                }
            )
        };
        mix.nodes.iter().filter(echo).count()
    };
    assert_eq!(echoes(""), 0);
    // There is one more, of what every `Sound` is heard by.
    assert_eq!(
        echoes("game:GetService('SoundService').AcousticSimulationEnabled = true"),
        2
    );
    let none = "Enum.AudioSimulationFidelity.None";
    assert_eq!(echoes(&format!("listener.SimulationFidelity = {none}")), 1);
    let automatic = "Enum.AudioSimulationFidelity.Automatic";
    assert_eq!(
        echoes(&format!("listener.SimulationFidelity = {automatic}")),
        2
    );
    assert_eq!(
        echoes("listener.ReverbEnabled = Enum.SimulationMode.Disabled"),
        1
    );
}

#[test]
fn an_emitter_is_heard_through_the_listeners_of_its_group() {
    let world = World::new();
    wired(&world, ACROSS);
    let place = world.place();
    assert!(near(place.gain, 0.4), "{place:?}");
    // The listener looks away from it, so it is behind.
    assert_eq!(place.direction, [0.0, 0.0, 10.0]);
    let audible = |source: &str| -> f32 {
        let printed = world.printed(&format!(
            "{FIND} {source} print(emitter:GetAudibilityFor(listener))"
        ));
        let told: f32 = printed[0].parse().unwrap();
        let printed = world.printed(&format!("{FIND} print(listener:GetAudibilityFor(emitter))"));
        assert!(near(told, printed[0].parse().unwrap()));
        let heard = world.mix().links.iter().find_map(|link| link.place);
        assert!(near(told, heard.map_or(0.0, |place| place.gain)));
        told
    };
    assert!(near(
        audible("emitter:SetDistanceAttenuation({[0] = 1, [20] = 0})"),
        0.5
    ));
    assert!(near(
        audible("listener:SetDistanceAttenuation({[0] = 0, [20] = 1})"),
        0.25
    ));
    assert!(near(
        audible("emitter:SetDistanceAttenuation({}) listener:SetDistanceAttenuation(nil)"),
        0.4
    ));
    // In front of the emitter is all of it, and behind the listener half.
    assert!(near(
        audible("emitter:SetAngleAttenuation({[0] = 1, [90] = 0})"),
        0.4
    ));
    assert!(near(
        audible("listener:SetAngleAttenuation({[0] = 1, [180] = 0.5})"),
        0.2
    ));
    assert!(near(audible("listener:SetAngleAttenuation(nil) emitter.DistanceAttenuationMode = Enum.DistanceAttenuationMode.Linear emitter.DistanceAttenuationBounds = NumberRange.new(0, 40)"), 0.75));
    assert_eq!(audible("emitter.AudioInteractionGroup = 'others'"), 0.0);
    let printed = world.printed(&format!(
        r#"{FIND}
        print(#emitter:GetInteractingListeners(), #listener:GetInteractingEmitters())
        emitter.AudioInteractionGroup = ""
        print(emitter:GetInteractingListeners()[1] == listener, #listener:GetInteractingEmitters())
        emitter:SetDistanceAttenuation({{[-5] = 3, [8] = 0.5}})
        for at, volume in emitter:GetDistanceAttenuation() do print(at, volume) end
        print(pcall(function() emitter:SetAngleAttenuation({{a = 1}}) end))
        "#
    ));
    assert_eq!(printed[..2], ["0 0", "true 1"]);
    let mut points = printed[2..4].to_vec();
    points.sort();
    assert_eq!(points, ["0 1", "8 0.5"]);
    assert!(printed[4].ends_with("AudioEmitter:SetAngleAttenuation: numeric key expected."));
}

#[test]
fn an_emitter_that_hears_its_own_listener_is_not_a_ring() {
    let world = World::new();
    wired(&world, &format!("{ACROSS} wire(listener, emitter)"));
    assert_eq!(
        world
            .mix()
            .links
            .iter()
            .filter(|link| link.place.is_some())
            .count(),
        0
    );
    assert_eq!(world.mix().voices().count(), 1);
}

#[test]
fn an_output_of_another_players_is_not_heard_here() {
    let world = World::played();
    wired(
        &world,
        "wire(player, out) out.Player = game.Players.LocalPlayer player:Play()",
    );
    let (node, _) = world.voice();
    assert_eq!(path(&world.mix(), node).len(), 2);
    let players = world.inner.service("Players");
    let other = {
        let mut model = world.inner.model.borrow_mut();
        let other = model.create_unchecked("Player").unwrap();
        model.set_parent(other, Some(players)).unwrap();
        other
    };
    let mut model = world.inner.model.borrow_mut();
    let workspace = model.service("Workspace").unwrap();
    let out = model.find_first_child(workspace, "Out").unwrap().unwrap();
    let value = placewright_core::Value::Instance(Some(other));
    model.set(out, "Player", value).unwrap();
    drop(model);
    assert_eq!(path(&world.mix(), node), []);
}

#[test]
fn an_analyzer_says_what_the_output_measured() {
    let world = World::new();
    wired(
        &world,
        r#"
        local meter = new("AudioAnalyzer")
        meter.WindowSize = Enum.AudioWindowSize.Small
        wire(player, meter)
        player:Play()
        print(meter.PeakLevel, #meter:GetSpectrum())
        "#,
    );
    assert_eq!(world.inner.lines(), ["0 0"]);
    let mix = world.mix();
    let meter = Kind::Analyzer {
        window: Window::Small,
        spectrum: true,
    };
    let node = mix.nodes.iter().find(|node| node.kind == meter).unwrap();
    world.measured(Reading {
        time: 1.0,
        loudness: Vec::new(),
        levels: vec![Level {
            id: node.id,
            peak: 0.75,
            rms: 0.5,
            spectrum: vec![0.25; 128],
        }],
    });
    let printed = world.printed(
        "local m = workspace.AudioAnalyzer print(m.PeakLevel, m.RmsLevel, #m:GetSpectrum(), m:GetSpectrum()[1])",
    );
    assert_eq!(printed, ["0.75 0.5 128 0.25"]);
}

#[test]
fn a_filter_says_its_gain_at_a_frequency() {
    let world = World::new();
    let printed = world.printed(
        r#"
        local filter = Instance.new("AudioFilter")
        filter.FilterType = Enum.AudioFilterType.Lowpass12dB
        filter.Frequency = 1000
        print(filter:GetGainAt(50) > -1, filter:GetGainAt(10000) < -30)
        "#,
    );
    assert_eq!(printed, ["true true"]);
}

#[test]
fn a_waveform_is_asked_of_the_host() {
    let world = World::new();
    wired(
        &world,
        r#"
        task.spawn(function()
            local wave = player:GetWaveformAsync(NumberRange.new(1, 2), 3)
            print("wave", #wave, wave[2])
        end)
        task.spawn(function()
            print("none", #player:GetWaveformAsync(NumberRange.new(1, 2), 0))
        end)
        "#,
    );
    let commands = world.commands();
    let ticket = commands.iter().find_map(|command| match command {
        Command::Waveform {
            ticket,
            content,
            from,
            to,
            samples: 3,
        } if content == BELL && *from == 1.0 && *to == 2.0 => Some(*ticket),
        _ => None,
    });
    world.seconds(0.1);
    assert_eq!(world.inner.lines(), ["none 0"]);
    world
        .inner
        .runtime
        .waveform_read(ticket.unwrap(), &[0.0, 0.5, 0.25]);
    assert_eq!(world.inner.lines(), ["none 0", "wave 3 0.5"]);
}

#[test]
fn speech_and_the_microphone_are_there_and_silent() {
    let world = World::new();
    world.printed(
        r#"
        local speech = Instance.new("AudioTextToSpeech", workspace)
        speech.Text = "hello"
        speech:Play() speech:Pause() speech:Unload()
        task.spawn(function() print(speech:LoadAsync()) end)
        local microphone = Instance.new("AudioDeviceInput", workspace)
        microphone:SetUserIdAccessList({5, 6})
        print(#microphone:GetUserIdAccessList())
        "#,
    );
    world.seconds(0.1);
    assert_eq!(world.inner.lines(), ["2", "Enum.AssetFetchStatus.Failure"]);
}
