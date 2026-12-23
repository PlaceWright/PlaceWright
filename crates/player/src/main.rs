//! `placewright-player <place>`: open a place in a window.
//! `placewright-player --join <coordinator>`: join a game served elsewhere.
//! `placewright-player`: play the game whose pack is attached to it or beside it, or,
//! with a join file beside it, join the hosted game it names.
//! `--host`: take in friends on the local network too.
//!
//! Wires the roles, joins the place through them and connects a client to the game
//! server the coordinator answers with: one the launcher started on a thread of its
//! own, or, joining, one a coordinator elsewhere started. Then each frame takes what
//! the server sent, runs the client's simulation steps that are due, reads the parts
//! out of the client's tree and draws them. When the window closes, the client's
//! connection closes, and the run waits for the coordinator to hear that it left.

// A packaged game is opened from its icon, so a release build for Windows is a
// window program, which opens no console; `cargo run` builds with debug assertions,
// as a console program, so its output shows where it was started. A release build
// started from a console writes to it all the same: see `notice::attach_console`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod dev;
mod machine;
mod screens;
mod session;
#[cfg(test)]
mod tests;

use dev::{fly_camera, replay, timings};
use machine::{audio, graphics, input};
use screens::{notice, screen, ui};
use session::{join, pack, roles};

// The game server and what both sides share, from the crate the server executable
// is built from, under the names the rest of the player uses.
use placewright_server::{face, hearing, host, pace, server};
// The client, which the browser client runs too.
use placewright_client as client;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use timings::Timings;

use placewright_core::Value;
use placewright_http::GamePublicKey;
use placewright_render::{
    Automatic, Color, Detail, Frame, FrameTimes, Gpu, Image, Level, Pointer, Present, Presented,
    Quality, Renderer, WgpuRenderer,
};
use placewright_rig::{bundled, Clip};
use placewright_roles::{CoordinatorLink, GameId, ServerId, UserId};
use placewright_scene::cursors::ARROW;
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;
use placewright_scene::{EffectsCache, TerrainCache};
use placewright_script::{InputEvent, MouseBehavior, Outcome};
use placewright_starter::defaults::Wanted;
use placewright_transport::{Connection, Connector};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, CursorIcon, CustomCursor};
use winit::window::{Window, WindowId};

use client::{Client, FontFeed, Sounds};
use fly_camera::{Control, FlyCamera};
use join::{Fault, Join, Joined, Progress, Step};
use pace::Pace;
use replay::{Action, Replay};
use roles::{Roles, ServerSetup};
use screen::{Choice, Shown};
use ui::Ui;

/// What the window shows until there is a sky to draw, and behind the loading
/// screen.
const BACKGROUND: Color = Color::new(0.45, 0.62, 0.84);

/// Where the free camera starts: above the ground, back from the
/// middle and looking at it.
const START: ([f32; 3], [f32; 3]) = ([0.0, 14.0, 28.0], [0.0, 0.0, 0.0]);

/// How long a run with no window on the screen waits between two frames of its
/// loading screen; how long a join may take is `placewright_client::limits`.
const JOIN_TURN: std::time::Duration = std::time::Duration::from_millis(5);

/// How many times the run asks the coordinator, once the client has gone, whether it
/// has heard so, and how long it waits between two.
const LEAVE_TURNS: u32 = 600;
const LEAVE_TURN: std::time::Duration = std::time::Duration::from_millis(5);

const USAGE: &str = "usage: placewright-player <place> [--script <file.luau>]...
                          [--server-script <file.luau>]... [--frames N]
                          [--screenshot <file.png>] [--input <file>] [--fly]
                          [--hidden] [--size <width>x<height>] [--gpu best|low]
                          [--quality auto|1..10]
                          [--save <folder>]
                          [--loading-screenshot <file.png>] [--timings]
                          [--device-timings] [--unpaced]
                          [--animation <id>=<file.rbxm>]... [--pack <pack>]
                          [--host [--host-address <ip>]]
       placewright-player --join <coordinator> --game-key <file or hex>
                          [the options above but --server-script and --host]
       placewright-player --join <join code> [the same options]
       placewright-player [the options of a place, with no place]

  <place>              a place file, .rbxl or .rbxlx, played alone. Without one
                       or --join, the game in this program's pack is played: the
                       pack given with --pack, else the one attached to this
                       program, else the one beside it under its name
                       (MyGame.pwpack beside MyGame.exe)
  --host               also take in friends on the local network: the game's
                       join code is shown in the window's title and printed
  --host-address <ip>  the address friends reach this machine at (default: its
                       address on the local network)
  --join <coordinator> join the game a coordinator serves, such as
                       https://127.0.0.1:50000, or a friend's game by the join
                       code the friend's game shows, such as
                       192.168.1.20:51234/k3vq-9xme-2hdp-7wta
  --game-key <key>     the game key's public half, as hex or a file holding it,
                       which the coordinator must hold. Joining, the player logs
                       in as a guest whose key is kept in the save folder
  --script <file>      run this script on the client once its scripts have started
  --server-script <file>
                       run this script on the game server once the place's own
                       scripts have started, before the player joins
  --frames N           close by itself after N frames of the game, counted once
                       the loading screen has gone, for automated checks
  --screenshot <file>  write the last frame to this PNG file; needs --frames, or
                       an --input file that closes the window. With --hidden, a
                       run that cannot join writes its fault screen there
  --loading-screenshot <file>
                       write the loading screen, as it last looked, to this PNG
                       file when it goes: when the game is shown or a fault is
  --timings            print when each step of the load ends, and every frame
                       that takes over 50 ms, to standard error
  --device-timings     --timings, and what each part of a frame costs the
                       graphics device, where it can measure that
  --input <file>       deliver the timed keyboard and mouse events in this file
  --fly                for development: leave out the default control and camera
                       scripts and look through a free camera instead
  --hidden             do not show the window: for automated checks, which still
                       draw every frame and can take screenshots
  --unpaced            with --hidden, draw the game's frames one after another
                       instead of 60 a second, so a graphics device runs at its
                       full speed while what a frame costs is measured
  --gpu best|low       draw with the machine's fastest graphics adapter (the
                       default) or, with `low`, its least powerful, to see how
                       the game runs on a lesser machine
  --quality auto|1..10 how much detail to draw: a level from 1, the fastest, to 10,
                       all there is, or `auto` (the default) to have it picked by
                       how long frames take to draw. With --hidden the default is
                       10, so a picture taken is the same on any machine
  --size <w>x<h>       open the window this many pixels wide and high, so a
                       screenshot has a known size (default: 1280x720)
  --save <folder>      keep the game's saved data in this folder instead of the
                       user's own application data folder
  --animation <id>=<file>
                       play this animation file, made in Studio, wherever the
                       client loads an animation with this id, such as
                       rbxassetid://1=walk.rbxm
  --pack <pack>        read the game from this pack: a folder, a .pwpack file
                       or an http:// URL of either. With a place file, only the
                       images and animations are read from it; with neither,
                       the player makes the engine's own pack

  Walk with W, A, S and D or the arrow keys, and jump with Space. Hold the right
  mouse button and move the mouse to turn the camera; the wheel zooms.

  With --fly: fly the camera with W, A, S and D, Q for down and E for up. Hold
  Shift to go faster. Hold the right mouse button and move the mouse to look round.";

