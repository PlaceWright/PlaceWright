//! `VideoPlayer` and `VideoDisplay` as scripts see them. What is expected was seen in
//! Studio, with a video of its reference page.

use placewright_core::video::Facts;
use placewright_script::VideoLoaded;
use placewright_sound::{Command, Mix};

use crate::support::{self, STEP};

/// A video of ten seconds and one of five, and one that cannot be had.
const LONG: &str = "rbxassetid://60";
const SHORT: &str = "rbxassetid://61";
const NONE: &str = "rbxassetid://62";

/// Makes `v`, a player of the long video that prints what becomes of it, and `st`, which
/// prints how it is.
const TOOLS: &str = r##"
    local function st(label)
        local len = math.round(v.TimeLength * 10) / 10
        print(label, v.IsPlaying, v.IsLoaded, math.round(v.TimePosition * 10) / 10, len)
    end
    local function told(v)
        for _, name in {"IsPlaying", "TimePosition", "TimeLength", "Resolution", "IsLoaded"} do
            v:GetPropertyChangedSignal(name):Connect(function() print("chg", name, v[name]) end)
        end
        v.DidEnd:Connect(function(...) print("DidEnd", v.IsPlaying, select("#", ...)) end)
        v.DidLoop:Connect(function(...) print("DidLoop", select("#", ...)) end)
        v.PlayFailed:Connect(function(why) print("PlayFailed", why) end)
    end
"##;

struct World {
    inner: support::World,
}

impl World {
    fn new() -> World {
        let inner = support::World::real_with("Immediate");
        inner.runtime.hear_sounds();
        World { inner }
    }

    /// One with `v` in the workspace.
    fn with_player() -> World {
        let world = World::new();
        world.run(&format!(
            r#"local v = Instance.new("VideoPlayer")
            v.VideoContent = Content.fromUri("{LONG}")
            v.Parent = workspace"#
        ));
        world
    }

    #[track_caller]
    fn run(&self, source: &str) -> Vec<String> {
        self.inner.printed(source)
    }

    /// Runs a script that has the tools and `v`.
    #[track_caller]
    fn v(&self, source: &str) -> Vec<String> {
        self.run(&format!(
            "local v = workspace:FindFirstChildOfClass('VideoPlayer')\n{TOOLS}\n{source}"
        ))
    }

    /// Lets time pass, as a host does, with what the scripts print meanwhile.
    fn seconds(&self, seconds: f64) -> Vec<String> {
        self.inner.clear();
        for _ in 0..(seconds / STEP).round() as usize {
            self.inner.steps(1);
            self.inner.runtime.play_videos(STEP, &mut |content| {
                let seconds = match content {
                    LONG => 10.0,
                    SHORT => 5.0,
                    _ => return Some(Err(())),
                };
                Some(Ok(Facts {
                    seconds,
                    size: [320, 180],
                    sounds: content == LONG,
                }))
            });
        }
        self.inner.steps(1);
        self.inner.assert_no_errors();
        let lines = self.inner.lines();
        self.inner.clear();
        lines
    }

    fn mix(&self) -> Mix {
        let commands = self.inner.runtime.take_sound_commands();
        let mut mixes = commands.into_iter().filter_map(|command| match command {
            Command::Mix(mix) => Some(mix),
            _ => None,
        });
        mixes.next_back().expect("the mix is another")
    }
}

