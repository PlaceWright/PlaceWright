//! `VideoPlayer`s on a client and a server: what the displays wired to one show, what of
//! it is heard, and what a server's does on the clients. The clip is half a second each of
//! red, green and blue, with a tone.

use std::cell::RefCell;

use placewright_client::video::Job;
use placewright_core::video::{name_of, Pictures};
use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_simulation::sounds::SoundLengths;
use placewright_sound::{mix, Recording};

use super::sound::sounds;
use super::videos::videos_with;
use super::*;

const CLIP: &str = "rbxassetid://60";
const COLOURS: &[u8] = include_bytes!("../../../video/tests/clips/colours.webm");

/// Makes a player in `game.Workspace` or an interface, with displays and wires.
const MAKE: &str = "
    local function make(class, parent, name)
        local one = Instance.new(class)
        one.Name = name or class
        one.Parent = parent
        return one
    end
    local function wire(from, to)
        local wire = Instance.new('Wire')
        wire.SourceInstance, wire.TargetInstance = from, to
        wire.Parent = to
        return wire
    end
    local function told(video)
        video.DidEnd:Connect(function() print('video end') end)
        video.DidLoop:Connect(function() print('video loop') end)
        video.PlayFailed:Connect(function(why) print('video failed', why.Name) end)
    end
";

/// What a client's script begins with, to find what `Screen::open` made.
const FIND: &str = "
    local gui = game.Players.LocalPlayer.PlayerGui.Films
    local video = gui.VideoPlayer
";

struct Screen {
    pair: Pair,
    recording: Recording,
}

impl Screen {
    fn new() -> Screen {
        Screen::on(Pair::new())
    }

    fn on(mut pair: Pair) -> Screen {
        pair.join();
        let recording = Recording::new();
        pair.client.set_sounds(sounds(&recording));
        pair.client.set_videos(videos_with(CLIP, COLOURS));
        pair.client.start_scripts(Wanted::ALL).unwrap();
        pair.frames(2);
        Screen { pair, recording }
    }

    /// A client with a player of the clip and the displays `A` and `B`, both wired to it.
    fn open() -> Screen {
        let mut screen = Screen::new();
        screen.does(&format!(
            "{MAKE}
            local gui = make('ScreenGui', game.Players.LocalPlayer.PlayerGui, 'Films')
            local video = make('VideoPlayer', gui)
            told(video)
            video.VideoContent = Content.fromUri('{CLIP}')
            wire(video, make('VideoDisplay', gui, 'A'))
            wire(video, make('VideoDisplay', gui, 'B'))"
        ));
        screen
    }

    /// Runs a script on the client.
    fn does(&mut self, source: &str) {
        self.pair.client.runtime.run_source("client", source);
    }

    /// Runs a script that has `gui` and `video`.
    fn video(&mut self, source: &str) {
        self.does(&format!("{MAKE}{FIND}{source}"));
    }

    fn load(&mut self) {
        self.video("video:LoadAsync() print('video loaded')");
        for _ in 0..50 {
            self.pair.frames(1);
            if self.told() == ["video loaded"] {
                self.pair.frames(1);
                return;
            }
        }
        panic!("the video never came");
    }

    fn seconds(&mut self, seconds: f64) {
        self.pair.frames((seconds * 60.0).round() as usize);
    }

    /// What the client's scripts said of the video since this was last asked.
    fn told(&self) -> Vec<String> {
        let told = lines_of(&self.pair.printed(), &["video"]);
        self.pair.output.borrow_mut().clear();
        told
    }

    /// The colour in the middle of what a display of the interface shows.
    fn colour(&self, display: &str) -> Option<char> {
        self.colour_at(&format!("Players.Ada.PlayerGui.Films.{display}"))
    }

    fn colour_at(&self, path: &str) -> Option<char> {
        let model = self.pair.client.runtime.model().borrow();
        let display = find(&model, path).unwrap();
        let pictures = Pictures::of(&model);
        let (name, size) = pictures.on(display)?;
        assert_eq!(size, [64, 48]);
        let all = pictures.all();
        let (_, shown) = all.iter().find(|(player, _)| name_of(*player) == name)?;
        let at = (24 * 64 + 32) * 4;
        let most = (0..3).max_by_key(|channel| shown.rgba[at + channel])?;
        Some(['r', 'g', 'b'][most])
    }

