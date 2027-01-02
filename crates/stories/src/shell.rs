//! A window of its own for the stories: its events handed to the layout, and the layout drawn
//! when something happened or a story moved.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::ViewportId;
use egui_winit::accesskit_winit;
use placewright_render::{Attached, Gpu, Graphics, Instance, Present, Presented, Renderer};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Icon, Window, WindowId};

use crate::canvas::Canvas;
use crate::panel::Panel;
use crate::stories::Stories;

/// The mark, which the wizard's window has too.
const ICON: &[u8] = include_bytes!("../../wizard/icon/placewright.png");

/// How long a picture no display waits for is at the least: a hidden window's, and a
/// minimised one's.
const UNSEEN: Duration = Duration::from_millis(15);

/// How often a story that is there is run on while nothing in it is drawn.
const RUN_EVERY: Duration = Duration::from_micros(16_667);

/// How often a saved file is looked for where no story runs.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// How the window is opened.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The window is never shown: for a check that runs by itself.
    pub hidden: bool,
    /// The window's picture is written here once all of it has come, and the window closes.
    pub picture: Option<PathBuf>,
    /// Draws in software, as on a machine with no graphics card.
    pub software: bool,
}

impl Options {
    /// The graphics device to draw with.
    pub fn gpu(&self) -> Gpu {
        match self.software {
            true => Gpu::Software,
            false => Gpu::Best,
        }
    }
}

/// Opens the window and shows the stories in it until it is closed.
pub fn run(stories: Stories, options: Options) -> Result<(), String> {
    let events = EventLoop::with_user_event()
        .build()
        .map_err(|error| format!("cannot open a window: {error}"))?;
    let mut shell = Shell {
        proxy: events.create_proxy(),
        stories,
        panel: Panel::default(),
        options,
        open: None,
        started: Instant::now(),
        lay_out: None,
        next: Instant::now(),
        failed: None,
    };
    let ran = events
        .run_app(&mut shell)
        .map_err(|error| error.to_string());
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
    shown: bool,
}

struct Shell {
    /// What a screen reader asks for comes this way.
    proxy: EventLoopProxy<accesskit_winit::Event>,
    stories: Stories,
    panel: Panel,
    options: Options,
    open: Option<Open>,
    started: Instant,
    /// When the window is next laid out: at once after an event that changes it.
    lay_out: Option<Instant>,
    /// When the stories are next run on.
    next: Instant,
    failed: Option<String>,
}

impl Shell {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<Open, String> {
        let icon = placewright_pack::image::decode_png(ICON).ok();
        let icon = icon.and_then(|i| Icon::from_rgba(i.rgba, i.width, i.height).ok());
        let attributes = Window::default_attributes()
            .with_title(format!("{} - PlaceWright stories", self.stories.name()))
            .with_window_icon(icon)
            .with_inner_size(LogicalSize::new(1400.0, 860.0))
            .with_min_inner_size(LogicalSize::new(640.0, 420.0))
            // Until its first picture is drawn: it would be a white box.
            .with_visible(false);
        let window = events.create_window(attributes);
        let window = Arc::new(window.map_err(|error| format!("cannot open a window: {error}"))?);
        let attached = self.device(&window)?;
        let size = window.inner_size();
        let scale = window.scale_factor() as f32;
        let canvas = Canvas::new(attached, [size.width.max(1), size.height.max(1)], scale);
        let mut input = egui_winit::State::new(
            canvas.ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(scale),
            window.theme(),
            None,
        );
        // Before the window is ever shown, as it has to be.
        input.init_accesskit(events, &window, self.proxy.clone());
        Ok(Open {
            window,
            canvas,
            input,
            shown: false,
        })
    }

    /// The graphics device, readied to draw to the window.
    fn device(&self, window: &Arc<Window>) -> Result<Attached, String> {
        let instance = Instance::new();
        let surface = instance.surface(Arc::clone(window));
        let surface = surface.map_err(|error| error.to_string())?;
        let present = match self.options.hidden {
            true => Present::Unsynced,
            false => Present::Synced,
        };
        let PhysicalSize { width, height } = window.inner_size();
        pollster::block_on(async {
            let graphics = Graphics::request(&instance, self.options.gpu()).await?;
            graphics
                .attach(surface, width.max(1), height.max(1), present)
                .await
        })
        .map_err(|error| error.to_string())
    }

