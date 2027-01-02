//! The window itself: its events handed to the layout, and the layout drawn when something
//! happened. It rests otherwise, with the world still, so that an editor left open costs
//! nothing.

use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::ViewportId;
use egui_winit::accesskit_winit;
use placewright_render::{Attached, Gpu, Graphics, Instance, Present, Presented, Renderer};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{CursorGrabMode, Icon, Window, WindowId};

use crate::canvas::Canvas;
use crate::output::Level;
use crate::state::Ask;
use crate::Editor;

/// The mark, which the wizard's window has too.
const ICON: &[u8] = include_bytes!("../../wizard/icon/placewright.png");

/// How long a picture no display waits for is at the least: a hidden window's, and a
/// minimised one's.
const UNSEEN: Duration = Duration::from_millis(15);

/// How long a picture that is due waits for more input at the most.
const LATE: Duration = Duration::from_millis(4);

/// How the window is opened.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// What to open at once. With a picture to write or a window that is never shown, a place
    /// is looked at as it is and nothing is asked.
    pub place: Option<PathBuf>,
    /// The window is never shown: for a check that runs by itself.
    pub hidden: bool,
    /// The window's picture is written here once all of it has come, and the editor closes.
    pub picture: Option<PathBuf>,
    /// Draws in software, as on a machine with no graphics card.
    pub software: bool,
}

/// Opens the window and runs the editor in it until it is closed.
pub fn run(mut editor: Editor, options: Options) -> Result<(), String> {
    editor.state.plays.hidden = options.hidden || options.picture.is_some();
    match &options.place {
        // With nobody to answer, nothing is asked.
        Some(place) if options.hidden || options.picture.is_some() => editor.state.look(place),
        Some(place) => editor.state.open(place),
        None => {}
    }
    let events = EventLoop::with_user_event()
        .build()
        .map_err(|error| error.to_string())?;
    let mut shell = Shell {
        proxy: events.create_proxy(),
        editor,
        options,
        open: None,
        started: Instant::now(),
        next: None,
        choosing: None,
        failed: None,
    };
    let ran = events
        .run_app(&mut shell)
        .map_err(|error| error.to_string());
    shell.editor.save();
    match shell.failed {
        Some(why) => Err(why),
        None => ran,
    }
}

/// The window once it is open.
struct Open {
    window: Arc<Window>,
    canvas: Canvas,
    input: egui_winit::State,
    title: String,
    shown: bool,
    focused: bool,
    /// Where the cursor is held, if it is.
    held: Option<PhysicalPosition<f64>>,
    /// Where the cursor was last, in the window.
    cursor: PhysicalPosition<f64>,
}

impl Open {
    /// Holds the cursor where it is and hides it, or gives it back where it was. Returns
    /// whether it is held: a system may refuse, and then it is as if nobody asked.
    fn hold_cursor(&mut self, hold: bool) -> bool {
        if hold == self.held.is_some() {
            return hold;
        }
        if hold {
            if self.window.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                return false;
            }
            self.held = Some(self.cursor);
        } else if let Some(at) = self.held.take() {
            let _ = self.window.set_cursor_grab(CursorGrabMode::None);
            // Some systems hold it in the middle of the window.
            let _ = self.window.set_cursor_position(at);
        }
        self.window.set_cursor_visible(!hold);
        hold
    }
}

struct Shell {
    /// What a screen reader asks for comes this way.
    proxy: EventLoopProxy<accesskit_winit::Event>,
    editor: Editor,
    options: Options,
    open: Option<Open>,
    started: Instant,
    /// When the window is next drawn: at once after an event that changes it.
    next: Option<Instant>,
    /// What the dialog that is open is for, and where what is chosen in it comes.
    choosing: Option<(Ask, Receiver<Vec<PathBuf>>)>,
    failed: Option<String>,
}

