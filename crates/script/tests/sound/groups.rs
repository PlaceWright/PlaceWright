use placewright_sound::mix::{Effect, Input, Kind};

use super::{links_from, path, World};

#[test]
fn a_group_is_in_the_groups_above_it() {
    let world = World::new();
    world.sound(
        r#"
        local outer = Instance.new("SoundGroup", game:GetService("SoundService"))
        outer.Volume = 0.25
        local inner = Instance.new("SoundGroup", outer)
        inner.Volume = 20
        print(inner.Volume)
        sound.SoundGroup = inner
        sound:Play()
        "#,
    );
    assert_eq!(world.inner.lines(), ["10"]);
    let (node, _) = world.voice();
    let sum = |gain| Kind::Sum { gain };
    assert_eq!(
        path(&world.mix(), node),
        [sum(10.0), sum(0.25), sum(1.0), Kind::Output]
    );
    world.sound("sound.SoundGroup:Destroy() sound.SoundGroup = nil");
    let (node, _) = world.voice();
    assert_eq!(path(&world.mix(), node), [sum(1.0), Kind::Output]);
}

/// The effects a sound goes through.
fn effects(world: &World) -> Vec<Effect> {
    let (node, _) = world.voice();
    path(&world.mix(), node)
        .into_iter()
        .filter_map(|kind| match kind {
            Kind::Effect { effect, .. } => Some(effect),
            _ => None,
        })
        .collect()
}

#[test]
fn every_effect_is_gone_through_by_priority_on_a_sound_and_on_a_group() {
    let world = World::new();
    world.sound(
        r#"
        local group = Instance.new("SoundGroup", game:GetService("SoundService"))
        sound.SoundGroup = group
        for i, class in {
            "ChorusSoundEffect", "CompressorSoundEffect", "DistortionSoundEffect",
            "EchoSoundEffect", "EqualizerSoundEffect", "FlangeSoundEffect",
            "PitchShiftSoundEffect", "ReverbSoundEffect", "TremoloSoundEffect",
        } do
            local effect = Instance.new(class)
            effect.Priority = i
            effect.Parent = sound
        end
        local off = Instance.new("EchoSoundEffect", sound)
        off.Enabled = false
        local last = Instance.new("DistortionSoundEffect", group)
        last.Level = 7
        print(last.Level)
        sound:Play()
        "#,
    );
    // It keeps what it is given, and is held to its range as it is heard.
    assert_eq!(world.inner.lines(), ["7"]);
    let effects = effects(&world);
    assert!(
        matches!(
            effects[..],
            [
                Effect::Tremolo { .. },
                Effect::Reverb(_),
                Effect::Pitch { factor: 1.25, .. },
                Effect::Flanger { .. },
                Effect::Equalizer { .. },
                Effect::Echo { .. },
                Effect::Distortion { level: 0.75 },
                Effect::Compressor { .. },
                Effect::Chorus { .. },
                Effect::Distortion { level: 1.0 },
            ]
        ),
        "{effects:?}"
    );
}

#[test]
fn a_compressor_goes_by_another_sound_but_never_in_a_ring() {
    let world = World::new();
    world.sound(
        r#"
        local music = Instance.new("SoundGroup", game:GetService("SoundService"))
        local voices = Instance.new("SoundGroup", game:GetService("SoundService"))
        local duck = Instance.new("CompressorSoundEffect", music)
        duck.SideChain = voices
        sound.SoundGroup = music
        sound:Play()
        _G.duck, _G.music = duck, music
        "#,
    );
    let sides = |world: &World| {
        let mix = world.mix();
        let sides = mix
            .links
            .iter()
            .filter(|link| link.input == Input::Sidechain);
        sides.count()
    };
    assert_eq!(sides(&world), 1);
    world.printed("_G.duck.SideChain = _G.music");
    // What goes into a compressor is heard before it, so that is no ring.
    assert_eq!(sides(&world), 1);
    world.printed(
        "local inner = Instance.new('SoundGroup', _G.music) inner.Parent = _G.music.Parent _G.music.Parent = inner _G.duck.SideChain = inner",
    );
    assert_eq!(sides(&world), 0);
}

#[test]
fn the_reverb_of_the_place_is_on_every_sound_but_local_ones() {
    let world = World::new();
    world
        .sound("game:GetService('SoundService').AmbientReverb = Enum.ReverbType.Cave sound:Play()");
    assert!(matches!(effects(&world)[..], [Effect::Reverb(room)] if room.decay == 2.9));
    world.sound("sound:Stop() sound.Looped = true game:GetService('SoundService'):PlayLocalSound(sound) print(sound.Playing)");
    assert_eq!(world.inner.lines(), ["false"]);
    world.seconds(0.1);
    let (node, voice) = world.voice();
    assert!(!voice.looped && voice.volume == 0.8);
    assert_eq!(links_from(&world.mix(), node).len(), 1);
    assert!(effects(&world).is_empty());
    world.seconds(10.0);
    assert_eq!(world.mix().voices().count(), 0);
    world.inner.refuses(&[(
        "game:GetService('SoundService'):PlayLocalSound(workspace)",
        "SoundService:PlayLocalSound expects a Sound object.",
    )]);
}

#[test]
fn a_group_with_an_echo_stays_when_its_sound_has_ended() {
    let world = World::new();
    world.sound(
        r#"
        local group = Instance.new("SoundGroup", game:GetService("SoundService"))
        Instance.new("EchoSoundEffect", group)
        sound.SoundGroup = group
        sound:Play()
        "#,
    );
    let echoes = |world: &World| {
        let nodes = world.mix().nodes;
        let echoes = nodes
            .iter()
            .find(|node| matches!(node.kind, Kind::Effect { .. }));
        echoes.map(|node| node.id)
    };
    let first = echoes(&world);
    assert!(first.is_some());
    world.sound("sound:Stop()");
    assert_eq!(echoes(&world), first);
}