    /// Where in the clip its sound goes on from and how loud and fast it is, if what the
    /// mix has of it leads to the player's ears.
    fn heard(&self) -> Option<(f64, f64, f64)> {
        let mix = self.recording.playing();
        let (id, voice) = mix
            .voices()
            .find(|(_, voice)| voice.content == format!("video {CLIP}"))?;
        let mut reached = vec![id];
        let mut next = 0;
        while let Some(from) = reached.get(next).copied() {
            next += 1;
            let links = mix.links.iter().filter(|link| link.from == from);
            reached.extend(links.map(|link| link.to));
        }
        let ears = |node: &&mix::Node| node.kind == mix::Kind::Output;
        let output = mix.nodes.iter().find(ears)?;
        if !reached.contains(&output.id) {
            return None;
        }
        Some((voice.from, voice.volume.into(), voice.speed))
    }

    fn time(&mut self) -> f64 {
        self.told();
        self.video("print('video', video.TimePosition)");
        let told = self.told();
        told[0].strip_prefix("video ").unwrap().parse().unwrap()
    }
}

/// The list a server has of how long the clip is.
fn lengths() -> SoundLengths {
    let mut pack = PackBuilder::new();
    pack.add(CLIP, Kind::Video, COLOURS.to_vec());
    placewright_native::sounds::list(&mut pack);
    let pack = pack
        .build(placewright_roles::BUILD_ID, Sides::SERVER)
        .unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("lengths", pack.folder());
    let folder = Location::Folder("lengths".to_owned());
    SoundLengths::new(Loader::new(Box::new(fetch), folder))
}

/// A server with a player of the clip on a part, wired to a display there.
fn with_television() -> Pair {
    let mut pair = Pair::new();
    pair.server.set_sounds(lengths());
    pair.on_server(&format!(
        "{MAKE}
        local gui = make('SurfaceGui', workspace.Baseplate, 'Screen')
        local video = make('VideoPlayer', gui)
        video.VideoContent = Content.fromUri('{CLIP}')
        wire(video, make('VideoDisplay', gui))
        told(video)"
    ));
    pair
}

const TELEVISION: &str = "local video = workspace.Baseplate.Screen.VideoPlayer\n";
const ITS_DISPLAY: &str = "Workspace.Baseplate.Screen.VideoDisplay";

#[test]
fn two_displays_show_one_player_which_is_decoded_once() {
    let mut screen = Screen::open();
    screen.pair.frames(5);
    assert_eq!(screen.colour("A"), None, "nothing loads it");
    let jobs: Rc<RefCell<Vec<Job>>> = Rc::default();
    let given = Rc::clone(&jobs);
    let mut videos = videos_with(CLIP, COLOURS);
    videos.set_runner(Box::new(move |job| given.borrow_mut().push(job)));
    screen.pair.client.set_videos(videos);
    let work = |screen: &mut Screen| {
        screen.pair.frames(1);
        let jobs = jobs.take();
        let count = jobs.len();
        jobs.into_iter().for_each(|job| job());
        count
    };
    screen.video("video:LoadAsync() print('video', video.Resolution, video.IsPlaying)");
    let mut all = 0;
    for _ in 0..50 {
        all += work(&mut screen);
    }
    assert_eq!(screen.told(), ["video 64, 48 false"]);
    assert_eq!(all, 2, "one to open it, and one for its first picture");
    assert_eq!(
        (screen.colour("A"), screen.colour("B")),
        (Some('r'), Some('r'))
    );
    screen.video("video:Play()");
    for _ in 0..45 {
        assert!(work(&mut screen) <= 1);
    }
    screen.pair.frames(1);
    assert_eq!(
        (screen.colour("A"), screen.colour("B")),
        (Some('g'), Some('g'))
    );
}

#[test]
fn a_player_goes_to_its_end_and_round() {
    let mut screen = Screen::open();
    screen.load();
    screen.video("video:Play()");
    screen.seconds(0.75);
    assert_eq!(screen.colour("A"), Some('g'));
    assert!((screen.time() - 0.75).abs() < 0.05);
    screen.seconds(1.0);
    assert_eq!(screen.told(), ["video end"]);
    assert_eq!(screen.colour("A"), Some('b'), "its last picture stays");
    assert!(screen.time() > 1.4);
    screen.video("video.Looping = true video.TimePosition = 1.2 video:Play()");
    screen.pair.frames(2);
    assert_eq!(screen.colour("B"), Some('b'));
    screen.seconds(0.6);
    assert_eq!(screen.told(), ["video loop"]);
    assert_eq!(screen.colour("B"), Some('r'));
}