impl Shell {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<Open, String> {
        let icon = placewright_pack::image::decode_png(ICON).ok();
        let icon = icon.and_then(|i| Icon::from_rgba(i.rgba, i.width, i.height).ok());
        let title = self.editor.state.title();
        let attributes = Window::default_attributes()
            .with_title(&title)
            .with_window_icon(icon)
            .with_inner_size(LogicalSize::new(1400.0, 860.0))
            .with_min_inner_size(LogicalSize::new(640.0, 420.0))
            // The size above is what it goes back to. A hidden one keeps it, so that its
            // picture is the same on every display.
            .with_maximized(!self.options.hidden)
            // Until its first picture is drawn: it would be a white box.
            .with_visible(false);
        let window = events.create_window(attributes);
        let window = Arc::new(window.map_err(|error| error.to_string())?);
        let attached = self.device(&window)?;
        let size = window.inner_size();
        let scale = window.scale_factor() as f32;
        let mut canvas = Canvas::new(attached, [size.width.max(1), size.height.max(1)], scale);
        if self.picks_detail() {
            canvas.pick_detail(display_period(&window));
        }
        let mut input = egui_winit::State::new(
            canvas.ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(scale),
            window.theme(),
            None,
        );
        let focused = window.has_focus();
        // Before the window is ever shown, as it has to be.
        input.init_accesskit(events, &window, self.proxy.clone());
        Ok(Open {
            window,
            canvas,
            input,
            title,
            shown: false,
            focused,
            held: None,
            cursor: PhysicalPosition::default(),
        })
    }

    /// Whether the world is drawn in as much detail as the machine has time for. A picture
    /// that is made to be looked at later has all of it.
    fn picks_detail(&self) -> bool {
        !self.options.hidden && self.options.picture.is_none()
    }

    /// The graphics device, readied to draw to the window.
    fn device(&self, window: &Arc<Window>) -> Result<Attached, String> {
        let instance = Instance::new();
        let surface = instance.surface(Arc::clone(window));
        let surface = surface.map_err(|error| error.to_string())?;
        let gpu = match self.options.software {
            true => Gpu::Software,
            false => Gpu::Best,
        };
        let present = match self.options.hidden {
            true => Present::Unsynced,
            false => Present::Synced,
        };
        let PhysicalSize { width, height } = window.inner_size();
        pollster::block_on(async {
            let graphics = Graphics::request(&instance, gpu).await?;
            graphics
                .attach(surface, width.max(1), height.max(1), present)
                .await
        })
        .map_err(|error| error.to_string())
    }

    /// Has the window drawn as soon as the input that has come is taken.
    fn ask_for_picture(&mut self) {
        let now = Instant::now();
        self.next = Some(self.next.map_or(now, |next| next.min(now)));
    }

    /// Draws a picture that is late, though more input waits: a mouse may send it faster than
    /// it is taken, and [`about_to_wait`](ApplicationHandler::about_to_wait) then never comes.
    fn draw_if_late(&mut self, events: &ActiveEventLoop) {
        if self.next.is_some_and(|next| next.elapsed() > LATE) && !events.exiting() {
            self.draw(events);
        }
    }

    fn fail(&mut self, events: &ActiveEventLoop, why: String) {
        self.failed = Some(why);
        events.exit();
    }

