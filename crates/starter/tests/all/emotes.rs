//! The emotes of the animation script, and the rest of what a game finds in it.

use crate::support::{place, World};
use placewright_core::{DataModel, Value};
use placewright_rig::Clip;
use placewright_script::Key;
use placewright_starter::defaults::Wanted;

/// What `PlayEmote` answers: how many values, and what they are.
fn play(world: &World, emote: &str) -> Vec<String> {
    world.eval(&format!(
        r#"
        local animate = game.Players.LocalPlayer.Character.Animate
        local answer = table.pack(animate.PlayEmote:Invoke({emote}))
        local track = answer[2]
        print(answer.n, answer[1], typeof(track) == "Instance" and track.ClassName)
        "#
    ))
}

/// The ends of the ids that play, sorted.
fn ids(world: &World) -> Vec<String> {
    let mut ids = world.eval(
        r#"
        for _, track in game.Players.LocalPlayer.Character.Humanoid:GetPlayingAnimationTracks() do
            if track.IsPlaying then print((string.gsub(track.Animation.AnimationId, "^.*animations/", ""))) end
        end
        "#,
    );
    ids.sort();
    ids
}

fn move_at(world: &World, speed: f64) {
    world.eval(&format!(
        "game.Players.LocalPlayer.Character.Humanoid.WalkSpeed = {speed}"
    ));
    world.key(Key::W, true);
    world.frames(20);
}

const PLAYS: &str = "2 true AnimationTrack";

/// A place whose characters have six parts.
fn classic() -> DataModel {
    let mut model = place();
    let starter = model.service("StarterPlayer").unwrap();
    let rig = placewright_rig::bundled::classic_rig().unwrap();
    let character = rig.build(&mut model).unwrap();
    let name = Value::string("StarterCharacter");
    model.set(character, "Name", name).unwrap();
    model.set_parent(character, Some(starter)).unwrap();
    model
}

#[test]
fn a_game_finds_in_the_script_what_it_finds_on_roblox() {
    let world = World::new();
    let found = world.eval(
        r#"
        local lines = {}
        for _, holder in game.Players.LocalPlayer.Character.Animate:GetChildren() do
            local held = {}
            for _, animation in holder:GetChildren() do
                local weight = animation:FindFirstChild("Weight")
                table.insert(held, animation.Name .. if weight then " " .. weight.Value else "")
            end
            table.insert(lines, `{holder.ClassName} {holder.Name}: {table.concat(held, ", ")}`)
        end
        table.sort(lines)
        for _, line in lines do print(line) end
        "#,
    );
    assert_eq!(
        found,
        [
            "BindableFunction PlayEmote: ",
            "NumberValue ScaleDampeningPercent: ",
            "StringValue cheer: CheerAnim",
            "StringValue climb: ClimbAnim",
            "StringValue dance2: Animation1 10, Animation2 10, Animation3 10",
            "StringValue dance3: Animation1 10, Animation2 10, Animation3 10",
            "StringValue dance: Animation1 10, Animation2 10, Animation3 10",
            "StringValue fall: FallAnim",
            "StringValue idle: Animation1 9, Animation2 1",
            "StringValue jump: JumpAnim",
            "StringValue laugh: LaughAnim",
            "StringValue mood: Animation1",
            "StringValue point: PointAnim",
            "StringValue pose: RthroIdlePose 0",
            "StringValue run: RunAnim",
            "StringValue sit: SitAnim",
            "StringValue swim: Swim",
            "StringValue swimidle: SwimIdle",
            "StringValue toollunge: ToolLungeAnim",
            "StringValue toolnone: ToolNoneAnim",
            "StringValue toolslash: ToolSlashAnim",
            "StringValue walk: WalkAnim",
            "StringValue wave: WaveAnim",
        ]
    );
}