#[test]
fn a_player_shows_where_a_script_sends_it() {
    let mut screen = Screen::open();
    screen.load();
    // Standing still, too.
    screen.video("video.TimePosition = 0.7");
    screen.pair.frames(2);
    assert_eq!((screen.colour("A"), screen.time()), (Some('g'), 0.7));
    screen.video("video:Play() video.TimePosition = 1.1");
    screen.pair.frames(3);
    assert_eq!(screen.colour("A"), Some('b'));
    screen.video("video:Pause() video.TimePosition = 0.1");
    screen.pair.frames(3);
    assert_eq!(screen.colour("A"), Some('r'));
    screen.video("video:Unload()");
    screen.pair.frames(2);
    assert_eq!((screen.colour("A"), screen.time()), (None, 0.0));
}

#[test]
fn a_video_that_cannot_be_had_is_told_of_once_and_shows_nothing() {
    let mut screen = Screen::open();
    screen.video(
        "video.VideoContent = Content.fromUri('rbxassetid://61')
        video:Play()",
    );
    screen.pair.frames(20);
    let printed = screen.pair.printed();
    let warned = printed.iter().filter(|line| line.contains("://61"));
    assert_eq!(warned.count(), 1, "{printed:?}");
    assert_eq!(screen.told(), ["video failed Failure"]);
    screen.video("print('video', video:LoadAsync().Name, video.IsLoaded)");
    screen.pair.frames(20);
    let printed = screen.pair.printed();
    assert!(!printed.iter().any(|line| line.contains("://61")));
    assert_eq!(
        screen.told(),
        ["video failed Failure", "video Failure false"]
    );
    assert_eq!(screen.colour("A"), None);
}

#[test]
fn a_display_shows_the_player_wired_last_and_nothing_once_cut() {
    let mut screen = Screen::open();
    screen.load();
    screen.video(&format!(
        "local other = make('VideoPlayer', gui, 'Other')
        other.VideoContent = Content.fromUri('{CLIP}')
        other.TimePosition = 1.2
        other:Play()
        other.PlaybackSpeed = 0
        wire(other, gui.A)"
    ));
    screen.pair.frames(10);
    assert_eq!(
        (screen.colour("A"), screen.colour("B")),
        (Some('b'), Some('r'))
    );
    screen.video("gui.Other:Unload()");
    screen.pair.frames(2);
    assert_eq!(screen.colour("A"), None, "the last wired has no picture");
    screen.video("gui.Other:Destroy()");
    screen.pair.frames(2);
    assert_eq!(screen.colour("A"), Some('r'));
    screen.video("gui.A.Wire:Destroy()");
    screen.pair.frames(2);
    assert_eq!((screen.colour("A"), screen.colour("B")), (None, Some('r')));
}

#[test]
fn what_no_display_shows_is_not_decoded_and_catches_up() {
    let mut screen = Screen::open();
    screen.video("gui.A.Visible = false gui.B.Visible = false");
    screen.load();
    screen.video("video:Play()");
    screen.seconds(0.7);
    assert_eq!(screen.colour("A"), None);
    screen.video("gui.A.Visible = true");
    screen.pair.frames(1);
    assert_eq!(screen.colour("A"), Some('g'));
}

#[test]
fn a_video_is_heard_only_through_its_wires() {
    let mut screen = Screen::open();
    screen.load();
    screen.video("video:Play()");
    screen.pair.frames(3);
    assert_eq!(screen.heard(), None, "a display is not heard");
    screen.video(
        "wire(video, make('AudioDeviceOutput', workspace, 'Ears'))
        video.Volume = 2
        video.PlaybackSpeed = 0.5",
    );
    screen.pair.frames(3);
    assert_eq!(screen.heard(), Some((0.0, 2.0, 0.5)));
    screen.video("video.TimePosition = 1");
    screen.pair.frames(2);
    assert_eq!(screen.heard(), Some((1.0, 2.0, 0.5)));
    screen.video("video:Pause()");
    screen.pair.frames(2);
    assert_eq!(screen.heard(), None);
    // From a part, to the ears of the camera.
    screen.video(
        "workspace.Ears.Wire:Destroy()
        wire(video, make('AudioEmitter', workspace.Baseplate))
        wire(make('AudioListener', workspace.CurrentCamera), workspace.Ears)
        video:Play()",
    );
    screen.pair.frames(3);
    assert!(screen.heard().is_some());
}

