//! Videos on a client: what a `VideoFrame` says of its video, its signals, its time, the
//! picture it shows, and what of it is heard and from where. The clip is half a second
//! each of red, green and blue, with a tone.

use std::cell::RefCell;

use placewright_client::video::Job;
use placewright_client::Videos;
use placewright_core::value::CFrame;
use placewright_core::video::{self, Pictures};
use placewright_core::{Listener, Signal};
use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_sound::mix::{self, Place, Voice};
use placewright_sound::Recording;

use super::sound::sounds;
use super::*;

const CLIP: &str = "rbxassetid://60";
const MISSING: &str = "rbxassetid://61";
const COLOURS: &[u8] = include_bytes!("../../../video/tests/clips/colours.webm");

fn videos() -> Videos {
    videos_with(CLIP, COLOURS)
}

/// The client's videos from a pack that holds one.
pub(super) fn videos_with(id: &str, clip: &[u8]) -> Videos {
    let mut pack = PackBuilder::new();
    pack.add(id, Kind::Video, clip.to_vec());
    let pack = pack
        .build(placewright_roles::BUILD_ID, Sides::CLIENT)
        .unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("videos", pack.folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("videos".to_owned()));
    Videos::new(loader)
}

struct Screen {
    pair: Pair,
    recording: Recording,
    video: InstanceId,
    /// Each signal of the video's, with what it gave.
    fired: Rc<RefCell<Vec<String>>>,
}

impl Screen {
    /// A client with a `VideoFrame` in an interface of the `class`, under `parent`.
    fn open(class: &str, parent: &str) -> Screen {
        let mut pair = Pair::new();
        pair.join();
        let recording = Recording::new();
        pair.client.set_sounds(sounds(&recording));
        pair.client.set_videos(videos());
        pair.client.start_scripts(Wanted::ALL).unwrap();
        pair.frames(2);
        let fired = Rc::new(RefCell::new(Vec::new()));
        let video = {
            let mut model = pair.client.runtime.model().borrow_mut();
            let parent = find(&model, parent).unwrap();
            let layer = model.create(class).unwrap();
            model.set_parent(layer, Some(parent)).unwrap();
            let video = model.create("VideoFrame").unwrap();
            for name in ["Loaded", "Played", "Paused", "Ended", "DidLoop"] {
                let fired = Rc::clone(&fired);
                let listener: Listener = Rc::new(move |args: &[Value]| {
                    let [Value::String(content)] = args else {
                        panic!("{name} gave {args:?}");
                    };
                    fired.borrow_mut().push(format!("{name} {content}"));
                });
                model.connect(video, Signal::named(name), listener).unwrap();
            }
            model.set_parent(video, Some(layer)).unwrap();
            video
        };
        Screen {
            pair,
            recording,
            video,
            fired,
        }
    }

    fn on_screen() -> Screen {
        Screen::open("ScreenGui", "Players.Ada.PlayerGui")
    }

    fn set(&self, property: &str, value: Value) {
        let mut model = self.pair.client.runtime.model().borrow_mut();
        model.set(self.video, property, value).unwrap();
    }

    fn get(&self, property: &str) -> Value {
        let model = self.pair.client.runtime.model().borrow();
        model.get(self.video, property).unwrap()
    }

    fn time(&self) -> f64 {
        match self.get("TimePosition") {
            Value::Number(time) => time,
            other => panic!("{other:?}"),
        }
    }

    /// Names the clip and waits until it has come.
    fn load(&mut self) {
        self.set("Video", Value::string(CLIP));
        for _ in 0..50 {
            self.pair.frames(1);
            if self.get("IsLoaded") == Value::Bool(true) {
                self.pair.frames(1);
                return;
            }
        }
        panic!("the video never came");
    }

    fn play(&mut self) {
        let mut model = self.pair.client.runtime.model().borrow_mut();
        video::play(&mut model, self.video).unwrap();
    }

    fn pause(&mut self) {
        let mut model = self.pair.client.runtime.model().borrow_mut();
        video::pause(&mut model, self.video).unwrap();
    }

    fn seconds(&mut self, seconds: f64) {
        self.pair.frames((seconds * 60.0).round() as usize);
    }

    /// The names of what was fired since this was last asked.
    fn fired(&self) -> Vec<String> {
        let fired = self.fired.take();
        let name = |fired: String| {
            let (name, content) = fired.split_once(' ').unwrap();
            assert_eq!(content, CLIP, "{name}");
            name.to_owned()
        };
        fired.into_iter().map(name).collect()
    }