#[test]
fn an_emote_plays_in_place_of_the_idle_and_gives_way_to_it_once_over() {
    let world = World::new();
    world.frames(30);
    for (name, seconds) in [
        ("wave", 1.9),
        ("point", 1.6),
        ("laugh", 2.4),
        ("cheer", 2.0),
    ] {
        assert_eq!(play(&world, &format!("'{name}'")), [PLAYS]);
        assert_eq!(ids(&world), [name]);
        world.frames((seconds * 60.0) as usize - 10);
        assert_eq!(ids(&world), [name]);
        world.frames(20);
        assert_eq!(ids(&world), ["idle"]);
    }
    for name in ["dance", "dance2", "dance3"] {
        assert_eq!(play(&world, &format!("'{name}'")), [PLAYS]);
        world.frames(300);
        assert_eq!(ids(&world), [name], "a dance goes on");
    }
    // Under what a game plays, as all that the body does.
    let priorities = world.eval(
        "for _, track in game.Players.LocalPlayer.Character.Humanoid:GetPlayingAnimationTracks() do
            if track.IsPlaying then print(track.Priority.Name) end
        end",
    );
    assert_eq!(priorities, ["Core"]);
}

#[test]
fn what_is_no_emote_is_answered_so_and_changes_nothing() {
    let world = World::new();
    world.frames(30);
    for given in [
        "'idle'",
        "'Dance'",
        "'dance1'",
        "'none'",
        "5",
        "true",
        "nil",
        "workspace",
    ] {
        assert_eq!(play(&world, given), ["1 false false"], "{given}");
    }
    assert_eq!(ids(&world), ["idle"]);
}

#[test]
fn a_game_plays_an_animation_of_its_own_by_play_emote() {
    let world = World::new();
    for (id, looped) in [(71, true), (72, false)] {
        let mut clip = Clip::empty("own");
        (clip.looped, clip.length) = (looped, 1.0);
        world
            .runtime
            .add_animation(&format!("rbxassetid://{id}"), clip);
    }
    world.frames(30);
    let own = |id: u32| {
        world.eval(&format!(
            "local own = Instance.new('Animation')
            own.Name, own.AnimationId = 'Spin', 'rbxassetid://{id}'
            print(game.Players.LocalPlayer.Character.Animate.PlayEmote:Invoke(own))"
        ))
    };
    assert_eq!(own(71), ["true Spin"]);
    world.frames(150);
    assert_eq!(ids(&world), ["rbxassetid://71"], "a looped one goes on");
    assert_eq!(own(72), ["true Spin"]);
    world.frames(30);
    assert_eq!(ids(&world), ["rbxassetid://72"]);
    world.frames(50);
    assert_eq!(ids(&world), ["idle"]);
}

#[test]
fn an_emote_ends_when_the_character_walks_jumps_or_sits() {
    let world = World::new();
    world.frames(30);
    play(&world, "'dance'");
    move_at(&world, 0.6);
    assert_eq!(ids(&world), ["dance"], "it hardly moves");
    move_at(&world, 1.0);
    assert_eq!(ids(&world), ["walk"]);
    // No answer at all while it does not stand.
    assert_eq!(play(&world, "'dance'"), ["0 nil false"]);
    assert_eq!(play(&world, "'none'"), ["0 nil false"]);
    world.key(Key::W, false);
    world.frames(30);
    assert_eq!(ids(&world), ["idle"], "the emote does not come back");

    play(&world, "'dance'");
    world.key(Key::Space, true);
    world.frames(3);
    world.key(Key::Space, false);
    assert_eq!(ids(&world), ["jump"]);
    assert_eq!(play(&world, "'dance'"), ["0 nil false"]);
    world.frames(90);
    assert_eq!(ids(&world), ["idle"]);

    play(&world, "'dance'");
    world.eval("game.Players.LocalPlayer.Character.Humanoid.Sit = true");
    world.frames(10);
    assert_eq!(ids(&world), ["sit"]);
    assert_eq!(play(&world, "'dance'"), ["0 nil false"]);
}

#[test]
fn a_script_that_stops_an_emote_leaves_the_character_still() {
    let world = World::new();
    world.frames(30);
    world.eval(
        "local _, track = game.Players.LocalPlayer.Character.Animate.PlayEmote:Invoke('wave')
        task.wait(0.2)
        track:Stop()",
    );
    world.frames(60);
    assert_eq!(ids(&world), [""; 0]);
    assert_eq!(play(&world, "'wave'"), [PLAYS]);
    world.frames(130);
    assert_eq!(ids(&world), ["idle"]);
}

