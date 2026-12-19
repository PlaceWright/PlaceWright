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

mod fly_camera;
mod input;
mod notice;
mod pack;
mod replay;
mod roles;
#[cfg(test)]
mod tests;

// The game server and what both sides share, from the crate the server executable
// is built from, under the names the rest of the player uses.
use placewright_server::{face, hearing, host, pace, server};
// The client, which the browser client runs too.
use placewright_client as client;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use placewright_core::Value;
use placewright_http::GamePublicKey;
use placewright_render::{Color, Frame, Image, Pointer, Renderer, WgpuRenderer};
use placewright_rig::{bundled, Clip};
use placewright_roles::{CoordinatorLink, GameId, ServerId, UserId};
use placewright_scene::cursors::ARROW;
use placewright_scene::images::ImageFeed;
use placewright_script::{InputEvent, MouseBehavior, Outcome};
use placewright_starter::defaults::Wanted;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, CursorIcon, CustomCursor};
use winit::window::{Window, WindowId};

use client::Client;
use fly_camera::{Control, FlyCamera};
use pace::Pace;
use replay::{Action, Replay};
use roles::{Roles, ServerSetup};

/// What the window shows until there is a sky to draw.
const BACKGROUND: Color = Color::new(0.45, 0.62, 0.84);

/// Where the free camera starts: above the ground, back from the
/// middle and looking at it.
const START: ([f32; 3], [f32; 3]) = ([0.0, 14.0, 28.0], [0.0, 0.0, 0.0]);

/// How long the player waits for the coordinator to answer its join: one elsewhere
/// may start a server for it first.
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

/// How many times the client asks for the server's answer to its join, and how long
/// it waits between two.
const JOIN_TURNS: u32 = 600;
const JOIN_TURN: std::time::Duration = std::time::Duration::from_millis(5);

/// How many times the run asks the coordinator, once the client has gone, whether it
/// has heard so, and how long it waits between two.
const LEAVE_TURNS: u32 = 600;
const LEAVE_TURN: std::time::Duration = std::time::Duration::from_millis(5);

const USAGE: &str = "usage: placewright-player <place> [--script <file.luau>]...
                          [--server-script <file.luau>]... [--frames N]
                          [--screenshot <file.png>] [--input <file>] [--fly]
                          [--hidden] [--save <folder>]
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
  --frames N           close by itself after N frames, for automated checks
  --screenshot <file>  write the last frame to this PNG file; needs --frames, or
                       an --input file that closes the window
  --input <file>       deliver the timed keyboard and mouse events in this file
  --fly                for development: leave out the default control and camera
                       scripts and look through a free camera instead
  --hidden             do not show the window: for automated checks, which still
                       draw every frame and can take screenshots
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
    input: Option<String>,
    fly: bool,
    /// Whether the window is kept off the screen.
    hidden: bool,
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
    let mut input = None;
    let mut fly = false;
    let mut hidden = false;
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
            "--input" => input = Some(rest.next().ok_or("`--input` needs a file")?.clone()),
            "--fly" => fly = true,
            "--animation" => {
                let (id, file) = rest
                    .next()
                    .and_then(|pair| pair.split_once('='))
                    .ok_or("`--animation` needs <id>=<file>, such as rbxassetid://1=walk.rbxm")?;
                animations.push((id.to_owned(), file.to_owned()));
            }
            "--hidden" => hidden = true,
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
        input,
        fly,
        hidden,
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