    /// The colour in the middle of the picture it shows.
    fn colour(&self) -> Option<char> {
        let model = self.pair.client.runtime.model().borrow();
        let shown = Pictures::of(&model).get(self.video)?;
        assert_eq!(shown.size, [64, 48]);
        let at = (24 * 64 + 32) * 4;
        let most = (0..3).max_by_key(|channel| shown.rgba[at + channel])?;
        Some(['r', 'g', 'b'][most])
    }

    /// The voice of the video, and where it is heard from.
    fn heard(&self) -> Option<(Voice, Option<Place>)> {
        let mix = self.recording.playing();
        let (id, voice) = mix
            .voices()
            .find(|(_, voice)| voice.content == format!("video {CLIP}"))?;
        let link = mix.links.iter().find(|link| link.from == id).unwrap();
        let to = mix.nodes.iter().find(|node| node.id == link.to).unwrap();
        assert_eq!(to.kind, mix::Kind::Output);
        Some((voice.clone(), link.place))
    }
}

#[test]
fn a_video_says_what_it_is_once_it_has_come_and_shows_its_start() {
    let mut screen = Screen::on_screen();
    assert_eq!(screen.get("IsLoaded"), Value::Bool(false));
    assert_eq!(screen.get("TimeLength"), Value::Number(0.0));
    screen.load();
    assert_eq!(screen.fired(), ["Loaded"]);
    assert_eq!(screen.get("Resolution"), Value::Vector2([64.0, 48.0]));
    match screen.get("TimeLength") {
        Value::Number(length) => assert!((length - 1.5).abs() < 0.06, "{length}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        screen.get("VideoContent"),
        Value::Content(Some(CLIP.into()))
    );
    assert_eq!((screen.colour(), screen.time()), (Some('r'), 0.0));
    assert!(screen.heard().is_none(), "it does not play");
    // Named no more, it is gone.
    screen.set("Video", Value::string(""));
    screen.pair.frames(1);
    assert_eq!(screen.get("IsLoaded"), Value::Bool(false));
    assert_eq!(screen.get("Resolution"), Value::Vector2([0.0; 2]));
    assert_eq!(screen.colour(), None);
}

#[test]
fn a_video_plays_pauses_and_ends() {
    let mut screen = Screen::on_screen();
    screen.load();
    screen.fired();
    screen.play();
    screen.play();
    screen.seconds(0.75);
    assert_eq!(screen.fired(), ["Played"]);
    assert_eq!(screen.colour(), Some('g'));
    assert!((screen.time() - 0.75).abs() < 0.05, "{}", screen.time());
    let (voice, place) = screen.heard().unwrap();
    assert_eq!((voice.from, voice.volume, place), (0.0, 1.0, None));

    screen.pause();
    screen.pair.frames(2);
    let stopped = screen.time();
    screen.seconds(0.5);
    assert_eq!(
        (screen.fired(), screen.time()),
        (vec!["Paused".into()], stopped)
    );
    assert!(screen.heard().is_none());

    // By its property too, from where it is; its sound with it.
    screen.set("Volume", Value::Number(200.0));
    screen.set("Playing", Value::Bool(true));
    screen.pair.frames(2);
    assert_eq!(screen.fired(), ["Played"]);
    let (voice, _) = screen.heard().unwrap();
    assert_eq!((voice.from, voice.volume), (stopped, 100.0));
    screen.seconds(1.0);
    assert_eq!(screen.fired(), ["Ended"]);
    assert_eq!(screen.get("Playing"), Value::Bool(false));
    assert_eq!(Value::Number(screen.time()), screen.get("TimeLength"));
    assert_eq!(screen.colour(), Some('b'));
    assert!(screen.heard().is_none());

    // Played again, it starts over.
    screen.play();
    screen.pair.frames(3);
    assert!(screen.time() < 0.1);
    assert_eq!(
        (screen.fired(), screen.colour()),
        (vec!["Played".into()], Some('r'))
    );
}

#[test]
fn a_video_goes_round_and_goes_to_where_a_script_puts_it() {
    let mut screen = Screen::on_screen();
    screen.set("Looped", Value::Bool(true));
    // Before it has come, too.
    screen.set("Video", Value::string(CLIP));
    screen.set("TimePosition", Value::Number(1.2));
    screen.set("Playing", Value::Bool(true));
    screen.load();
    assert_eq!(screen.fired(), ["Played", "Loaded"]);
    assert_eq!(screen.colour(), Some('b'));
    assert_eq!(screen.heard().unwrap().0.from, 1.2);
    screen.seconds(0.6);
    assert_eq!(screen.fired(), ["DidLoop"]);
    assert_eq!(screen.colour(), Some('r'));
    assert_eq!(screen.get("Playing"), Value::Bool(true));
    let first = screen.heard().unwrap().0;
    assert!(first.from < 0.05, "{first:?}");
    screen.set("TimePosition", Value::Number(0.6));
    screen.pair.frames(3);
    assert_eq!(screen.colour(), Some('g'));
    let next = screen.heard().unwrap().0;
    assert_eq!(next.from, 0.6);
    assert_ne!(next.cue, first.cue);
}

#[test]
fn what_nobody_sees_is_not_decoded_and_catches_up() {
    let mut screen = Screen::on_screen();
    screen.set("Visible", Value::Bool(false));
    screen.load();
    screen.play();
    screen.seconds(0.7);
    assert_eq!(screen.colour(), None);
    assert!(screen.heard().is_some(), "it is still heard");
    screen.set("Visible", Value::Bool(true));
    screen.pair.frames(1);
    assert_eq!(screen.colour(), Some('g'));
    // In nobody's interface it does not play.
    let time = screen.time();
    {
        let mut model = screen.pair.client.runtime.model().borrow_mut();
        model.set_parent(screen.video, None).unwrap();
    }
    screen.seconds(0.5);
    assert_eq!((screen.time(), screen.colour()), (time, None));
    assert!(screen.heard().is_none());
}

#[test]
fn a_host_may_decode_elsewhere() {
    let mut screen = Screen::on_screen();
    let jobs: Rc<RefCell<Vec<Job>>> = Rc::default();
    let mut videos = videos();
    let given = Rc::clone(&jobs);
    videos.set_runner(Box::new(move |job| given.borrow_mut().push(job)));
    screen.pair.client.set_videos(videos);
    screen.set("Video", Value::string(CLIP));
    let work = |screen: &mut Screen| {
        screen.pair.frames(1);
        let jobs = jobs.take();
        let count = jobs.len();
        std::thread::spawn(|| jobs.into_iter().for_each(|job| job()))
            .join()
            .unwrap();
        count
    };
    while screen.get("IsLoaded") == Value::Bool(false) {
        work(&mut screen);
    }
    screen.play();
    screen.pair.frames(20);
    assert!(jobs.borrow().len() <= 1, "one picture at a time");
    work(&mut screen);
    screen.pair.frames(1);
    assert_eq!(screen.colour(), Some('r'));
    screen.seconds(0.3);
    work(&mut screen);
    // It was asked for the picture of a while ago, and now for that of now.
    work(&mut screen);
    screen.pair.frames(1);
    assert_eq!(screen.colour(), Some('g'));
}

#[test]
fn a_video_that_cannot_be_had_is_told_of_once() {
    let mut screen = Screen::on_screen();
    screen.set("Video", Value::string(MISSING));
    screen.set("Playing", Value::Bool(true));
    screen.pair.frames(10);
    screen.set("Video", Value::string(""));
    screen.pair.frames(3);
    screen.set("Video", Value::string(MISSING));
    screen.pair.frames(10);
    let printed = screen.pair.printed();
    let told = printed.iter().filter(|line| line.contains(MISSING));
    assert_eq!(told.count(), 1, "{printed:?}");
    assert_eq!(screen.get("IsLoaded"), Value::Bool(false));
}

/// Puts the camera somewhere, as nothing else then moves it.
fn look_from(screen: &Screen, position: [f32; 3]) {
    let mut model = screen.pair.client.runtime.model().borrow_mut();
    let service = model.create_service("SoundService").unwrap();
    let frame = CFrame {
        position,
        ..CFrame::IDENTITY
    };
    for (property, value) in [
        ("ListenerType", Value::enum_item("ListenerType", 1)),
        ("ListenerCFrame", Value::CFrame(frame)),
    ] {
        model.set_unchecked(service, property, value).unwrap();
    }
}

#[test]
fn a_video_on_a_part_is_heard_from_it_and_one_on_a_billboard_everywhere() {
    let mut screen = Screen::open("SurfaceGui", "Workspace.Baseplate");
    screen.load();
    let at = {
        let model = screen.pair.client.runtime.model().borrow();
        let part = find(&model, "Workspace.Baseplate").unwrap();
        model.read(part).cframe("CFrame").unwrap().position
    };
    look_from(&screen, [at[0], at[1], at[2] + 4.0]);
    screen.play();
    screen.pair.frames(3);
    let place = screen.heard().unwrap().1.unwrap();
    // The default is `Inverse` from one stud.
    assert_eq!((place.gain, place.direction), (0.25, [0.0, 0.0, -4.0]));
    screen.set("RollOffMinDistance", Value::Number(2.0));
    screen.set("RollOffMaxDistance", Value::Number(6.0));
    let linear = Value::enum_item("RollOffMode", 1);
    screen.set("RollOffMode", linear);
    screen.pair.frames(1);
    assert_eq!(screen.heard().unwrap().1.unwrap().gain, 0.5);
    // Going away from it, the listener hears it lower.
    assert_eq!(screen.heard().unwrap().0.speed, 1.0);
    look_from(&screen, [at[0], at[1], at[2] + 5.0]);
    screen.pair.frames(1);
    let speed = screen.heard().unwrap().0.speed;
    assert!((0.9..0.99).contains(&speed), "{speed}");

    let mut screen = Screen::open("BillboardGui", "Workspace.Baseplate");
    screen.load();
    screen.play();
    screen.pair.frames(1);
    assert_eq!(screen.heard().unwrap().1, None);
}

/// What the server does with one reaches each client as far as the reference says: what it
/// is to play, and not whether it plays.
#[test]
fn a_client_is_told_what_to_play_and_plays_it_by_itself() {
    let mut screen = Screen::on_screen();
    let set = |pair: &Pair, id: InstanceId, property: &str, value: Value| {
        let mut model = pair.server.runtime().model().borrow_mut();
        model.set(id, property, value).unwrap();
    };
    let on_server = {
        let mut model = screen.pair.server.runtime().model().borrow_mut();
        let part = find(&model, "Workspace.Baseplate").unwrap();
        let layer = model.create("SurfaceGui").unwrap();
        let video = model.create("VideoFrame").unwrap();
        model.set(video, "Name", Value::string("Told")).unwrap();
        model.set(video, "Video", Value::string(CLIP)).unwrap();
        model.set(video, "Playing", Value::Bool(true)).unwrap();
        model.set_parent(video, Some(layer)).unwrap();
        model.set_parent(layer, Some(part)).unwrap();
        video
    };
    screen.pair.frames(20);
    let on_client = {
        let model = screen.pair.client.runtime.model().borrow();
        find(&model, "Workspace.Baseplate.SurfaceGui.Told").unwrap()
    };
    let get = |screen: &Screen, property: &str| {
        let model = screen.pair.client.runtime.model().borrow();
        model.get(on_client, property).unwrap()
    };
    assert_eq!(get(&screen, "IsLoaded"), Value::Bool(true));
    assert_eq!(get(&screen, "Playing"), Value::Bool(true));
    set(&screen.pair, on_server, "Playing", Value::Bool(false));
    set(&screen.pair, on_server, "Looped", Value::Bool(true));
    screen.pair.frames(3);
    assert_eq!(get(&screen, "Looped"), Value::Bool(true));
    assert_eq!(get(&screen, "Playing"), Value::Bool(true));
}

#[test]
fn a_script_plays_a_video_and_hears_of_it() {
    let mut screen = Screen::on_screen();
    screen.load();
    screen.pair.client.runtime.run_source(
        "test",
        "local video = game.Players.LocalPlayer.PlayerGui:FindFirstChildWhichIsA('VideoFrame', true)
        for _, name in {'Loaded', 'Played', 'Paused', 'Ended', 'DidLoop'} do
            video[name]:Connect(function(content) print('video', name, content) end)
        end
        video:Play()
        task.wait(0.2)
        video:Pause()
        video.Playing = true
        video.Playing = false
        video:Play()",
    );
    screen.seconds(3.0);
    let printed = screen.pair.printed();
    let told = lines_of(&printed, &["video"]);
    let expected = ["Played", "Paused", "Played", "Paused", "Played", "Ended"];
    assert_eq!(told, expected.map(|name| format!("video {name} {CLIP}")));
    // What a script hears from is what a video is heard from too.
    let runtime = &screen.pair.client.runtime;
    runtime.run_source(
        "test",
        "game:GetService('SoundService'):SetListener(Enum.ListenerType.CFrame, CFrame.new(1, 2, 3))",
    );
    assert_eq!(runtime.listener().unwrap().position, [1.0, 2.0, 3.0]);
}