#[derive(Clone)]
struct Options {
    /// The place file played alone, or `None` when joining or playing the game in
    /// the pack.
    place: Option<String>,
    /// Whether friends on the local network are taken in too, and the address they
    /// reach this machine at, if not the one found.
    host: bool,
    host_address: Option<std::net::IpAddr>,
    /// The coordinator to join.
    join: Option<String>,
    game_key: Option<String>,
    scripts: Vec<String>,
    server_scripts: Vec<String>,
    /// Animation files the client plays, each with the id it answers to.
    animations: Vec<(String, String)>,
    frames: Option<u64>,
    screenshot: Option<String>,
    loading_screenshot: Option<String>,
    /// Whether the load's timeline is printed.
    timings: bool,
    /// Whether what each part of a frame costs the device is measured too.
    device_timings: bool,
    input: Option<String>,
    fly: bool,
    /// Whether the window is kept off the screen.
    hidden: bool,
    /// Whether a hidden window's frames are drawn without keeping a display's pace.
    unpaced: bool,
    /// The window's size in pixels, if not the usual one.
    size: Option<(u32, u32)>,
    /// Which graphics adapter draws.
    gpu: Gpu,
    /// How much detail is drawn.
    quality: Quality,
    /// Where the game's saved data goes, if not the user's own folder for it.
    save: Option<String>,
    /// The client pack to read, if not the engine's own.
    pack: Option<String>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut place = None;
    let mut host = false;
    let mut host_address = None;
    let mut join = None;
    let mut game_key = None;
    let mut frames = None;
    let mut scripts = Vec::new();
    let mut server_scripts = Vec::new();
    let mut animations = Vec::new();
    let mut screenshot = None;
    let mut loading_screenshot = None;
    let mut timings = false;
    let mut device_timings = false;
    let mut input = None;
    let mut fly = false;
    let mut hidden = false;
    let mut unpaced = false;
    let mut size = None;
    let mut gpu = Gpu::Best;
    let mut quality = None;
    let mut save = None;
    let mut pack = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--script" => scripts.push(rest.next().ok_or("`--script` needs a file")?.clone()),
            "--server-script" => {
                server_scripts.push(rest.next().ok_or("`--server-script` needs a file")?.clone());
            }
            "--screenshot" => {
                screenshot = Some(rest.next().ok_or("`--screenshot` needs a file")?.clone());
            }
            "--loading-screenshot" => {
                loading_screenshot = Some(
                    rest.next()
                        .ok_or("`--loading-screenshot` needs a file")?
                        .clone(),
                );
            }
            "--input" => input = Some(rest.next().ok_or("`--input` needs a file")?.clone()),
            "--fly" => fly = true,
            "--timings" => timings = true,
            "--device-timings" => {
                timings = true;
                device_timings = true;
            }
            "--animation" => {
                let (id, file) = rest
                    .next()
                    .and_then(|pair| pair.split_once('='))
                    .ok_or("`--animation` needs <id>=<file>, such as rbxassetid://1=walk.rbxm")?;
                animations.push((id.to_owned(), file.to_owned()));
            }
            "--hidden" => hidden = true,
            "--unpaced" => unpaced = true,
            "--gpu" => {
                gpu = match rest.next().map(String::as_str) {
                    Some("best") => Gpu::Best,
                    Some("low") => Gpu::Low,
                    _ => return Err("`--gpu` needs `best` or `low`".to_owned()),
                };
            }
            "--quality" => {
                quality = Some(
                    rest.next()
                        .ok_or("`--quality` needs `auto` or a level from 1 to 10")?
                        .parse()?,
                );
            }
            "--size" => {
                let given = rest
                    .next()
                    .ok_or("`--size` needs a size, such as 1280x720")?;
                let pixels = |text: &str| {
                    text.parse::<u32>()
                        .ok()
                        .filter(|&n| (1..=8192).contains(&n))
                };
                size = Some(
                    given
                        .split_once('x')
                        .and_then(|(wide, high)| Some((pixels(wide)?, pixels(high)?)))
                        .ok_or("`--size` needs a size, such as 1280x720")?,
                );
            }
            "--host" => host = true,
            "--host-address" => {
                let text = rest.next().ok_or("`--host-address` needs an IP address")?;
                host_address =
                    Some(text.parse().map_err(|_| {
                        format!("`--host-address` needs an IP address, not `{text}`")
                    })?);
            }
            "--join" => join = Some(rest.next().ok_or("`--join` needs an address")?.clone()),
            "--game-key" => {
                game_key = Some(rest.next().ok_or("`--game-key` needs a key")?.clone());
            }
            "--save" => save = Some(rest.next().ok_or("`--save` needs a folder")?.clone()),
            "--pack" => pack = Some(rest.next().ok_or("`--pack` needs a pack")?.clone()),
            "--frames" => {
                let text = rest.next().ok_or("`--frames` needs a number")?;
                frames = Some(
                    text.parse()
                        .map_err(|_| format!("`--frames` needs a whole number, not `{text}`"))?,
                );
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            path if place.is_none() => place = Some(path.to_owned()),
            extra => return Err(format!("unexpected argument `{extra}`")),
        }
    }
    if screenshot.is_some() && frames.is_none() && input.is_none() {
        return Err("`--screenshot` needs `--frames` or `--input`, to say which frame".to_owned());
    }
    if frames == Some(0) {
        return Err("`--frames` needs at least one frame".to_owned());
    }
    if host_address.is_some() && !host {
        return Err("`--host-address` goes with `--host`".to_owned());
    }
    match (&place, &join) {
        (Some(_), Some(_)) => {
            return Err("give a place file to play alone or `--join`, not both".to_owned())
        }
        (_, None) if game_key.is_some() => return Err("`--game-key` goes with `--join`".to_owned()),
        (None, Some(_)) if !server_scripts.is_empty() => {
            return Err(
                "`--server-script` needs a place file: a server elsewhere runs its own".to_owned(),
            )
        }
        (None, Some(_)) if host => {
            return Err("`--host` plays this game and takes in friends, not `--join`".to_owned())
        }
        _ => {}
    }
    Ok(Options {
        place,
        host,
        host_address,
        join,
        game_key,
        scripts,
        server_scripts,
        animations,
        frames,
        screenshot,
        loading_screenshot,
        timings,
        device_timings,
        input,
        fly,
        hidden,
        unpaced,
        size,
        gpu,
        // A run no one sees is a check, whose pictures are the same on any machine.
        quality: quality.unwrap_or(if hidden {
            Quality::Fixed(Level::HIGHEST)
        } else {
            Quality::Automatic
        }),
        save,
        pack,
    })
}
/// The window and what draws to it. The renderer is declared first so that it is
/// dropped before the window it draws to.
struct View {
    renderer: Box<dyn Renderer>,
    window: Arc<Window>,
    /// The pointers a script may ask for.
    cursors: Vec<Cursor>,
    /// Lays out the screens drawn over the picture.
    ui: Ui,
}

impl View {
    fn size(&self) -> [u32; 2] {
        let size = self.window.inner_size();
        [size.width, size.height]
    }
}

/// One pointer: as the window system shows it, and what the picture needs to draw it.
struct Cursor {
    /// Its content name.
    name: &'static str,
    system: CustomCursor,
    /// The pixel that is the point, from the image's top left.
    hot: [f32; 2],
    /// The image's width and height in pixels.
    size: [f32; 2],
}

/// What every join of the game starts from, set at startup.
struct Setup {
    /// The game's name, which the loading screen shows.
    name: String,
    /// The window's title.
    title: String,
    /// The pack the game's images come from, if not the engine's own.
    found: Option<pack::Found>,
    /// The animations the client plays, each with the id it answers to, given on
    /// the command line or beside the place: they take the place of the pack's.
    clips: Vec<(String, Clip)>,
    /// The player's own scripts: each file's name and its source.
    sources: Vec<(String, String)>,
    /// Whether the picture comes from the free camera: only with `--fly`.
    fly: bool,
    /// Whether the window is kept off the screen.
    hidden: bool,
    /// Whether a hidden window's frames are drawn without keeping a display's pace.
    unpaced: bool,
    /// The window's size in pixels, if not the usual one.
    size: Option<(u32, u32)>,
    /// Recorded input to deliver to the first game, if a file of it was given.
    replay: Option<Replay>,
    screenshot: Option<String>,
    /// Where the loading screen is written as it last looked, once it goes.
    loading_screenshot: Option<String>,
}