#[test]
fn what_a_new_one_says_and_what_it_can_be_set_to() {
    let world = World::new();
    let printed = world.run(
        r#"local v, d = Instance.new("VideoPlayer"), Instance.new("VideoDisplay")
        print(v.IsLoaded, v.IsPlaying, v.Looping, v.PlaybackSpeed, v.Resolution, v.TimeLength, v.TimePosition, v.Volume)
        for _, to in {-1, 0.5, 2, 20, 0/0} do
            v.PlaybackSpeed = to v.Volume = to v.TimePosition = to
            print(v.PlaybackSpeed, v.Volume, v.TimePosition)
        end
        d.VideoTransparency = 5
        print(d.VideoTransparency, d.ScaleType, d.ResampleMode, d.VideoRectSize, d.TileSize)
        print(#v:GetInputPins(), v:GetOutputPins()[1], d:GetInputPins()[1], #d:GetOutputPins())
        for _, name in {"IsPlaying", "VideoContent"} do
            local _, why = pcall(function() v[name] = "rbxassetid://1" end)
            print((tostring(why):gsub("^test:%d+: ", "")))
        end
        for _, name in {"PlayingReplicating", "AutoPlayInStudio", "Playing", "MaximumResolution", "InternalVideoUsage"} do
            local _, why = pcall(function() return v[name] end)
            print((tostring(why):gsub("^test:%d+: ", "")))
        end
        print(pcall(v.LoadAsync, v))"#,
    );
    assert_eq!(
        printed,
        [
            "false false false 1 0, 0 0 0 1",
            "0 0 -1",
            "0.5 0.5 0.5",
            "1 2 2",
            "1 3 20",
            "1 3 nan",
            "1 Enum.ScaleType.Stretch Enum.ResamplerMode.Default 0, 0 {1, 0}, {1, 0}",
            "0 Output Input 0",
            "Unable to assign property IsPlaying. Property is read only",
            "Unable to assign property VideoContent. Content expected, got string",
            "PlayingReplicating is not a valid member of VideoPlayer \"VideoPlayer\"",
            "AutoPlayInStudio is not a valid member of VideoPlayer \"VideoPlayer\"",
            "Playing is not a valid member of VideoPlayer \"VideoPlayer\"",
            "The current thread cannot read 'MaximumResolution' (lacking capability InternalTest)",
            "The current thread cannot read 'InternalVideoUsage' (lacking capability InternalTest)",
            "false loadAsync cannot be called from VideoPlayer which is not in a DataModel",
        ]
    );
}

#[test]
fn it_loads_when_it_is_played_pauses_where_it_is_and_ends() {
    let world = World::with_player();
    assert_eq!(world.seconds(0.5), [""; 0], "it loads nothing by itself");
    let printed = world.v("told(v) v:Play() st('play') v:Play()");
    assert_eq!(printed, ["chg IsPlaying true", "play true false 0 0"]);
    assert_eq!(
        world.seconds(STEP),
        [
            "chg Resolution 320, 180",
            "chg TimeLength 10",
            "chg IsLoaded true"
        ]
    );
    assert_eq!(world.seconds(1.0), [""; 0], "nobody is told of the time");
    assert_eq!(world.v("st('on')"), ["on true true 1 10"]);
    assert_eq!(
        world.v("v:Pause() st('paused')"),
        ["chg IsPlaying false", "paused false true 1 10"]
    );
    world.seconds(1.0);
    assert_eq!(
        world.v("st('still') v.TimePosition = 9.5 v:Play()"),
        [
            "still false true 1 10",
            "chg TimePosition 9.5",
            "chg IsPlaying true"
        ]
    );
    assert_eq!(
        world.seconds(1.0),
        ["chg IsPlaying false", "DidEnd false 0"]
    );
    assert_eq!(world.v("st('end')"), ["end false true 10 10"]);
    // Played again it is at its end still.
    assert_eq!(world.v("v:Play()"), ["chg IsPlaying true"]);
    assert_eq!(
        world.seconds(0.5),
        ["chg IsPlaying false", "DidEnd false 0"]
    );
    world.v("v.TimePosition = -2 v:Play()");
    world.seconds(1.0);
    assert_eq!(
        world.v("st('from before its start')"),
        ["from before its start true true 1 10"]
    );
}

#[test]
fn it_goes_round_and_as_fast_as_it_is_told() {
    let world = World::with_player();
    world.v("told(v) v.Looping = true v.TimePosition = 9 v:Play()");
    world.seconds(0.5);
    assert_eq!(world.seconds(1.0), ["DidLoop 0"]);
    assert_eq!(world.v("st('round')"), ["round true true 0.5 10"]);
    world.v("v.TimePosition = 50");
    assert_eq!(world.seconds(0.5), ["DidLoop 0"]);
    world.v("v.TimePosition = 1 v.PlaybackSpeed = 0.5");
    world.seconds(1.0);
    assert_eq!(
        world.v("st('half') v.PlaybackSpeed = 0"),
        ["half true true 1.5 10"]
    );
    world.seconds(1.0);
    assert_eq!(world.v("st('none')"), ["none true true 1.5 10"]);
}

#[test]
fn unload_and_another_video_stop_it() {
    let world = World::with_player();
    world.v("v:Play()");
    world.seconds(2.0);
    assert_eq!(
        world.v("told(v) v:Unload() st('gone')"),
        [
            "chg IsPlaying false",
            "chg TimePosition 0",
            "chg TimeLength 0",
            "chg Resolution 0, 0",
            "gone false false 0 0"
        ]
    );
    assert_eq!(world.seconds(0.5), [""; 0]);
    world.v("v.TimePosition = 2 v:Play()");
    world.seconds(1.0);
    assert_eq!(world.v("st('back')"), ["back true true 3 10"]);
    // The same video again is no other.
    let same = format!("v.VideoContent = Content.fromUri('{LONG}') st('same')");
    assert_eq!(world.v(&same), ["same true true 3 10"]);
    let other = format!("v.VideoContent = Content.fromUri('{SHORT}') st('other')");
    assert_eq!(
        world.v(&other),
        [
            "chg IsPlaying false",
            "chg TimeLength 0",
            "chg Resolution 0, 0",
            "other false false 3 0"
        ]
    );
    assert_eq!(world.seconds(0.5), [""; 0], "it is not loaded by itself");
    // While it loads to be played, the one it names last is played.
    let last = format!("v:Play() v.VideoContent = Content.fromUri('{LONG}')");
    world.v(&last);
    world.seconds(1.0);
    assert_eq!(world.v("st('last')"), ["last true true 4 10"]);
}

#[test]
fn load_async_says_what_came_of_it() {
    let world = World::with_player();
    let printed = world.v(
        "task.spawn(function() print('first', v:LoadAsync()) st('loaded') print('again', v:LoadAsync()) end)
        print('second', v:LoadAsync())",
    );
    assert_eq!(printed, [""; 0]);
    assert_eq!(
        world.seconds(0.1),
        [
            "second Enum.AssetFetchStatus.Loading",
            "first Enum.AssetFetchStatus.Success",
            "loaded false true 0 10",
            "again Enum.AssetFetchStatus.Success"
        ]
    );
    let none = format!(
        "told(v) v.VideoContent = Content.none print(v:LoadAsync())
        v.VideoContent = Content.fromUri('{NONE}') print(v:LoadAsync())"
    );
    let printed = world.v(&none);
    assert_eq!(printed[..2], ["chg TimeLength 0", "chg Resolution 0, 0"]);
    let printed = world.seconds(0.2);
    assert_eq!(
        printed,
        [
            "Enum.AssetFetchStatus.Failure",
            "PlayFailed Enum.AssetFetchStatus.Failure",
            "Enum.AssetFetchStatus.Failure"
        ]
    );
    // One that cannot be had says so and is still to be played, as the next it names is.
    assert_eq!(world.v("v:Play()"), ["chg IsPlaying true"]);
    assert_eq!(
        world.seconds(0.5),
        ["PlayFailed Enum.AssetFetchStatus.Failure"]
    );
    world.v(&format!("v.VideoContent = Content.fromUri('{SHORT}')"));
    world.seconds(1.0);
    assert_eq!(world.v("st('next')"), ["next true true 1 5"]);
    // Paused before it came it is not loaded.
    world.v("v:Unload() v:Play() v:Pause()");
    world.seconds(0.5);
    assert_eq!(world.v("st('not')"), ["not false false 0 0"]);
}

#[test]
fn a_copy_stands_still_where_the_first_is() {
    let world = World::with_player();
    world.v("v:Play()");
    world.seconds(1.0);
    let printed = world.v("v = v:Clone() st('copy')");
    assert_eq!(printed, ["copy false false 1 0"]);
}

#[test]
fn out_of_the_game_it_goes_on_and_says_so_when_it_is_back() {
    let world = World::with_player();
    world.v("told(v) v:Play()");
    world.seconds(1.0);
    world.run("_G.v = workspace:FindFirstChildOfClass('VideoPlayer') _G.v.Parent = nil");
    world.seconds(2.0);
    let printed = world.run("print(math.round(_G.v.TimePosition)) _G.v.Parent = workspace");
    assert_eq!(printed, ["1"]);
    world.seconds(0.1);
    assert_eq!(world.v("print(math.round(v.TimePosition))"), ["3"]);
}

const WIRES: &str = r#"
    local function wire(from, to)
        local made = Instance.new("Wire")
        made.SourceInstance, made.TargetInstance = from, to
        made.Parent = workspace
        return made
    end
    local function new(class)
        local made = Instance.new(class)
        made.Parent = workspace
        return made
    end
"#;

#[test]
fn a_wire_carries_pictures_to_displays_and_sound_to_the_rest() {
    let world = World::with_player();
    let mut printed = world.v(&format!(
        r#"{WIRES}
        local d = new("VideoDisplay")
        for name, end_ in {{P = v, D = d}} do
            end_.WiringChanged:Connect(function(on, pin, wire, other) print(name, on, pin, wire.ClassName, other.ClassName) end)
        end
        local w = wire(v, d)
        print(w.Connected, #v:GetConnectedWires("Output"), d:GetConnectedWires("Input")[1] == w)
        for _, pair in {{{{"AudioPlayer", "VideoDisplay"}}, {{"AudioListener", "VideoDisplay"}}, {{"VideoPlayer", "AudioPlayer"}},
            {{"VideoPlayer", "AudioAnalyzer"}}, {{"VideoPlayer", "AudioEmitter"}}, {{"VideoDisplay", "AudioFader"}}}} do
            print(pair[1], pair[2], wire(new(pair[1]), new(pair[2])).Connected)
        end
        print(wire(new("VideoPlayer"), d).Connected, #d:GetConnectedWires("Input"))
        w:Destroy()"#
    ));
    printed.extend(world.seconds(0.1));
    assert!(printed.contains(&"true 1 true".to_owned()), "{printed:?}");
    for (pair, joins) in [
        ("AudioPlayer VideoDisplay", false),
        ("AudioListener VideoDisplay", false),
        ("VideoPlayer AudioPlayer", false),
        ("VideoPlayer AudioAnalyzer", true),
        ("VideoPlayer AudioEmitter", true),
        ("VideoDisplay AudioFader", false),
    ] {
        assert!(printed.contains(&format!("{pair} {joins}")), "{pair}");
    }
    for line in [
        "P true Output Wire VideoDisplay",
        "D true Input Wire VideoPlayer",
        "true 2",
        "P false Output Wire VideoDisplay",
        "D false Input Wire VideoPlayer",
    ] {
        assert!(printed.contains(&line.to_owned()), "no {line}: {printed:?}");
    }
}

#[test]
fn a_display_shows_the_player_wired_to_it_last() {
    let world = World::new();
    world.run(&format!(
        r#"{WIRES}
        _G.d, _G.a, _G.b = new("VideoDisplay"), new("VideoPlayer"), new("VideoPlayer")
        _G.a.Name, _G.b.Name = "a", "b"
        _G.first, _G.second = wire(_G.a, _G.d), wire(_G.b, _G.d)"#
    ));
    let shown = |source: &str| {
        world.run(source);
        let shown = world.inner.runtime.video_displays().into_values().next();
        let model = world.inner.runtime.model().borrow();
        shown.map(|player| model.name(player).unwrap().to_string())
    };
    assert_eq!(shown("").as_deref(), Some("b"));
    let again = "_G.first.Parent = nil _G.first.Parent = workspace";
    assert_eq!(shown(again).as_deref(), Some("a"));
    assert_eq!(shown("_G.first:Destroy()").as_deref(), Some("b"));
    assert_eq!(shown("_G.second:Destroy()"), None);
}

#[test]
fn what_it_is_wired_to_hears_it_and_nobody_hears_one_that_is_not() {
    let world = World::with_player();
    world.v("v.Volume = 2 v.PlaybackSpeed = 0.5 v.TimePosition = 1 v:Play()");
    world.seconds(1.0);
    assert!(world.inner.runtime.take_sound_commands().is_empty());
    world.v(&format!(
        "{WIRES} local fader = new('AudioFader') wire(v, fader) wire(fader, new('AudioDeviceOutput'))"
    ));
    let mix = world.mix();
    let voices: Vec<_> = mix.voices().collect();
    let [(node, voice)] = &voices[..] else {
        panic!("{mix:?}");
    };
    assert_eq!(voice.content, format!("video {LONG}"));
    assert_eq!((voice.volume, voice.speed, voice.from), (2.0, 0.5, 1.0));
    assert!(mix.links.iter().any(|link| link.from == *node));
    let cue = voice.cue;
    world.v("v.TimePosition = 3");
    let mix = world.mix();
    let (_, voice) = mix.voices().next().unwrap();
    assert!(voice.cue != cue && voice.from == 3.0, "{voice:?}");
    world.v("v:Pause()");
    assert_eq!(world.mix().voices().count(), 0);
}

#[test]
fn the_host_hears_what_is_loaded_and_where_in_it_each_is() {
    let world = World::with_player();
    world.v("v:Play()");
    world.seconds(0.5);
    let loaded = world.inner.runtime.videos();
    let [VideoLoaded {
        content,
        at: Some(at),
        ..
    }] = &loaded[..]
    else {
        panic!("{loaded:?}");
    };
    assert!(**content == *LONG && (0.4..0.55).contains(at), "{at}");
    world.v("v:Unload()");
    assert!(world.inner.runtime.videos().is_empty());
}