#[test]
fn another_animation_for_a_dance_comes_in_as_it_goes_round() {
    let world = World::new();
    world.frames(30);
    play(&world, "'dance'");
    world.frames(30);
    let swap = |to: &str| {
        world.eval(&format!(
            "for _, animation in game.Players.LocalPlayer.Character.Animate.dance:GetChildren() do
                animation.AnimationId = 'placewright://animations/{to}'
            end"
        ));
    };
    let long = || {
        world.eval(
            "for _, track in game.Players.LocalPlayer.Character.Humanoid:GetPlayingAnimationTracks() do
                if track.IsPlaying then print(track.Length) end
            end",
        )
    };
    swap("dance3");
    world.frames(30);
    assert_eq!(long(), ["1.6"], "not at once");
    world.frames(60);
    assert_eq!(long(), ["1.2"]);
    swap("wave");
    play(&world, "'dance'");
    world.frames(240);
    assert_eq!(
        ids(&world),
        ["wave"],
        "one that is not looped is played again"
    );
    world.eval("game.Players.LocalPlayer.Character.Animate.dance:ClearAllChildren()");
    world.frames(150);
    assert_eq!(play(&world, "'dance'"), ["1 false false"]);
}

#[test]
fn a_body_of_six_parts_has_its_own_names_for_the_dances() {
    let world = World::over(classic(), Wanted::ALL);
    world.frames(30);
    for (name, clip) in [
        ("dance1", "dance"),
        ("dance2", "dance2"),
        ("dance3", "dance3"),
        ("wave", "wave"),
        ("cheer", "cheer"),
        ("laugh", "laugh"),
        ("point", "point"),
    ] {
        assert_eq!(play(&world, &format!("'{name}'")), [PLAYS]);
        assert_eq!(ids(&world), [format!("classic/{clip}")]);
        world.frames(5);
    }
    assert_eq!(play(&world, "'dance'"), ["1 false false"]);
    assert_eq!(play(&world, "Instance.new('Animation')"), ["1 false false"]);
    play(&world, "'dance1'");
    move_at(&world, 1.0);
    assert_eq!(ids(&world), ["classic/walk"]);
}

/// The speed of the walk, in hundredths.
fn rate(world: &World) -> i32 {
    world.frames(30);
    world.eval(
        "for _, track in game.Players.LocalPlayer.Character.Humanoid:GetPlayingAnimationTracks() do
            if track.Animation.Name == 'WalkAnim' then print(math.round(track.Speed * 100)) end
        end",
    )[0]
    .parse()
    .unwrap()
}

#[test]
fn a_taller_character_steps_more_slowly_as_far_as_the_script_says() {
    let world = World::new();
    world.frames(30);
    world.key(Key::W, true);
    assert_eq!(rate(&world), 100);
    let set = |what: &str| {
        world.eval(&format!(
            "local character = game.Players.LocalPlayer.Character
            local humanoid, dampening = character.Humanoid, character.Animate.ScaleDampeningPercent
            {what}"
        ));
        // It is told how fast it goes as it starts.
        world.key(Key::W, false);
        world.frames(30);
        world.key(Key::W, true);
    };
    set("humanoid.HipHeight *= 2");
    assert_eq!(rate(&world), 50);
    set("dampening.Value = 0.5");
    assert_eq!(rate(&world), 67);
    set("humanoid.AutomaticScalingEnabled = false");
    assert_eq!(rate(&world), 100);
}

#[test]
fn a_tool_has_the_arm_swing_and_then_hold_it_out_again() {
    let world = World::new();
    world.frames(30);
    world.eval(
        r#"
        local tool = Instance.new("Tool")
        tool.Name = "Sword"
        local handle = Instance.new("Part")
        handle.Name, handle.Massless, handle.Parent = "Handle", true, tool
        tool.Parent = game.Players.LocalPlayer.Character
        "#,
    );
    world.frames(10);
    let ask = |what: &str| {
        world.eval(&format!(
            "local asked = Instance.new('StringValue')
            asked.Name, asked.Value = 'toolanim', '{what}'
            asked.Parent = game.Players.LocalPlayer.Character.Sword"
        ));
        world.frames(3);
        let left = "print(game.Players.LocalPlayer.Character.Sword:FindFirstChild('toolanim'))";
        assert_eq!(world.eval(left), ["nil"]);
    };
    for (what, clip, frames) in [("Slash", "toolslash", 21), ("Lunge", "toollunge", 18)] {
        ask(what);
        assert_eq!(ids(&world), ["idle", clip]);
        world.frames(frames);
        assert_eq!(ids(&world), ["idle", "toolnone"]);
    }
    ask("None");
    assert_eq!(ids(&world), ["idle", "toolnone"]);
}