/// One game the window is in: the client, let in, and what its frames need.
struct Game {
    client: Client,
    /// Whose seat it holds, given up when it is left.
    server: ServerId,
    user: UserId,
    /// The images the pictures name, from the game's pack.
    images: ImageFeed,
    /// The interface as it was last painted.
    gui: GuiPainter,
    /// The terrain's mesh, kept while the terrain stays the same.
    terrain: RefCell<TerrainCache>,
    effects: RefCell<EffectsCache>,
    /// The client's clock started here.
    started: Instant,
    pace: Pace,
    camera: FlyCamera,
    fly: bool,
    /// Recorded input still to deliver, if a file of it was given.
    replay: Option<Replay>,
    /// The clock's reading at the last frame.
    last_frame: Option<f64>,
    /// Where the pointer was last seen, in pixels from the window's top left.
    pointer: [f32; 2],
    /// What the pointer was last made to do, so the window is told only of changes.
    pointer_mode: (MouseBehavior, bool, String),
    /// Where the pointer is held while scripts ask for it to be.
    held_at: Option<[f32; 2]>,
    /// How far the mouse has moved while held, since the last frame told of it.
    motion: [f32; 2],
    /// The pointer now shown: its name, its point and its size.
    pointer_image: Option<(&'static str, [f32; 2], [f32; 2])>,
    /// When the player was let in.
    let_in: Instant,
    /// The most chunks of the terrain seen waiting at once while loading, to be
    /// meshed or to have their body built, against which the loading screen
    /// measures how far along it is.
    terrain_most: usize,
    /// How many pieces of what the last picture needed the renderer had still to
    /// ready, and the most seen at once while loading.
    graphics_left: usize,
    graphics_most: usize,
    /// Which kind of work spread over frames has this frame's budget first.
    turn: Work,
    /// Whether the world, ready to be shown, has been drawn once behind the loading
    /// screen.
    warmed: bool,
    /// Whether the loading screen has gone and the world is shown.
    shown: bool,
    /// Whether the client held its steps at the last frame.
    held: bool,
}

/// What the window shows.
enum Phase {
    /// The window has just opened: the join is asked once the loading screen has
    /// been drawn, so the window is never late.
    Opening,
    /// A join is going on.
    Joining(Box<Join>),
    /// The player is let in, and the game's files are awaited before the game starts.
    Entering(Box<Joined>),
    /// In the game; the loading screen covers it until [`Game::shown`].
    Playing(Box<Game>),
    /// A fault, in words, shown with **Retry** and **Close**, over the game if there
    /// was one.
    Failed {
        words: String,
        fault: Fault,
        game: Option<Box<Game>>,
    },
}

/// The player's window: the game in it, and the join that leads there.
struct App {
    setup: Setup,
    coordinator: Box<dyn CoordinatorLink>,
    connector: Box<dyn Connector>,
    /// Set when a script of the client writes an error.
    failed: Rc<Cell<bool>>,
    view: Option<View>,
    phase: Phase,
    /// The game's client content, made on a thread of its own as the window opens.
    content: Coming,
    /// The window's own clock, for what moves on the loading screen.
    opened: Instant,
    /// When the client being joined started its clock.
    client_started: Instant,
    /// Whether the window has the keyboard, so the pointer is the game's to hold.
    focused: bool,
    frames_left: Option<u64>,
    /// Why the run failed, if it did, and whether the player was shown it in the
    /// window.
    failure: Option<(String, bool)>,
    /// Whether the seat of a game given up after a lost connection was not freed.
    left: Result<(), String>,
    /// The load's timeline, told with `--timings`.
    timings: Timings,
    /// How much detail is drawn, and what picks it, if it is not fixed.
    detail: Detail,
    automatic: Option<Automatic>,
    /// When the last frame of play was shown.
    last_shown: Option<Instant>,
    /// The graphics device, made on a thread of its own from the start of the run.
    graphics: graphics::Coming,
    /// The window, open but not yet shown, while the device is readied to draw to
    /// it.
    opening: Option<Arc<Window>>,
    /// Whether the window has been shown, which it is once its first frame is drawn.
    visible: bool,
}

/// The game's client content: coming from the thread that makes it, or come.
enum Coming {
    Thread(Option<std::thread::JoinHandle<Result<pack::Content, String>>>),
    Come(pack::Content),
}

/// How long a frame under the loading screen may spend on the work it spreads over
/// frames: building the terrain's body, decoding images and giving them to the
/// renderer. A frame overruns it by one piece of work at most.
const LOADING_WORK: std::time::Duration = std::time::Duration::from_millis(30);

/// The same, once the world is shown, for what still comes, so the game keeps its
/// pace.
const PLAYING_WORK: std::time::Duration = std::time::Duration::from_millis(4);

/// A frame's budget for work spread over frames, from the player's clock: it lasts
/// until a time.
struct Budget(Instant);

impl Budget {
    fn of(length: std::time::Duration) -> Budget {
        Budget(Instant::now() + length)
    }

    /// Whether there is time for more.
    fn more(&self) -> bool {
        Instant::now() < self.0
    }

    /// As [`more`](Self::more) for the work whose `turn` it is, with one piece of it
    /// done even in a frame whose own work leaves no time: a slow computer still
    /// comes to the end of it.
    fn in_turn(&self, turn: bool) -> impl FnMut() -> bool + '_ {
        let mut first = true;
        move || turn && (std::mem::take(&mut first) || self.more())
    }
}

/// The kinds of work spread over frames, in the order a frame does them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Work {
    /// Building the terrain's body.
    Body,
    /// Meshing the terrain.
    Mesh,
    /// Decoding images and giving them to the renderer.
    Images,
    /// Readying what the picture needs on the graphics device: its pipelines, the
    /// terrain's chunks and the grass near the camera.
    Graphics,
}

impl Work {
    const ALL: [Work; 4] = [Work::Body, Work::Mesh, Work::Images, Work::Graphics];

    /// Whose turn follows this one's: the first kind after it, going round, that
    /// `has` work, or `None` if none has.
    fn next(self, has: impl Fn(Work) -> bool) -> Option<Work> {
        let at = self as usize;
        (1..=Work::ALL.len())
            .map(|n| Work::ALL[(at + n) % Work::ALL.len()])
            .find(|&work| has(work))
    }

    /// Whether `work` may use the frame's budget when it is `turn`'s: it may in
    /// its own turn, in no one's, and after the kind whose turn it is once that one
    /// has nothing left, as `has` says.
    fn may(work: Work, turn: Option<Work>, has: impl Fn(Work) -> bool) -> bool {
        match turn {
            None => true,
            Some(turn) => turn == work || (turn < work && !has(turn)),
        }
    }
}

/// How long the loading screen waits for the images the world names before it shows
/// the world without them, from when the player is let in.
const IMAGE_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// What the window shows behind the loading screen.
fn empty_frame() -> Frame {
    Frame {
        clear: BACKGROUND,
        camera: Default::default(),
        lighting: Default::default(),
        blocks: Vec::new(),
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        effects: None,
        post: Default::default(),
        gui: Vec::new(),
        pointer: None,
    }
}

/// A frame of a shown window takes this long at least, when showing it did not wait.
const SHORTEST_FRAME: std::time::Duration = std::time::Duration::from_millis(2);

/// A frame of a hidden window takes this long at least: its pictures are shown without
/// waiting for a display, so it keeps a display's pace of 60 frames a second itself,
/// and a check's `--frames` lasts as long on any machine.
const HIDDEN_FRAME: std::time::Duration = std::time::Duration::from_micros(16_667);