#[test]
fn a_client_does_what_the_server_does_to_a_player() {
    let mut screen = Screen::on(with_television());
    screen.does(&format!("{MAKE}{TELEVISION}told(video)"));
    screen.pair.frames(3);
    assert_eq!(screen.colour_at(ITS_DISPLAY), None);
    let does = |screen: &mut Screen, source: &str| {
        screen.pair.on_server(&format!("{TELEVISION}{source}"));
        screen.pair.frames(12);
    };
    let says = |screen: &mut Screen| {
        let what = "print('video', video.IsPlaying, video.IsLoaded, video.TimePosition > 0.5)";
        screen.does(&format!("{TELEVISION}{what}"));
        screen.told()
    };
    does(&mut screen, "video:Play()");
    assert_eq!(screen.colour_at(ITS_DISPLAY), Some('r'));
    assert_eq!(says(&mut screen), ["video true true false"]);
    does(&mut screen, "video.TimePosition = 0.6");
    assert_eq!(screen.colour_at(ITS_DISPLAY), Some('g'));
    assert_eq!(says(&mut screen), ["video true true true"]);
    does(&mut screen, "video:Pause()");
    assert_eq!(says(&mut screen), ["video false true true"]);
    // What a client does is its own, and a word that changes nothing is not passed on.
    screen.does(&format!("{TELEVISION}video:Play() video.TimePosition = 0"));
    does(&mut screen, "video:Pause()");
    assert_eq!(says(&mut screen), ["video true true false"]);
    // One the server lets go of stops at the start, and the client keeps its own.
    does(&mut screen, "video:Play() video:Unload()");
    assert_eq!(says(&mut screen), ["video false true false"]);
    assert_eq!(screen.colour_at(ITS_DISPLAY), Some('r'));
}

#[test]
fn each_side_comes_to_the_end_by_itself() {
    let mut screen = Screen::on(with_television());
    screen.does(&format!("{MAKE}{TELEVISION}told(video)"));
    screen.pair.on_server(&format!("{TELEVISION}video:Play()"));
    screen.pair.frames(20);
    // The client plays it over from the start, and is not stopped as the server's ends.
    screen.does(&format!("{TELEVISION}video.TimePosition = 0"));
    screen.pair.frames(80);
    assert_eq!(screen.pair.server_printed(), ["video end"]);
    assert_eq!(screen.told(), [""; 0]);
    screen.pair.frames(30);
    assert_eq!(screen.told(), ["video end"]);
}

#[test]
fn who_joins_late_sees_it_where_the_server_has_it() {
    let mut pair = with_television();
    pair.on_server(&format!("{TELEVISION}video.Looping = true video:Play()"));
    for _ in 0..125 {
        pair.server.pump_steps(1);
    }
    assert_eq!(pair.server_printed(), ["video loop"]);
    let mut screen = Screen::on(pair);
    screen.pair.frames(8);
    assert_eq!(screen.colour_at(ITS_DISPLAY), Some('g'));
    screen.does(&format!(
        "{TELEVISION}print('video', video.IsPlaying, video.TimePosition > 0.5, video.Looping)"
    ));
    assert_eq!(screen.told(), ["video true true true"]);
}

#[test]
fn a_frame_and_a_player_show_one_video_each_at_its_own_time() {
    let mut screen = Screen::open();
    screen.video(&format!(
        "local frame = make('VideoFrame', gui)
        frame.Video = '{CLIP}'
        frame:Play()
        frame.Playing = true"
    ));
    screen.seconds(0.7);
    screen.load();
    let of_frame = |screen: &Screen| {
        let model = screen.pair.client.runtime.model().borrow();
        let frame = find(&model, "Players.Ada.PlayerGui.Films.VideoFrame").unwrap();
        let shown = Pictures::of(&model).get(frame).unwrap();
        let at = (24 * 64 + 32) * 4;
        [0, 1].map(|channel| shown.rgba[at + channel])
    };
    let [red, green] = of_frame(&screen);
    assert!(green > red, "{red} {green}");
    assert_eq!(screen.colour("A"), Some('r'));
}