    /// Lays the window out, shows it, and does what was asked of it.
    fn draw(&mut self, events: &ActiveEventLoop) {
        let began = Instant::now();
        let now = self.started.elapsed().as_secs_f64();
        self.take_choice();
        self.editor.tick(now);
        if let Err(why) = self.replace_lost_device() {
            return self.fail(events, why);
        }
        let Some(open) = &mut self.open else {
            return;
        };
        // Behind another window it goes on as it does in front.
        let moving = open.window.is_minimized() != Some(true);
        let input = open.input.take_egui_input(&open.window);
        let laid = open.canvas.lay_out(&mut self.editor, input);
        open.input
            .handle_platform_output(&open.window, laid.platform);
        // A window nobody sees leaves the cursor of whoever is at the machine alone.
        let hold = self.editor.state.wants_cursor_held() && open.focused && !self.options.hidden;
        let held = open.hold_cursor(hold);
        self.editor.state.set_cursor_held(held);
        let started = self.started;
        let clock = move || started.elapsed().as_secs_f64();
        let shown = open.canvas.show(&mut self.editor, &clock, now, moving);
        let title = self.editor.state.title();
        if open.title != title {
            open.window.set_title(&title);
            open.title = title;
        }
        if !open.shown {
            open.shown = true;
            open.window.set_visible(!self.options.hidden);
        }
        let restless = open.canvas.is_restless(moving)
            || self.editor.state.is_opening()
            || shown == Presented::Skipped;
        let again = match restless {
            true => Duration::ZERO,
            false => laid.again,
        };
        // A window with no display to wait for does not spin.
        let unseen = self.options.hidden || shown == Presented::Skipped;
        let least = if unseen { UNSEEN } else { Duration::ZERO };
        self.next = began.checked_add(again.max(least));
        // What moves by itself is never done moving, and is not waited for.
        let whole = !open.canvas.is_restless(false) && !self.editor.state.is_opening();
        if whole && self.options.picture.is_some() {
            self.write_picture(events);
        }
        while let Some(ask) = self.editor.state.take_ask() {
            self.answer(events, ask);
        }
        // The display is waited for before the input that has come meanwhile is taken, so
        // that the next picture shows the newest of it.
        if let Some(open) = self.open.as_mut().filter(|_| !unseen && !events.exiting()) {
            open.canvas.renderer.acquire();
            // It is not late for that wait: what came meanwhile is still to be taken.
            let now = Instant::now();
            self.next = self.next.map(|next| next.max(now));
        }
    }

    /// Makes the device again if the system took it away, as when a driver is replaced.
    fn replace_lost_device(&mut self) -> Result<(), String> {
        let Some(open) = &self.open else {
            return Ok(());
        };
        let Some(why) = open.canvas.renderer.stopped() else {
            return Ok(());
        };
        let words = format!("{why}. It is made again");
        self.editor.state.output.say(Level::Warning, words);
        let attached = self.device(&Arc::clone(&open.window))?;
        if let Some(open) = &mut self.open {
            open.canvas.renew(attached);
        }
        Ok(())
    }

    fn answer(&mut self, events: &ActiveEventLoop, ask: Ask) {
        match ask {
            Ask::Quit => events.exit(),
            Ask::ShowFolder(folder) => {
                if let Err(error) = show_folder(&folder) {
                    let words = format!("cannot show {}: {error}", folder.display());
                    self.editor.state.output.say(Level::Error, words);
                }
            }
            Ask::ShowCode(..) if self.options.hidden => {}
            Ask::ShowCode(file, line) => {
                if let Err(error) = show(code_address(&file, line)) {
                    let words = format!("cannot open {}: {error}", file.display());
                    self.editor.state.output.say(Level::Error, words);
                }
            }
            // A dialog nobody sees would wait for ever, and one at a time is enough.
            Ask::ChooseProject
            | Ask::ChoosePlace
            | Ask::ChooseFolder
            | Ask::ChooseAssets
            | Ask::ChooseExport(_)
                if self.options.hidden || self.choosing.is_some() => {}
            Ask::ChooseProject => {
                let dialog = self.dialog("Open a project by its folder");
                self.choose(ask, async move { paths(dialog.pick_folder().await) });
            }
            Ask::ChoosePlace => {
                let dialog = self.dialog("Make a project of a place file");
                let dialog = dialog.add_filter("Places", &["rbxl", "rbxlx"]);
                self.choose(ask, async move { paths(dialog.pick_file().await) });
            }
            Ask::ChooseFolder => {
                let dialog = self.dialog("The folder for the project");
                self.choose(ask, async move { paths(dialog.pick_folder().await) });
            }
            Ask::ChooseAssets => {
                let dialog = self.dialog("Add files to the project's assets");
                self.choose(ask, async move { paths(dialog.pick_files().await) });
            }
            Ask::ChooseExport(ref name) => {
                let dialog = self.dialog("Export the place");
                let dialog = dialog.add_filter("Places", &["rbxl", "rbxlx"]);
                let dialog = dialog.set_file_name(format!("{name}.rbxl"));
                self.choose(ask, async move { paths(dialog.save_file().await) });
            }
        }
        self.ask_for_picture();
    }