impl App {
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        // A run that is ending draws no more.
        if self.view.is_none() || self.failure.is_some() || event_loop.exiting() {
            return;
        }
        let started = Instant::now();
        let phase = std::mem::replace(&mut self.phase, Phase::Opening);
        let during = match &phase {
            Phase::Opening => "opening",
            Phase::Joining(_) => "joining",
            Phase::Entering(_) => "entering",
            Phase::Playing(game) if game.shown => timings::PLAYING,
            Phase::Playing(_) => "loading",
            Phase::Failed { .. } => "fault",
        };
        // Before there is a game the renderer readies nothing but takes in the
        // pipelines its threads have made, and draws only what is ready: the
        // loading screen at once.
        // loading screen at once. A pipeline that cannot be made is a fault.
        let mut fault = None;
        if matches!(
            phase,
            Phase::Opening | Phase::Joining(_) | Phase::Entering(_)
        ) {
            if let Some(view) = self.view.as_mut() {
                fault = view.renderer.prepare(&empty_frame(), &mut || false).err();
            }
        }
        self.phase = match phase {
            _ if fault.is_some() => {
                let words = fault.map(|fault| fault.to_string()).unwrap_or_default();
                self.failed(words, None)
            }
            Phase::Opening => {
                self.draw_loading(Step::Joining, None, &empty_frame());
                self.timings.mark("drew the first frame");
                let now = self.opened.elapsed().as_secs_f64();
                let join = Join::start(&mut *self.coordinator, roles::GAME, roles::PLACE, now);
                Phase::Joining(Box::new(join))
            }
            Phase::Joining(join) => self.joining(join),
            Phase::Entering(joined) => self.entering(joined),
            Phase::Playing(game) => self.playing(game, event_loop),
            Phase::Failed { words, fault, game } => {
                let choice = self.draw_failure(&fault, game.as_deref());
                self.chosen(choice, words, fault, game, event_loop)
            }
        };
        // A run with no one to see the window ends at a fault, with its picture
        // taken if one was asked for.
        if self.setup.hidden && matches!(self.phase, Phase::Failed { .. }) {
            if let Phase::Failed { words, fault, game } =
                std::mem::replace(&mut self.phase, Phase::Opening)
            {
                self.draw_failure(&fault, game.as_deref());
                self.end_failed(words.clone(), false, event_loop);
                self.phase = Phase::Failed { words, fault, game };
            }
        }
        self.timings.frame(started.elapsed(), during);
    }

    /// Takes the join one step on, and shows where it is.
    fn joining(&mut self, mut join: Box<Join>) -> Phase {
        let now = self.opened.elapsed().as_secs_f64();
        let progress = {
            let App {
                coordinator,
                connector,
                failed,
                client_started,
                ..
            } = self;
            let mut make = |connection: Box<dyn Connection>| {
                let started = Instant::now();
                *client_started = started;
                let failed = Rc::clone(failed);
                Client::new(
                    connection,
                    roles::output(move || failed.set(true)),
                    move || started.elapsed().as_secs_f64(),
                )
            };
            self.timings.part("join", || {
                join.poll(&mut **coordinator, &mut **connector, &mut make, now)
            })
        };
        match progress {
            Progress::Going(step) => {
                self.draw_loading(step, None, &empty_frame());
                if self.setup.hidden {
                    std::thread::sleep(JOIN_TURN);
                }
                Phase::Joining(join)
            }
            Progress::Joined(joined) => {
                self.timings.mark("let in");
                self.entering(joined)
            }
            Progress::Failed(words) => self.failed(words, None),
        }
    }

    /// Starts the game the player was let into once the game's files have come,
    /// and shows where it is.
    fn entering(&mut self, mut joined: Box<Joined>) -> Phase {
        match self.content() {
            Err(words) => return self.failed(words, None),
            Ok(false) => {
                // What the server sends meanwhile is taken, as during the join.
                if let Err(words) = joined.client.receive() {
                    return self.failed(words, None);
                }
                self.draw_loading(Step::LoadingFiles, None, &empty_frame());
                if self.setup.hidden {
                    std::thread::sleep(JOIN_TURN);
                }
                return Phase::Entering(joined);
            }
            Ok(true) => {}
        }
        match self.enter(*joined) {
            Ok(game) => {
                self.draw_loading(Step::LoadingWorld, None, &empty_frame());
                Phase::Playing(Box::new(game))
            }
            Err(words) => self.failed(words, None),
        }
    }

    /// Whether the game's content has come; takes it once it has, and gives the
    /// window the game's icon.
    fn content(&mut self) -> Result<bool, String> {
        let Coming::Thread(thread) = &mut self.content else {
            return Ok(true);
        };
        if !thread.as_ref().is_some_and(|thread| thread.is_finished()) {
            return Ok(false);
        }
        let Some(thread) = thread.take() else {
            return Ok(false);
        };
        let content = thread
            .join()
            .map_err(|_| "the game's files could not be read".to_owned())??;
        self.timings.mark("read the game's files");
        if let (Some(view), Some((rgba, width, height))) = (&self.view, &content.icon) {
            let icon = winit::window::Icon::from_rgba(rgba.clone(), *width, *height).ok();
            view.window.set_window_icon(icon);
        }
        self.content = Coming::Come(content);
        Ok(true)
    }

    /// The fault screen, after the loading screen's picture is taken if one was
    /// asked for.
    fn failed(&mut self, words: String, game: Option<Box<Game>>) -> Phase {
        // Standard error has the words of every fault the window shows; a run with
        // no window on the screen has them once, as it ends.
        if !self.setup.hidden {
            eprintln!("placewright-player: {words}");
        }
        self.take_loading_screenshot(&empty_frame());
        Phase::Failed {
            fault: Fault::from_words(&words),
            words,
            game,
        }
    }

    /// Starts the game a join let the player into: its pack, its animations and the
    /// player's own scripts.
    fn enter(&mut self, joined: Joined) -> Result<Game, String> {
        let Joined {
            mut client,
            server,
            user,
        } = joined;
        let Coming::Come(content) = &self.content else {
            return Err("the game's files have not come".to_owned());
        };
        let found = self.setup.found.as_ref();
        let mut images = ImageFeed::new(content.open(found)?);
        // Images are decoded on threads of their own, leaving some for the game.
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        images.set_runner(graphics::runner(), (threads / 2).clamp(1, 8));
        // A hidden window opens no audio device.
        let sounds = content.open(found)?;
        client.set_sounds(Sounds::new(sounds, audio::output(self.setup.hidden)));
        client.set_fonts(FontFeed::new(content.open(found)?));
        // The free camera takes the place of the default control and camera scripts.
        let fly = self.setup.fly;
        client.start_scripts(Wanted {
            control: !fly,
            camera: !fly,
            animate: true,
            sounds: true,
        })?;
        let runtime = &client.runtime;
        for (id, clip) in content.clips().iter().chain(&self.setup.clips) {
            runtime.add_animation(id, clip.clone());
        }
        for (path, source) in &self.setup.sources {
            if runtime.run_source(path, source) == Outcome::Failed {
                self.failed.set(true);
            }
        }
        if let Some(view) = &self.view {
            let [width, height] = view.size();
            if width > 0 && height > 0 {
                runtime.set_viewport_size([width as f32, height as f32]);
            }
        }
        let mut terrain = TerrainCache::new();
        terrain.set_detail(&self.detail);
        let mut effects = EffectsCache::new();
        effects.set_detail(&self.detail);
        Ok(Game {
            client,
            server,
            user,
            images,
            gui: GuiPainter::new(),
            terrain: RefCell::new(terrain),
            effects: RefCell::new(effects),
            started: self.client_started,
            pace: Pace::default(),
            // The client's own camera starts with nothing to look at, so the free one
            // starts above the middle of the place.
            camera: FlyCamera::looking_at(START.0, START.1),
            fly,
            replay: self.setup.replay.take(),
            last_frame: None,
            pointer: [0.0, 0.0],
            // Not what a runtime starts with, so the first frame sets the pointer up.
            pointer_mode: (MouseBehavior::Default, false, String::new()),
            held_at: None,
            motion: [0.0, 0.0],
            pointer_image: None,
            let_in: Instant::now(),
            terrain_most: 0,
            graphics_left: 1,
            graphics_most: 0,
            turn: Work::Graphics,
            warmed: false,
            shown: false,
            held: false,
        })
    }

    /// One frame of the game, under the loading screen until the world can be seen.
    fn playing(&mut self, mut game: Box<Game>, event_loop: &ActiveEventLoop) -> Phase {
        let began = Instant::now();
        let Some(view) = self.view.as_mut() else {
            return Phase::Playing(game);
        };
        let (mut shots, mut close) = if game.shown {
            game.replay_due()
        } else {
            (Vec::new(), false)
        };
        let budget = Budget::of(if game.shown {
            PLAYING_WORK
        } else {
            LOADING_WORK
        });
        // Whether the client held its steps as the frame began: the first steps
        // after the terrain is built, which make the physics take in its body, are
        // run in a frame of their own before the world is drawn.
        let held = game.client.holds_steps();
        if held != game.held {
            game.held = held;
            self.timings.mark(if held {
                "steps held until the terrain's body is built"
            } else {
                "steps run"
            });
        }
        let frame = match game.step(view, self.focused, &budget, &mut self.timings) {
            Ok(frame) => frame,
            Err(words) => return self.failed(words, Some(game)),
        };
        if !game.shown {
            // The screen goes once a whole frame of the world can be presented: the
            // player is let in, the world has come, and so have its images, or they
            // have been waited for long enough, and the terrain's body is built, so
            // the world can move. Natively every frame is whole.
            let images_left = game.images.pending() + game.images.ready();
            let images = images_left == 0 || game.let_in.elapsed() > IMAGE_WAIT;
            let meshed = game.terrain.borrow().waiting() == 0;
            let ground = !held && !game.client.holds_steps() && meshed;
            let graphics = game.graphics_left == 0;
            let ready = game.client.replicated() > 0 && images && ground && graphics;
            if ready && game.warmed {
                self.take_loading_screenshot(&frame);
                game.shown = true;
                self.timings.mark("showed the world");
                if let Some(view) = self.view.as_mut() {
                    view.renderer.set_overlay(Default::default());
                }
            } else {
                let asked = game.images.asked();
                let (step, share) = if ready {
                    (Step::LoadingWorld, Some(1.0))
                } else if !images && asked > 0 {
                    let share = 1.0 - images_left as f32 / asked as f32;
                    (Step::LoadingWorld, Some(share))
                } else if !ground {
                    let waiting = game.client.terrain_waiting() + game.terrain.borrow().waiting();
                    game.terrain_most = game.terrain_most.max(waiting);
                    let share = 1.0 - waiting as f32 / game.terrain_most.max(1) as f32;
                    (Step::BuildingTerrain, Some(share))
                } else if !graphics {
                    game.graphics_most = game.graphics_most.max(game.graphics_left);
                    let share = 1.0 - game.graphics_left as f32 / game.graphics_most as f32;
                    (Step::PreparingGraphics, Some(share))
                } else {
                    (Step::LoadingWorld, None)
                };
                // The world is drawn behind the screen once, when it is ready, so
                // that what the renderer makes of it the first time it is drawn is
                // made before it is shown; until then the screen covers nothing, as
                // drawing the world under it each frame would only slow it.
                if ready {
                    game.warmed = true;
                    self.draw_loading(step, share, &frame);
                } else {
                    self.draw_loading(step, share, &empty_frame());
                }
                if self.setup.hidden {
                    std::thread::sleep(JOIN_TURN);
                }
                return Phase::Playing(game);
            }
        }
        let Some(view) = self.view.as_mut() else {
            return Phase::Playing(game);
        };
        // When the timeline is told, the draw waits for the device to finish it, so
        // what it costs is the device's work too and not only handing it over.
        // Drawing waits for the display, so what the frame did before it is what counts.
        let worked = began.elapsed();
        let measured = self.timings.on();
        let presented = self.timings.part("draw", || {
            let presented = view.renderer.render(&frame);
            if measured {
                view.renderer.finish();
            }
            presented
        });
        if measured {
            self.timings.device(view.renderer.pass_times());
        }
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            close |= *left == 0;
        }
        if close {
            shots.extend(self.setup.screenshot.clone());
        }
        for path in &shots {
            if let Err(error) = capture(view.renderer.as_mut(), &frame, path) {
                self.failure = Some((error, false));
                close = true;
            }
        }
        if presented == Presented::Yes {
            self.pick_detail(&game, worked);
        }
        if close {
            event_loop.exit();
        }
        Phase::Playing(game)
    }

    /// Tells what picks the level, if it is not fixed, of a frame of play now shown,
    /// for which the player `worked` so long before drawing it, and has the renderer
    /// and the terrain draw as it says.
    fn pick_detail(&mut self, game: &Game, worked: std::time::Duration) {
        let (Some(automatic), Some(view)) = (self.automatic.as_mut(), self.view.as_mut()) else {
            return;
        };
        let now = Instant::now();
        let Some(last) = self.last_shown.replace(now) else {
            return;
        };
        let change = automatic.frame(FrameTimes {
            interval: (now - last).as_secs_f64(),
            work: worked.as_secs_f64(),
            device: view.renderer.device_time(),
        });
        if let Some(change) = change {
            self.detail = change.to.detail();
            view.renderer.set_detail(self.detail);
            game.terrain.borrow_mut().set_detail(&self.detail);
            game.effects.borrow_mut().set_detail(&self.detail);
            self.timings.mark(&format!(
                "quality level {} to {}: a frame took {:.1} ms to draw",
                change.from.number(),
                change.to.number(),
                change.took * 1000.0
            ));
        }
    }

    /// Draws the loading screen on `step`, `share` of the way along if that is
    /// known, over `frame`.
    fn draw_loading(&mut self, step: Step, share: Option<f32>, frame: &Frame) {
        let time = self.opened.elapsed().as_secs_f64();
        let Some(view) = self.view.as_mut() else {
            return;
        };
        self.timings.step(step.words());
        let size = view.size();
        let name = &self.setup.name;
        self.timings.part("draw", || {
            view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
                screen::draw(ui, name, &Shown::Loading(step.words(), share), time)
            });
            view.renderer.render(frame);
        });
    }

    /// Draws the fault screen, over the game if there is one. Returns the player's
    /// choice, if one was made.
    fn draw_failure(&mut self, fault: &Fault, game: Option<&Game>) -> Option<Choice> {
        let time = self.opened.elapsed().as_secs_f64();
        let view = self.view.as_mut()?;
        let size = view.size();
        let name = &self.setup.name;
        let shown = Shown::Failed(fault, game.is_some());
        let choice = view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
            screen::draw(ui, name, &shown, time)
        });
        let frame = game.map_or_else(empty_frame, |game| game.picture(None, 0.0, &mut || false));
        view.renderer.render(&frame);
        if self.setup.hidden {
            if let Some(path) = &self.setup.screenshot {
                if let Err(error) = capture(view.renderer.as_mut(), &frame, path) {
                    eprintln!("placewright-player: {error}");
                }
            }
        }
        choice
    }

    /// Acts on the player's choice on the fault screen.
    fn chosen(
        &mut self,
        choice: Option<Choice>,
        words: String,
        fault: Fault,
        game: Option<Box<Game>>,
        event_loop: &ActiveEventLoop,
    ) -> Phase {
        match choice {
            None => Phase::Failed { words, fault, game },
            Some(Choice::Retry) => {
                if let Some(game) = game {
                    self.leave(*game);
                }
                Phase::Opening
            }
            Some(Choice::Close) => {
                self.end_failed(words.clone(), true, event_loop);
                Phase::Failed { words, fault, game }
            }
        }
    }

    /// Ends the run at a fault, which the player was shown or not.
    fn end_failed(&mut self, words: String, shown: bool, event_loop: &ActiveEventLoop) {
        self.failure = Some((words, shown));
        event_loop.exit();
    }

    /// Writes the loading screen as it is drawn over `frame`, if its picture was
    /// asked for and not yet taken.
    fn take_loading_screenshot(&mut self, frame: &Frame) {
        let (Some(path), Some(view)) = (self.setup.loading_screenshot.take(), self.view.as_mut())
        else {
            return;
        };
        if let Err(error) = capture(view.renderer.as_mut(), frame, &path) {
            eprintln!("placewright-player: {error}");
        }
    }

    /// Closes a game's connection and waits until its seat is given up.
    fn leave(&mut self, game: Game) {
        let Game {
            client,
            server,
            user,
            ..
        } = game;
        drop(client);
        self.left = self
            .left
            .clone()
            .and(leave(&mut *self.coordinator, roles::GAME, server, user));
    }

    /// The game being played or shown behind a fault, if there is one.
    fn game_mut(&mut self) -> Option<&mut Game> {
        match &mut self.phase {
            Phase::Playing(game) => Some(game.as_mut()),
            Phase::Failed {
                game: Some(game), ..
            } => Some(game.as_mut()),
            _ => None,
        }
    }

    /// The game being played, once the world is shown: the one input goes to.
    fn shown_game(&mut self) -> Option<&mut Game> {
        match &mut self.phase {
            Phase::Playing(game) if game.shown => Some(game.as_mut()),
            _ => None,
        }
    }
}