    fn fail(&mut self, events: &ActiveEventLoop, why: String) {
        self.failed = Some(why);
        events.exit();
    }

    /// Hands over what was done, runs the stories on, and shows the window if anything in it
    /// looks other than it did.
    fn draw(&mut self, events: &ActiveEventLoop) {
        let began = Instant::now();
        if let Err(why) = self.replace_lost_device() {
            return self.fail(events, why);
        }
        let Some(open) = &mut self.open else {
            return;
        };
        let is_due = self.lay_out.is_some_and(|due| due <= began);
        if is_due {
            let input = open.input.take_egui_input(&open.window);
            let (panel, stories) = (&mut self.panel, &mut self.stories);
            let laid = open.canvas.lay_out(input, |ui| panel.show(ui, stories));
            open.input
                .handle_platform_output(&open.window, laid.platform);
            self.lay_out = began.checked_add(laid.again);
        }
        // After the layout, so that what was just done is in this picture.
        let started = self.started;
        let clock = move || started.elapsed().as_secs_f64();
        let said = self.stories.tick(clock());
        let first = self.stories.has_all_pictures();
        let drew = self.stories.draw(&mut open.canvas.renderer, &clock);
        let is_other = said || first != self.stories.has_all_pictures();
        if is_other {
            self.lay_out = Some(began);
        }
        let shown = match is_due || drew {
            true => Some(open.canvas.show()),
            false => None,
        };
        if !open.shown {
            open.shown = true;
            open.window.set_visible(!self.options.hidden);
        }
        // A window with no display to wait for does not spin.
        let unseen = self.options.hidden || shown == Some(Presented::Skipped);
        let moves = self.stories.is_live() || self.stories.is_settling();
        self.next = began
            + match (moves, drew && !unseen) {
                (true, true) => Duration::ZERO,
                (true, false) if self.stories.is_settling() => UNSEEN,
                (true, false) => RUN_EVERY,
                (false, _) => LOOK_EVERY,
            };
        if unseen {
            self.lay_out = self.lay_out.map(|due| due.max(began + UNSEEN));
        }
        let settled = is_due && !is_other && !self.stories.is_settling();
        if settled && self.options.picture.is_some() {
            return self.write_picture(events);
        }
        // The display is waited for before the input that has come meanwhile is taken, so
        // that the next picture shows the newest of it.
        if shown.is_some() && !unseen && !events.exiting() {
            if let Some(open) = &mut self.open {
                open.canvas.renderer.acquire();
            }
        }
    }

    /// Makes the device again if the system took it away, as when a driver is replaced.
    fn replace_lost_device(&mut self) -> Result<(), String> {
        let Some(open) = &self.open else {
            return Ok(());
        };
        if open.canvas.renderer.stopped().is_none() {
            return Ok(());
        }
        let attached = self.device(&Arc::clone(&open.window))?;
        if let Some(open) = &mut self.open {
            open.canvas.renew(attached);
        }
        self.stories.renew();
        self.lay_out = Some(Instant::now());
        Ok(())
    }

    fn write_picture(&mut self, events: &ActiveEventLoop) {
        let (Some(open), Some(path)) = (&mut self.open, self.options.picture.take()) else {
            return;
        };
        let picture = open.canvas.capture();
        match picture.and_then(|picture| crate::shot::save(&picture, &path)) {
            Ok(()) => events.exit(),
            Err(why) => self.fail(events, why),
        }
    }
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
        self.lay_out = Some(Instant::now());
        self.draw(events);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else {
            return;
        };
        match &event {
            WindowEvent::CloseRequested => return events.exit(),
            WindowEvent::RedrawRequested => {
                self.lay_out = Some(Instant::now());
                return self.draw(events);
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
            self.lay_out = Some(Instant::now());
        }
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
        self.lay_out = Some(Instant::now());
    }

    /// Every picture but those the system asks for is drawn from here, once all the input
    /// that has come is taken: one picture for all of it. Each waits for the display, so that
    /// drawing for every event, or both here and for a repaint asked for, would show the same
    /// picture twice and leave the story behind the hand.
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none() || events.exiting() {
            return;
        }
        let due = |shell: &Shell| shell.lay_out.map_or(shell.next, |at| at.min(shell.next));
        if due(self) <= Instant::now() {
            self.draw(events);
        }
        events.set_control_flow(ControlFlow::WaitUntil(due(self)));
    }
}