    /// Waits for what is chosen in a dialog, on a thread: a system that is busy may take
    /// seconds to show one, and the window is drawn meanwhile.
    fn choose(&mut self, ask: Ask, dialog: impl Future<Output = Vec<PathBuf>> + Send + 'static) {
        let (send, chosen) = mpsc::channel();
        let window = self.open.as_ref().map(|open| Arc::clone(&open.window));
        let wait = move || {
            let files = pollster::block_on(dialog);
            // The editor may be closed by now.
            let _ = send.send(files);
            if let Some(window) = window {
                window.request_redraw();
            }
        };
        let started = std::thread::Builder::new()
            .name("dialog".to_owned())
            .spawn(wait);
        match started {
            Ok(_) => {
                self.choosing = Some((ask, chosen));
                self.editor.state.choosing = true;
            }
            Err(error) => {
                let words = format!("cannot open a dialog: {error}");
                self.editor.state.output.say(Level::Error, words);
            }
        }
    }

    /// Does what a dialog was opened for, once something is chosen in it.
    fn take_choice(&mut self) {
        let Some((_, coming)) = &self.choosing else {
            return;
        };
        let chosen = match coming.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(chosen) => chosen,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        let state = &mut self.editor.state;
        state.choosing = false;
        let ask = self.choosing.take().map(|(ask, _)| ask);
        if matches!(ask, Some(Ask::ChooseAssets)) && !chosen.is_empty() {
            return state.add_assets(chosen);
        }
        match (ask, chosen.into_iter().next()) {
            (Some(Ask::ChooseExport(_)), Some(file)) => state.export(file),
            (Some(Ask::ChooseFolder), Some(folder)) => {
                if let Some(making) = &mut state.making {
                    making.choose_folder(folder);
                }
            }
            (Some(_), Some(path)) => state.open(path),
            _ => {}
        }
    }

    /// A dialog of the system's, which begins beside the project that is open.
    fn dialog(&self, title: &str) -> rfd::AsyncFileDialog {
        let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
        if let Some(open) = &self.open {
            dialog = dialog.set_parent(&*open.window);
        }
        let document = self.editor.state.document.as_ref();
        let project = document.and_then(|document| document.game()?.parent());
        if let Some(folder) = project.and_then(Path::parent) {
            dialog = dialog.set_directory(folder);
        }
        dialog
    }

    fn write_picture(&mut self, events: &ActiveEventLoop) {
        let (Some(open), Some(path)) = (&mut self.open, self.options.picture.take()) else {
            return;
        };
        let picture = open.canvas.capture(&mut self.editor);
        match picture.and_then(|picture| save(&picture, &path)) {
            Ok(()) => events.exit(),
            Err(why) => self.fail(events, why),
        }
    }
}

/// Where the files chosen in a dialog are: none, or one, or several.
fn paths(chosen: impl Into<Chosen>) -> Vec<PathBuf> {
    let Chosen(files) = chosen.into();
    files.iter().map(|file| file.path().to_owned()).collect()
}

struct Chosen(Vec<rfd::FileHandle>);

impl From<Option<rfd::FileHandle>> for Chosen {
    fn from(file: Option<rfd::FileHandle>) -> Chosen {
        Chosen(file.into_iter().collect())
    }
}

impl From<Option<Vec<rfd::FileHandle>>> for Chosen {
    fn from(files: Option<Vec<rfd::FileHandle>>) -> Chosen {
        Chosen(files.unwrap_or_default())
    }
}

/// How often the display a window is on shows a picture, in seconds.
fn display_period(window: &Window) -> f64 {
    let display = window.current_monitor();
    let rate = display.and_then(|display| display.refresh_rate_millihertz());
    1000.0 / f64::from(rate.filter(|rate| *rate > 0).unwrap_or(60_000))
}

/// Writes a picture as a PNG file.
pub fn save(picture: &placewright_render::Image, path: &Path) -> Result<(), String> {
    let (width, height) = (picture.width(), picture.height());
    let png = placewright_pack::image::encode_png(width, height, picture.rgba())?;
    std::fs::write(path, png).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// Shows a folder in the system's file manager, making it first if it is not there.
fn show_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    show(folder.as_os_str())
}