/// Draws `frame` off screen, with the overlay, and writes it to `path`.
fn capture(renderer: &mut dyn Renderer, frame: &Frame, path: &str) -> Result<(), String> {
    renderer
        .capture(frame)
        .map_err(|error| error.to_string())
        .and_then(|picture| save_png(path, &picture))
        .map_err(|error| format!("cannot save `{path}`: {error}"))
}

impl Game {
    /// Runs the client's frame and the steps that are due, and says what to draw.
    /// The work spread over frames, building the terrain's body and decoding and
    /// handing over images, stops once `budget` is spent.
    fn step(
        &mut self,
        view: &mut View,
        focused: bool,
        budget: &Budget,
        timings: &mut Timings,
    ) -> Result<Frame, String> {
        let now = self.started.elapsed().as_secs_f64();
        let passed = (now - self.last_frame.replace(now).unwrap_or(now)).clamp(0.0, 0.25);
        // The simulation steps that are due, then input and the render step, then the
        // picture. The picture must show the tree as the render step saw it, or the
        // camera a script places there trails a moving character by a frame's steps.
        // It is the same cycle as input, render step, picture, simulation: the
        // simulation only falls at the start of the next frame, not the end of this.
        // Before any of it what the server sent is taken; after the steps it is told
        // where the client's simulation put the character.
        let steps = self.pace.steps_due(now);
        let delta = std::mem::take(&mut self.motion);
        if delta != [0.0, 0.0] {
            self.client.runtime.push_input(InputEvent::MouseMove {
                position: self.pointer,
                delta,
            });
        }
        self.client.set_into_next(self.pace.into_next());
        // The work spread over frames is of three kinds: building the terrain's body,
        // meshing the terrain, and the images. Those with some take turns at the
        // frame's budget, so none holds the others back; one that comes later in the
        // frame has what the one whose turn it is leaves, once that one has nothing
        // left. A frame overruns its budget by one piece at most.
        let has = |game: &Game, work: Work| match work {
            Work::Body => game.client.terrain_waiting() > 0,
            Work::Mesh => game.terrain.borrow().waiting() > 0,
            Work::Images => game.images.pending() + game.images.ready() > 0,
            Work::Graphics => game.graphics_left > 0,
        };
        let turn = self.turn.next(|work| has(self, work));
        self.turn = turn.unwrap_or(self.turn);
        let mine = |game: &Game, work: Work| Work::may(work, turn, |work| has(game, work));
        let building = mine(self, Work::Body);
        timings.part("terrain body", || {
            self.client.build_terrain(&mut || building && budget.more())
        });
        timings.part("client", || self.client.frame(steps, passed))?;
        self.camera.advance(passed as f32);
        let pointer = self.apply_pointer_mode(view, focused);
        let meshing = mine(self, Work::Mesh);
        let mut frame = timings.part("picture and terrain mesh", || {
            self.picture(pointer, passed, &mut || meshing && budget.more())
        });
        frame.gui = timings.part("interface", || {
            let mut gui = self.client.runtime.gui();
            let layers = self.gui.paint(&mut gui, &mut self.images, &frame.lighting);
            self.gui.deliver(view.renderer.as_mut());
            layers
        });
        let images_turn = mine(self, Work::Images);
        // An image asked for now is drawn once it has come; until then its surface is
        // not drawn.
        self.images.want_frame(&frame);
        if let Some(warning) = self.terrain.borrow_mut().take_warning() {
            eprintln!("placewright-player: {warning}");
        }
        let warnings = timings.part("images", || {
            self.images
                .poll_within(now, &mut budget.in_turn(images_turn))
        });
        for warning in warnings {
            eprintln!("placewright-player: {warning}");
        }
        timings.part("images to the renderer", || {
            self.images
                .deliver_within(view.renderer.as_mut(), &mut budget.in_turn(images_turn))
        });
        let graphics_turn = mine(self, Work::Graphics);
        self.graphics_left = timings
            .part("graphics", || {
                view.renderer
                    .prepare(&frame, &mut budget.in_turn(graphics_turn))
            })
            .map_err(|error| error.to_string())?;
        Ok(frame)
    }