struct Player {
    client: Client,
    /// The images the pictures name, from the game's pack.
    images: ImageFeed,
    started: Instant,
    pace: Pace,
    camera: FlyCamera,
    /// Whether the picture comes from the free camera: only with `--fly`.
    fly: bool,
    /// Whether the window is kept off the screen.
    hidden: bool,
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
    /// The pointer now shown: its name, its point and its size.
    pointer_image: Option<(&'static str, [f32; 2], [f32; 2])>,
    /// Whether the window has the keyboard, so the pointer is its to hold.
    focused: bool,
    view: Option<View>,
    frames_left: Option<u64>,
    screenshot: Option<String>,
    failure: Option<String>,
    /// The window's title.
    title: String,
}

impl Player {
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = self.started.elapsed().as_secs_f64();
        let passed = (now - self.last_frame.replace(now).unwrap_or(now)).clamp(0.0, 0.25);
        let (mut shots, mut close) = self.replay_due();
        // The simulation steps that are due, then input and the render step, then the
        // picture. The picture must show the tree as the render step saw it, or the
        // camera a script places there trails a moving character by a frame's steps.
        // It is the same cycle as input, render step, picture, simulation: the
        // simulation only falls at the start of the next frame, not the end of this.
        // Before any of it what the server sent is taken; after the steps it is told
        // where the client's simulation put the character.
        let steps = self.pace.steps_due(now);
        if let Err(error) = self.client.frame(steps, passed) {
            self.failure = Some(error);
            event_loop.exit();
            return;
        }
        self.camera.advance(passed as f32);
        let pointer = self.apply_pointer_mode();

        let camera = self.place_camera().unwrap_or_else(|| self.camera.camera());
        let Some(view) = self.view.as_mut() else {
            return;
        };
        let frame = Frame {
            clear: BACKGROUND,
            camera,
            lighting: placewright_scene::lighting(&self.client.runtime.model().borrow()),
            blocks: placewright_scene::blocks(&self.client.runtime.model().borrow()),
            pointer,
        };
        // An image asked for now is drawn once it has come; until then its surface is
        // not drawn.
        self.images.want(&frame.blocks, &frame.lighting);
        for warning in self.images.poll(now) {
            eprintln!("placewright-player: {warning}");
        }
        self.images.deliver(view.renderer.as_mut());
        view.renderer.render(&frame);
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            close |= *left == 0;
        }
        if close {
            shots.extend(self.screenshot.clone());
        }
        for path in &shots {
            let saved = view
                .renderer
                .capture(&frame)
                .map_err(|error| error.to_string())
                .and_then(|picture| save_png(path, &picture));
            if let Err(error) = saved {
                self.failure = Some(format!("cannot save `{path}`: {error}"));
                close = true;
            }
        }
        if close {
            event_loop.exit();
            return;
        }
        view.window.request_redraw();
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
                Action::Screenshot(path) => shots.push(path),
                Action::Close => close = true,
            }
        }
        (shots, close)
    }
}