/// The address by which VS Code opens a file, at a line of it if one is given.
fn code_address(file: &Path, line: Option<usize>) -> OsString {
    let path = file.to_string_lossy().replace('\\', "/");
    let mut address = "vscode://file/".to_owned();
    for byte in path.trim_start_matches('/').bytes() {
        match byte {
            b'/' | b':' | b'-' | b'_' | b'.' | b'~' => address.push(byte.into()),
            _ if byte.is_ascii_alphanumeric() => address.push(byte.into()),
            _ => address.push_str(&format!("%{byte:02X}")),
        }
    }
    if let Some(line) = line {
        address.push_str(&format!(":{line}"));
    }
    address.into()
}

/// Has the system show a folder, or what an address leads to.
fn show(what: impl AsRef<OsStr>) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program).arg(what).spawn().map(drop)
}

impl ApplicationHandler<accesskit_winit::Event> for Shell {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match self.open(events) {
            Ok(open) => self.open = Some(open),
            Err(why) => return self.fail(events, why),
        }
        self.draw(events);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let picks_detail = self.picks_detail();
        let Some(open) = &mut self.open else {
            return;
        };
        match &event {
            WindowEvent::CloseRequested => {
                self.editor.state.quit();
                self.ask_for_picture();
                return self.draw_if_late(events);
            }
            WindowEvent::RedrawRequested => return self.draw(events),
            WindowEvent::Focused(focused) => {
                open.focused = *focused;
                if !open.focused {
                    open.hold_cursor(false);
                    self.editor.state.set_cursor_held(false);
                }
            }
            // Where the system puts it while it is held is nowhere it was moved to.
            WindowEvent::CursorMoved { .. } if open.held.is_some() => return,
            WindowEvent::CursorMoved { position, .. } => open.cursor = *position,
            // It may be on another display now.
            WindowEvent::Moved(_) if picks_detail => {
                open.canvas.pick_detail(display_period(&open.window));
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                let size = open.window.inner_size();
                let scale = open.window.scale_factor() as f32;
                open.canvas.resize([size.width, size.height], scale);
                // While the window's edge is dragged, the system may run the loop itself,
                // and then draws by this alone.
                open.window.request_redraw();
            }
            _ => {}
        }
        if open.input.on_window_event(&open.window, &event).repaint {
            self.ask_for_picture();
        }
        self.draw_if_late(events);
    }

    fn device_event(&mut self, events: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(open) = self.open.as_mut().filter(|open| open.held.is_some()) else {
            return;
        };
        if let DeviceEvent::MouseMotion { delta } = event {
            if open.input.on_mouse_motion(delta) {
                self.ask_for_picture();
            }
        }
        self.draw_if_late(events);
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: accesskit_winit::Event) {
        let Some(open) = &mut self.open else {
            return;
        };
        match event.window_event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                open.canvas.ctx.enable_accesskit();
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                open.input.on_accesskit_action_request(request);
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                open.canvas.ctx.disable_accesskit();
            }
        }
        self.ask_for_picture();
    }

    /// Every picture but late ones and those the system asks for is drawn from here, once all
    /// the input that has come is taken: one picture for all of it. Each waits for the
    /// display, so that drawing for every event, or both here and for a repaint asked for, would show the same
    /// picture twice and leave the camera behind the hand. A repaint asked for is also held
    /// back for as long as a moving mouse keeps input coming.
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none() || events.exiting() {
            return;
        }
        let due = self.next.is_some_and(|next| next <= Instant::now());
        // Between pictures a theme may have been saved, or the preferences be due.
        if due || self.editor.tick(self.started.elapsed().as_secs_f64()) {
            self.draw(events);
        }
        let look = Instant::now() + Duration::from_secs_f64(self.editor.rests());
        let until = self.next.map_or(look, |next| next.min(look));
        events.set_control_flow(ControlFlow::WaitUntil(until));
    }
}