    /// What the client's tree looks like now. The terrain's chunks that wait are
    /// meshed while `more` says so, and the effects run on by `passed` seconds.
    fn picture(
        &self,
        pointer: Option<Pointer>,
        passed: f64,
        more: &mut dyn FnMut() -> bool,
    ) -> Frame {
        let camera = self.place_camera().unwrap_or_else(|| self.camera.camera());
        let asked = self.client.take_effect_commands();
        let model = self.client.runtime.model().borrow();
        let (blocks, highlights) = placewright_scene::blocks_and_highlights(&model);
        let effects = self
            .effects
            .borrow_mut()
            .read(&model, &camera, passed, &asked);
        Frame {
            clear: BACKGROUND,
            camera,
            lighting: placewright_scene::lighting(&model),
            blocks,
            highlights,
            terrain: self.terrain.borrow_mut().read_within(&model, more),
            time: self.client.runtime.time(),
            vignette: placewright_scene::death_vignette(self.client.dying()),
            effects,
            post: placewright_scene::post(&model, self.client.runtime.time()),
            gui: Vec::new(),
            pointer,
        }
    }

    /// Delivers the recorded input that is due. Returns the pictures to write of
    /// this frame and whether the recording ends the run.
    fn replay_due(&mut self) -> (Vec<String>, bool) {
        let mut shots = Vec::new();
        let mut close = false;
        let time = self.client.runtime.time();
        let due = self.replay.as_mut().map(|replay| replay.due(time));
        for action in due.unwrap_or_default() {
            match action {
                Action::Input(InputEvent::MouseMove { delta, .. }) => {
                    // A held pointer reports movement and stays where it is.
                    if !self.locked() {
                        self.pointer = [self.pointer[0] + delta[0], self.pointer[1] + delta[1]];
                    }
                    self.client.runtime.push_input(InputEvent::MouseMove {
                        position: self.pointer,
                        delta,
                    });
                }
                Action::Input(event) => self.client.runtime.push_input(event),
                Action::Text(text) => {
                    for letter in text.chars() {
                        self.client.runtime.push_input(InputEvent::Text(letter));
                    }
                }
                Action::Screenshot(path) => shots.push(path),
                Action::Close => close = true,
            }
        }
        (shots, close)
    }

    /// The place's camera, which the camera scripts move. With `--fly` it is used
    /// only once a script has taken it over by making it `Scriptable`; until then
    /// the picture comes from the free camera.
    fn place_camera(&self) -> Option<placewright_render::Camera> {
        let view = self.client.runtime.camera()?;
        let model = self.client.runtime.model().borrow();
        if !self.fly {
            return placewright_scene::camera(&model);
        }
        let scriptable = model
            .class_db()
            .enum_item("CameraType", "Scriptable")?
            .value;
        match model.get(view.instance, "CameraType").ok()? {
            Value::Enum(item) if item.value == scriptable => placewright_scene::camera(&model),
            _ => None,
        }
    }

    /// Holds, frees, hides or shows the pointer as scripts last asked, and says what
    /// pointer the picture is to hold.
    ///
    /// A free pointer is the window system's, wearing our image. A held one is hidden
    /// and drawn in the picture instead, where it stays exactly still and moves with
    /// the camera's own frame; the real one is put back under it every frame, and what
    /// the mouse did in between still arrives as movement of the device.
    fn apply_pointer_mode(&mut self, view: &View, focused: bool) -> Option<Pointer> {
        let wanted = (
            self.client.runtime.mouse_behavior(),
            self.client.runtime.mouse_icon_enabled(),
            self.client.runtime.mouse_icon(),
        );
        if wanted != self.pointer_mode {
            let size = view.window.inner_size();
            let was_held_at = self.held_at;
            self.held_at = match wanted.0 {
                MouseBehavior::Default => None,
                MouseBehavior::LockCenter => {
                    Some([size.width as f32 / 2.0, size.height as f32 / 2.0])
                }
                // Where it was when it was first held.
                MouseBehavior::LockCurrentPosition => Some(self.held_at.unwrap_or(self.pointer)),
            };
            // A platform that cannot hold the pointer leaves it free.
            let _ = view.window.set_cursor_grab(match self.held_at {
                Some(_) => CursorGrabMode::Confined,
                None => CursorGrabMode::None,
            });
            // A window system may keep a held, hidden pointer somewhere of its own:
            // Windows keeps it at the middle of the window. Once it is let go it is put
            // back where it was held, before it is shown.
            if let (Some(at), None, true) = (was_held_at, self.held_at, focused) {
                let _ = view
                    .window
                    .set_cursor_position(PhysicalPosition::new(f64::from(at[0]), f64::from(at[1])));
            }
            view.window
                .set_cursor_visible(wanted.1 && self.held_at.is_none());
            // A name no pointer was made for shows the usual one.
            let cursor = view
                .cursors
                .iter()
                .find(|cursor| cursor.name == wanted.2)
                .or_else(|| view.cursors.iter().find(|cursor| cursor.name == ARROW));
            match cursor {
                Some(cursor) => view.window.set_cursor(cursor.system.clone()),
                None => view.window.set_cursor(CursorIcon::Default),
            }
            self.pointer_image = cursor.map(|cursor| (cursor.name, cursor.hot, cursor.size));
            self.pointer_mode = wanted;
        }
        if self.pointer_mode.0 == MouseBehavior::LockCenter {
            // The window may have changed size.
            let size = view.window.inner_size();
            self.held_at = Some([size.width as f32 / 2.0, size.height as f32 / 2.0]);
        }
        let at = self.held_at?;
        self.pointer = at;
        if focused {
            let _ = view
                .window
                .set_cursor_position(PhysicalPosition::new(f64::from(at[0]), f64::from(at[1])));
        }
        let (name, hot, size) = self.pointer_image?;
        self.pointer_mode.1.then(|| Pointer {
            image: name.into(),
            position: [at[0] - hot[0], at[1] - hot[1]],
            size,
        })
    }

    fn locked(&self) -> bool {
        self.pointer_mode.0 != MouseBehavior::Default
    }

    /// Takes in what the window says, as input for the game.
    fn window_event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    if let Some(control) = control_of(key) {
                        self.camera.hold(control, event.state.is_pressed());
                    }
                    if let Some(key) = input::key(key) {
                        self.client.runtime.push_input(if event.state.is_pressed() {
                            InputEvent::KeyDown(key)
                        } else {
                            InputEvent::KeyUp(key)
                        });
                    }
                }
                // What the key types, by the user's own layout.
                let typed = event.text.as_deref().filter(|_| event.state.is_pressed());
                for letter in typed.unwrap_or_default().chars() {
                    self.client.runtime.push_input(InputEvent::Text(letter));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                if *button == MouseButton::Right {
                    self.camera.hold(Control::Look, pressed);
                }
                if let Some(button) = input::button(*button) {
                    self.client.runtime.push_input(if pressed {
                        InputEvent::MouseButtonDown(button)
                    } else {
                        InputEvent::MouseButtonUp(button)
                    });
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // While the pointer is held it stays where it is held, and movement
                // comes from the device instead.
                if !self.locked() {
                    let position = [position.x as f32, position.y as f32];
                    let delta = [position[0] - self.pointer[0], position[1] - self.pointer[1]];
                    self.pointer = position;
                    self.client
                        .runtime
                        .push_input(InputEvent::MouseMove { position, delta });
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => *lines,
                    MouseScrollDelta::PixelDelta(pixels) => pixels.y as f32 / 120.0,
                };
                self.client
                    .runtime
                    .push_input(InputEvent::MouseWheel(notches));
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.camera.release_all();
                }
                self.client.runtime.push_input(if *focused {
                    InputEvent::FocusGained
                } else {
                    InputEvent::FocusLost
                });
            }
            _ => {}
        }
    }
}

/// Writes a picture as a PNG file.
fn save_png(path: &str, picture: &Image) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        picture.width(),
        picture.height(),
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer
        .write_image_data(picture.rgba())
        .map_err(|error| error.to_string())?;
    writer.finish().map_err(|error| error.to_string())
}

/// The camera control a key works, if any.
fn control_of(key: KeyCode) -> Option<Control> {
    Some(match key {
        KeyCode::KeyW => Control::Forward,
        KeyCode::KeyS => Control::Back,
        KeyCode::KeyA => Control::Left,
        KeyCode::KeyD => Control::Right,
        KeyCode::KeyE => Control::Up,
        KeyCode::KeyQ => Control::Down,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Control::Fast,
        _ => return None,
    })
}