impl Player {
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
    fn apply_pointer_mode(&mut self) -> Option<Pointer> {
        let wanted = (
            self.client.runtime.mouse_behavior(),
            self.client.runtime.mouse_icon_enabled(),
            self.client.runtime.mouse_icon(),
        );
        let view = self.view.as_ref()?;
        if wanted != self.pointer_mode {
            let size = view.window.inner_size();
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
        if self.focused {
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

impl ApplicationHandler for Player {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(1280.0, 720.0))
            .with_visible(!self.hidden);
        let made = event_loop
            .create_window(attributes)
            .map_err(|error| format!("cannot open a window: {error}"))
            .and_then(|window| {
                let window = Arc::new(window);
                let size = window.inner_size();
                let mut renderer =
                    pollster::block_on(WgpuRenderer::new(window.clone(), size.width, size.height))
                        .map_err(|error| error.to_string())?;
                // The images that came while the player started.
                self.images.deliver(&mut renderer);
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
                Ok(View {
                    renderer: Box::new(renderer),
                    window,
                    cursors,
                })
            });
        match made {
            Ok(view) => {
                let size = view.window.inner_size();
                self.client
                    .runtime
                    .set_viewport_size([size.width as f32, size.height as f32]);
                eprintln!(
                    "placewright-player: drawing with {}",
                    view.renderer.description()
                );
                view.window.request_redraw();
                self.view = Some(view);
            }
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(view) = self.view.as_mut() {
                    view.renderer.resize(size.width, size.height);
                    view.window.request_redraw();
                }
                if size.width > 0 && size.height > 0 {
                    self.client
                        .runtime
                        .set_viewport_size([size.width as f32, size.height as f32]);
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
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
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                if button == MouseButton::Right {
                    self.camera.hold(Control::Look, pressed);
                }
                if let Some(button) = input::button(button) {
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
                    MouseScrollDelta::LineDelta(_, lines) => lines,
                    MouseScrollDelta::PixelDelta(pixels) => pixels.y as f32 / 120.0,
                };
                self.client
                    .runtime
                    .push_input(InputEvent::MouseWheel(notches));
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if !focused {
                    self.camera.release_all();
                }
                self.client.runtime.push_input(if focused {
                    InputEvent::FocusGained
                } else {
                    InputEvent::FocusLost
                });
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // A window that is not shown is never asked to redraw, so its frames are
        // driven from here instead.
        if self.hidden && self.view.is_some() {
            self.frame(event_loop);
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event {
            self.camera.mouse_moved(x as f32, y as f32);
            if self.locked() {
                self.client.runtime.push_input(InputEvent::MouseMove {
                    position: self.pointer,
                    delta: [x as f32, y as f32],
                });
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Let go of the renderer and the window while the event loop is still alive.
        self.view = None;
    }
}

/// The default animations a developer has put beside the place to play in place of
/// the bundled ones: `animations/idle.rbxm`, `walk`, `jump` and `fall`, each made in
/// Studio and saved as `.rbxm` or `.rbxmx`. One that is absent keeps the bundled clip.
fn own_default_animations(place: &str) -> Result<Vec<(String, Clip)>, String> {
    let folder = Path::new(place).with_file_name("animations");
    let mut clips = Vec::new();
    for (name, id) in [
        ("idle", bundled::IDLE),
        ("walk", bundled::WALK),
        ("jump", bundled::JUMP),
        ("fall", bundled::FALL),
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

fn run(options: &Options) -> Result<(), String> {
    // Read every file before anything runs, so a bad path fails cleanly.
    let mut sources = Vec::new();
    for path in &options.scripts {
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read `{path}`: {error}"))?;
        sources.push((path, source));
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
        return Err(pack::missing(&program));
    }
    // A game's pack gives the build it says and compares, so that a copy of another
    // build of the same game is refused.
    if let Some(found) = &found {
        placewright_roles::build::set_game(&pack::build_of(found)?)?;
    }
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
                return Err(format!(
                    "`--screenshot` needs `--frames`, or a `close` in `{path}`"
                ));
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
    // A packaged game played here starts in its pack's start place, and keeps its
    // saves under its own name: the one its pack gives, else the executable's.
    let mut start = match (&options.place, &options.join, &found) {
        (None, None, Some(found)) => Some(pack::start_place(found)?),
        _ => None,
    };
    let game_name = match &options.place {
        Some(_) => None,
        None => start
            .as_ref()
            .and_then(|start| start.game.clone())
            .or_else(|| found.as_ref().map(pack::Found::game_name)),
    };
    let mut title = game_name
        .clone()
        .unwrap_or_else(|| "PlaceWright".to_owned());
    let mut hosting = None;
    let mut roles = match &options.join {
        None => {
            let (place, save) = match (&options.place, &found) {
                (Some(place), _) => (roles::PlaceFrom::File(place.clone()), save_folder(place)),
                (None, Some(_)) => {
                    let name = game_name.clone().unwrap_or_default();
                    let bytes = start.take().map(|start| start.bytes).unwrap_or_default();
                    (
                        roles::PlaceFrom::Baked {
                            name: name.clone(),
                            bytes: Arc::new(bytes),
                        },
                        game_save_folder(&name),
                    )
                }
                (None, None) => return Err(pack::missing(&program)),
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
                (None, Some(name)) => game_save_folder(name)?,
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
    roles.coordinator.ask_join(roles::GAME, roles::PLACE);
    let asked = Instant::now();
    // An error here is words for the player.
    let (answer, user) = loop {
        if let Some(answer) = roles.coordinator.poll_join() {
            break answer?;
        }
        if asked.elapsed() > ANSWER_WAIT {
            return Err("the coordinator did not answer the join".to_owned());
        }
        std::thread::sleep(JOIN_TURN);
    };
    let connection = roles
        .connector
        .connect(&answer.address.0)
        .map_err(|error| format!("cannot connect to the game server: {error}"))?;

    // The window is a client: its tree starts empty and is filled by the server.
    let failed = Rc::new(Cell::new(false));
    let started = Instant::now();
    let mut client = {
        let failed = Rc::clone(&failed);
        Client::new(
            connection,
            roles::output(move || failed.set(true)),
            move || started.elapsed().as_secs_f64(),
        )?
    };
    client.join(&answer.ticket)?;
    // The server answers with the place and then with which player is the client's,
    // or closes the connection if it refuses the ticket.
    for _ in 0..JOIN_TURNS {
        client.receive()?;
        if client.local_player().is_some() {
            break;
        }
        std::thread::sleep(JOIN_TURN);
    }
    if client.local_player().is_none() {
        return Err("the game server did not let the player in".to_owned());
    }
    // The game's content: the default clips before any script asks for one, and the
    // images the first picture names before it is drawn.
    let mut loader = pack::open(found.as_ref())?;
    let pack_clips = pack::clips(&mut loader, started)?;
    let mut images = ImageFeed::new(loader);
    pack::first_images(&mut images, &client.runtime.model().borrow(), started);

    // The player's own scripts run here. The free camera takes the place of the
    // default control and camera scripts.
    client.start_scripts(Wanted {
        control: !options.fly,
        camera: !options.fly,
        animate: true,
    })?;
    let runtime = &client.runtime;
    for (id, clip) in pack_clips.into_iter().chain(clips) {
        runtime.add_animation(&id, clip);
    }
    for (path, source) in &sources {
        if runtime.run_source(path, source) == Outcome::Failed {
            failed.set(true);
        }
    }

    // The client's own camera starts with nothing to look at, so the free one starts
    // above the middle of the place.
    let camera = FlyCamera::looking_at(START.0, START.1);

    let event_loop = EventLoop::new().map_err(|error| format!("cannot start: {error}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut player = Player {
        client,
        images,
        started,
        pace: Pace::default(),
        camera,
        fly: options.fly,
        hidden: options.hidden,
        replay,
        last_frame: None,
        pointer: [0.0, 0.0],
        // Not what a runtime starts with, so the first frame sets the pointer up.
        pointer_mode: (MouseBehavior::Default, false, String::new()),
        held_at: None,
        pointer_image: None,
        focused: false,
        view: None,
        frames_left: options.frames,
        screenshot: options.screenshot.clone(),
        failure: None,
        title,
    };
    let ran = event_loop
        .run_app(&mut player)
        .map_err(|error| format!("the window failed: {error}"));
    // Closing the window closes the client's connection.
    let Player {
        client, failure, ..
    } = player;
    drop(client);
    let left = leave(
        &mut *roles.coordinator,
        roles::GAME,
        answer.server,
        user.user,
    );
    // Then the friends' game stops, and each friend still in it is told why.
    drop(hosting);
    ran?;
    match failure.or(left.err()) {
        Some(error) => Err(error),
        None if failed.get() || server_failed.load(Ordering::Relaxed) => {
            Err("a script raised an error, or the game server failed".to_owned())
        }
        None => Ok(()),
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

/// Where a packaged game saves when no folder is given: the user's own application
/// data, in a folder named for the game.
fn game_save_folder(name: &str) -> Result<PathBuf, String> {
    placewright_store::save_folder(name)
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
        Err(error) => {
            eprintln!("placewright-player: {error}");
            // A game started with no arguments was opened by a player, who may see no
            // console: the words are shown in a box as well.
            if args.is_empty() {
                notice::show(&error);
            }
            ExitCode::FAILURE
        }
    }
}