impl App {
    /// Takes the graphics device once its thread has made it, and readies the window
    /// with it: the renderer, the pointers and the screens drawn over the picture.
    fn take_graphics(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.opening.as_ref() else {
            return;
        };
        let attached = match self.graphics.take(window) {
            Ok(graphics::Taken::Waiting) => return,
            Ok(graphics::Taken::Attached(attached, at)) => {
                self.timings.mark_at("made the graphics device", at);
                attached
            }
            Err(error) => {
                // No window to show it in: the message box shows it instead.
                self.opening = None;
                self.failure = Some((error, false));
                event_loop.exit();
                return;
            }
        };
        let Some(window) = self.opening.take() else {
            return;
        };
        let mut renderer = WgpuRenderer::attached(*attached);
        // Pipelines are made on threads of their own, started at once.
        renderer.set_runner(graphics::runner());
        renderer.set_detail(self.detail);
        self.timings.mark("made the renderer");
        let cursors = placewright_scene::cursors::all()
            .into_iter()
            .filter_map(|(name, image, hot)| {
                renderer.set_image(name, &image);
                let source = CustomCursor::from_rgba(
                    image.rgba().to_vec(),
                    u16::try_from(image.width()).ok()?,
                    u16::try_from(image.height()).ok()?,
                    u16::try_from(hot[0]).ok()?,
                    u16::try_from(hot[1]).ok()?,
                )
                .ok()?;
                Some(Cursor {
                    name,
                    system: event_loop.create_custom_cursor(source),
                    hot: [hot[0] as f32, hot[1] as f32],
                    size: [image.width() as f32, image.height() as f32],
                })
            })
            .collect();
        let ui = Ui::new(window.scale_factor() as f32);
        let view = View {
            renderer: Box::new(renderer),
            window,
            cursors,
            ui,
        };
        eprintln!(
            "placewright-player: drawing with {}",
            view.renderer.description()
        );
        // A display that shows fewer than 60 pictures a second gives each frame longer.
        let display = view.window.current_monitor();
        let rate = display.and_then(|display| display.refresh_rate_millihertz());
        if let (Some(rate), Some(automatic)) = (rate, self.automatic.as_mut()) {
            automatic.set_display(1000.0 / f64::from(rate));
        }
        self.view = Some(view);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() || self.opening.is_some() {
            return;
        }
        // The window is shown once its first frame is drawn, so it never shows a
        // blank or stale picture while the device is readied.
        let attributes = Window::default_attributes()
            .with_title(self.setup.title.clone())
            .with_visible(false);
        let attributes = match self.setup.size {
            Some((wide, high)) => attributes.with_inner_size(PhysicalSize::new(wide, high)),
            None => attributes.with_inner_size(LogicalSize::new(1280.0, 720.0)),
        };
        match event_loop.create_window(attributes) {
            Ok(window) => {
                self.timings.mark("opened the window");
                // Its surface is made, and given to the graphics thread, as soon as
                // that thread has what it is made with.
                self.opening = Some(Arc::new(window));
            }
            Err(error) => {
                // No window to show it in: the message box shows it instead.
                self.failure = Some((format!("cannot open a window: {error}"), false));
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(view) = self.view.as_mut() {
            view.ui.window_event(&event);
        }
        match &event {
            WindowEvent::CloseRequested => {
                // Closing the window at a fault is the same as **Close**; at any other
                // time it ends the game, or the join, which is dropped.
                if let Phase::Failed { words, .. } = &self.phase {
                    let words = words.clone();
                    self.end_failed(words, true, event_loop);
                } else {
                    event_loop.exit();
                }
                return;
            }
            WindowEvent::Resized(size) => {
                if let Some(view) = self.view.as_mut() {
                    view.renderer.resize(size.width, size.height);
                    view.window.request_redraw();
                }
                if size.width > 0 && size.height > 0 {
                    if let Some(game) = self.game_mut() {
                        game.client
                            .runtime
                            .set_viewport_size([size.width as f32, size.height as f32]);
                    }
                }
                return;
            }
            WindowEvent::RedrawRequested => {
                self.frame(event_loop);
                return;
            }
            WindowEvent::Focused(focused) => self.focused = *focused,
            WindowEvent::KeyboardInput { event: key, .. }
                if key.state.is_pressed() && matches!(self.phase, Phase::Failed { .. }) =>
            {
                // Enter tries again and Escape closes, as the buttons do.
                let choice = match key.physical_key {
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => Choice::Retry,
                    PhysicalKey::Code(KeyCode::Escape) => Choice::Close,
                    _ => return,
                };
                if let Phase::Failed { words, fault, game } =
                    std::mem::replace(&mut self.phase, Phase::Opening)
                {
                    self.phase = self.chosen(Some(choice), words, fault, game, event_loop);
                }
                return;
            }
            _ => {}
        }
        if let Some(game) = self.shown_game() {
            game.window_event(&event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Every frame is driven from here, once the events that have come are taken.
        // A frame drawn only when the window system asks for a repaint is held back
        // for as long as input keeps coming, which a moving mouse does: the picture
        // then stands still for several frames at a time while the camera turns.
        if self.view.is_none() {
            self.take_graphics(event_loop);
        }
        if self.view.is_none() {
            // The loop is kept from spinning while the device is readied.
            if !event_loop.exiting() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            return;
        }
        let started = Instant::now();
        self.frame(event_loop);
        // The window is shown once its first frame is drawn.
        if !self.visible {
            self.visible = true;
            if !self.setup.hidden {
                if let Some(view) = &self.view {
                    view.window.set_visible(true);
                }
            }
        }
        // Showing a picture waits for the display. Where it does not, as for a window
        // that is minimised, the loop is kept from spinning; a hidden window's never
        // does, and keeps a display's pace once the game is shown, as it waits a turn
        // a frame under the loading screen already.
        let shortest = match (self.setup.hidden, self.shown_game().is_some()) {
            (false, _) => SHORTEST_FRAME,
            (true, true) if self.setup.unpaced => std::time::Duration::ZERO,
            (true, true) => HIDDEN_FRAME,
            (true, false) => std::time::Duration::ZERO,
        };
        if let Some(left) = shortest.checked_sub(started.elapsed()) {
            std::thread::sleep(left);
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(game) = self.shown_game() else {
            return;
        };
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event {
            game.camera.mouse_moved(x as f32, y as f32);
            // A mouse reports many times a frame: the movement is added up and told
            // once, with the frame.
            if game.locked() {
                game.motion = [game.motion[0] + x as f32, game.motion[1] + y as f32];
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Let go of the renderer and the window while the event loop is still alive.
        self.view = None;
    }
}

/// The default animations a developer has put beside the place to play in place of
/// the bundled ones: `animations/idle.rbxm`, `walk`, `jump`, `fall`, `swim` and
/// `swimidle`, each made in Studio and saved as `.rbxm` or `.rbxmx`. One that is absent keeps the bundled clip.
fn own_default_animations(place: &str) -> Result<Vec<(String, Clip)>, String> {
    let folder = Path::new(place).with_file_name("animations");
    let mut clips = Vec::new();
    for (name, id) in [
        ("idle", bundled::IDLE),
        ("walk", bundled::WALK),
        ("jump", bundled::JUMP),
        ("fall", bundled::FALL),
        ("swim", bundled::SWIM),
        ("swimidle", bundled::SWIM_IDLE),
    ] {
        for extension in ["rbxm", "rbxmx"] {
            let file = folder.join(name).with_extension(extension);
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            let clip = placewright_place::read_animation(&bytes).map_err(|error| {
                format!("cannot read the animation `{}`: {error}", file.display())
            })?;
            println!("playing `{}` as the default {name}", file.display());
            clips.push((id.to_owned(), clip));
            break;
        }
    }
    Ok(clips)
}

/// Why a run failed: words for the player, and whether the window has shown them.
struct Failure {
    words: String,
    shown: bool,
}

impl From<String> for Failure {
    fn from(words: String) -> Failure {
        Failure {
            words,
            shown: false,
        }
    }
}

impl From<&str> for Failure {
    fn from(words: &str) -> Failure {
        Failure::from(words.to_owned())
    }
}

fn run(options: &Options) -> Result<(), Failure> {
    let timings = Timings::new(options.timings);
    // The graphics device is made while the rest starts and the window opens.
    // A window no one sees does not wait for the display.
    let present = if options.hidden {
        Present::Unsynced
    } else {
        Present::Synced
    };
    let graphics = graphics::Coming::start(options.gpu, present, options.device_timings)?;
    // Read every file before anything runs, so a bad path fails cleanly.
    let mut sources = Vec::new();
    for path in &options.scripts {
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read `{path}`: {error}"))?;
        sources.push((path.clone(), source));
    }
    // A game with no place file and no coordinator to join is the one in this
    // program's pack; one joining may still find its client pack there.
    let program = std::env::current_exe()
        .map_err(|error| format!("cannot find this program's own file: {error}"))?;
    // A client made for a hosted game joins the coordinator its join file names.
    let from_file;
    let options = match (&options.place, &options.join) {
        (None, None) => match pack::join_file(&program)? {
            Some((coordinator, key)) => {
                from_file = Options {
                    join: Some(coordinator),
                    game_key: Some(key),
                    ..options.clone()
                };
                &from_file
            }
            None => options,
        },
        _ => options,
    };
    let found = match &options.place {
        Some(_) => options.pack.clone().map(pack::Found::Given),
        None => pack::find(options.pack.as_deref(), &program),
    };
    if options.place.is_none() && options.join.is_none() && found.is_none() {
        return Err(pack::missing(&program).into());
    }
    // A game's pack gives the build it says and compares, so that a copy of another
    // build of the same game is refused.
    // Its name and where it keeps saves are read here too, at startup only.
    let index = match &found {
        Some(found) => {
            let index = pack::index_of(found)?;
            timings.mark("read the pack's index");
            placewright_roles::build::set_game(&index.build)?;
            Some(index)
        }
        None => None,
    };
    let saves = index.as_ref().and_then(|index| index.saves.as_ref());
    let mut clips = Vec::new();
    for (id, path) in &options.animations {
        let bytes =
            std::fs::read(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
        let clip = placewright_place::read_animation(&bytes)
            .map_err(|error| format!("cannot read the animation `{path}`: {error}"))?;
        clips.push((id.clone(), clip));
    }
    if let Some(place) = &options.place {
        clips.extend(own_default_animations(place)?);
    }

    let replay = match &options.input {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("cannot read `{path}`: {error}"))?;
            let replay = Replay::parse(&text).map_err(|error| format!("`{path}`, {error}"))?;
            if options.screenshot.is_some() && options.frames.is_none() && !replay.closes() {
                return Err(
                    format!("`--screenshot` needs `--frames`, or a `close` in `{path}`").into(),
                );
            }
            Some(replay)
        }
        None => None,
    };

    let mut server_scripts = Vec::new();
    for path in &options.server_scripts {
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read `{path}`: {error}"))?;
        server_scripts.push((path.clone(), source));
    }

    // The roles are wired here and nowhere else. The game starts the same way in
    // every wiring: log in, ask the coordinator to join, connect to the server.
    let server_failed = Arc::new(AtomicBool::new(false));
    // A packaged game played here starts in its pack's start place, which its server
    // reads as it starts, and keeps its saves where its pack says, else under its
    // own name: the one its pack gives, else the executable's.
    let game_name = match &options.place {
        Some(_) => None,
        None => index
            .as_ref()
            .and_then(|index| index.game.clone())
            .or_else(|| found.as_ref().map(pack::Found::game_name)),
    };
    let mut title = game_name
        .clone()
        .unwrap_or_else(|| "PlaceWright".to_owned());
    let mut hosting = None;
    let roles = match &options.join {
        None => {
            let (place, save) = match (&options.place, &found) {
                (Some(place), _) => (roles::PlaceFrom::File(place.clone()), save_folder(place)),
                (None, Some(found)) => {
                    let name = game_name.clone().unwrap_or_default();
                    (
                        roles::PlaceFrom::Pack {
                            name: name.clone(),
                            found: found.clone(),
                        },
                        pack::save_folder(saves, &name, &program),
                    )
                }
                (None, None) => return Err(pack::missing(&program).into()),
            };
            let save = match &options.save {
                Some(folder) => PathBuf::from(folder),
                None => save?,
            };
            let setup = ServerSetup {
                place,
                scripts: server_scripts,
                failed: Arc::clone(&server_failed),
            };
            if options.host {
                let ip = options
                    .host_address
                    .or_else(roles::local_network_address)
                    .ok_or(
                        "this machine is on no local network, so friends cannot reach it: \
                         connect it to one, or give `--host-address`",
                    )?;
                let (roles, host) = Roles::hosting(setup, &save, ip)?;
                // The one line on standard output about it, and the title, show the
                // code friends join with.
                println!("join code {}", host.code);
                eprintln!(
                    "placewright-player: friends on this network join with the code {}",
                    host.code
                );
                title = format!("{title} - friends join with {}", host.code);
                hosting = Some(host);
                roles
            } else {
                Roles::single_player(setup, &save)?
            }
        }
        Some(coordinator) => {
            // The guest's key is kept in the save folder.
            let save = match (&options.save, &game_name) {
                (Some(folder), _) => PathBuf::from(folder),
                (None, Some(name)) => pack::save_folder(saves, name, &program)?,
                (None, None) => joined_save_folder(coordinator)?,
            };
            let code = (!coordinator.contains("://") && options.game_key.is_none())
                .then(|| placewright_http::JoinCode::parse(coordinator))
                .transpose()?;
            match code {
                Some(code) => Roles::joining_code(&code, &save)?,
                None => {
                    let key = options
                        .game_key
                        .as_deref()
                        .map(GamePublicKey::from_argument)
                        .transpose()?;
                    Roles::joining(coordinator, key, &save)?
                }
            }
        }
    };
    // The game's content that every join needs, the default clips before any script
    // asks for one, and the window's icon are read on a thread of their own while the
    // window opens: given no pack, the engine's own is made, which takes a while.
    // Images come while the loading screen is shown.
    let content = {
        let found = found.clone();
        // A place played with no pack takes the files of the assets folder beside it.
        let loose = match (&options.place, &found) {
            (Some(place), None) => Some(Path::new(place).with_file_name("assets")),
            _ => None,
        };
        std::thread::Builder::new()
            .name("content".to_owned())
            .spawn(move || pack::Content::read(found.as_ref(), loose.as_deref()))
            .map_err(|error| format!("cannot start reading the game's files: {error}"))?
    };

    timings.mark("started the game's roles");
    let event_loop = EventLoop::new().map_err(|error| format!("cannot start: {error}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        setup: Setup {
            name: game_name.unwrap_or_else(|| "PlaceWright".to_owned()),
            title,
            found,
            clips,
            sources,
            fly: options.fly,
            hidden: options.hidden,
            unpaced: options.unpaced,
            size: options.size,
            replay,
            screenshot: options.screenshot.clone(),
            loading_screenshot: options.loading_screenshot.clone(),
        },
        coordinator: roles.coordinator,
        connector: roles.connector,
        failed: Rc::new(Cell::new(false)),
        view: None,
        phase: Phase::Opening,
        content: Coming::Thread(Some(content)),
        opened: Instant::now(),
        client_started: Instant::now(),
        focused: false,
        frames_left: options.frames,
        failure: None,
        left: Ok(()),
        timings,
        detail: match options.quality {
            Quality::Fixed(level) => level.detail(),
            Quality::Automatic => Automatic::new().level().detail(),
        },
        automatic: (options.quality == Quality::Automatic).then(Automatic::new),
        last_shown: None,
        graphics,
        opening: None,
        visible: false,
    };
    let ran = event_loop
        .run_app(&mut app)
        .map_err(|error| format!("the window failed: {error}"));
    app.timings.tell_summary();
    // Closing the window closes the client's connection, and the run waits until the
    // coordinator is done with the seat.
    if let Phase::Playing(game)
    | Phase::Failed {
        game: Some(game), ..
    } = std::mem::replace(&mut app.phase, Phase::Opening)
    {
        app.leave(*game);
    }
    // Then the friends' game stops, and each friend still in it is told why.
    drop(hosting);
    ran?;
    match app.failure {
        Some((words, shown)) => Err(Failure { words, shown }),
        None => match app.left {
            Err(error) => Err(error.into()),
            Ok(()) if app.failed.get() || server_failed.load(Ordering::Relaxed) => {
                Err("a script raised an error, or the game server failed".into())
            }
            Ok(()) => Ok(()),
        },
    }
}

/// Waits, once the client's connection has closed, until the coordinator is done
/// with the user's seat, as far as the player can see: with a coordinator in this
/// process, until it has heard from the server that the user left, and then until
/// that server, if it was asked to stop for it, has stopped.
fn leave(
    coordinator: &mut dyn CoordinatorLink,
    game: GameId,
    server: ServerId,
    user: UserId,
) -> Result<(), String> {
    for _ in 0..LEAVE_TURNS {
        if coordinator.poll_left(game, server, user) {
            return Ok(());
        }
        std::thread::sleep(LEAVE_TURN);
    }
    Err("the game server did not hear the player leave".to_owned())
}

/// Where a player joining a coordinator keeps its guest key when no folder is
/// given: the user's own application data, in `PlaceWright`, in a folder named for
/// the coordinator's host and port.
fn joined_save_folder(coordinator: &str) -> Result<PathBuf, String> {
    let name: String = coordinator
        .split("://")
        .last()
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    placewright_store::save_folder(Path::new("PlaceWright").join(name))
        .ok_or_else(|| "there is no folder to save in: give one with `--save`".to_owned())
}

/// Where a place opened from a file saves when no folder is given: the user's own
/// application data, in `PlaceWright`, in a folder named for the place file.
fn save_folder(place: &str) -> Result<PathBuf, String> {
    let name = Path::new(place).file_stem().unwrap_or_default();
    placewright_store::save_folder(Path::new("PlaceWright").join(name))
        .ok_or_else(|| "there is no folder to save in: give one with `--save`".to_owned())
}

fn main() -> ExitCode {
    notice::attach_console();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let options = match parse(&args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("placewright-player: {error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure { words, shown }) => {
            if !shown {
                eprintln!("placewright-player: {words}");
            }
            // A game started with no arguments was opened by a player, who may see no
            // console: words the window could not show are shown in a box.
            if args.is_empty() && !shown {
                notice::show(&words);
            }
            ExitCode::FAILURE
        }
    }
}
