//! `placewright-player <place>`: open a place in a window.
//!
//! Loads the place, starts its scripts, then each frame runs the simulation steps that
//! are due and draws.

mod pace;

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use placewright_render::{Color, Frame, Renderer, WgpuRenderer};
use placewright_script::{OutputLevel, Runtime, DEFAULT_SCRIPT_TIMEOUT};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use pace::Pace;

/// What the window shows until there is a sky to draw.
const BACKGROUND: Color = Color::new(0.45, 0.62, 0.84);

const USAGE: &str = "usage: placewright-player <place> [--frames N]

  <place>      a place file, .rbxl or .rbxlx
  --frames N   close by itself after N frames, for automated checks";

struct Options {
    place: String,
    frames: Option<u64>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut place = None;
    let mut frames = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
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
    Ok(Options {
        place: place.ok_or("a place file is needed")?,
        frames,
    })
}

fn load(path: &str) -> Result<Runtime, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&bytes, &classes)
        .map_err(|error| format!("cannot load `{path}`: {error}"))?;
    let sink = |level: OutputLevel, text: &str| match level {
        OutputLevel::Print => println!("{text}"),
        OutputLevel::Warn => eprintln!("warning: {text}"),
        OutputLevel::Error => eprintln!("error: {text}"),
    };
    Runtime::new(Rc::new(RefCell::new(model)), sink).map_err(|error| error.to_string())
}

/// The window and what draws to it. The renderer is declared first so that it is
/// dropped before the window it draws to.
struct View {
    renderer: Box<dyn Renderer>,
    window: Arc<Window>,
}

struct Player {
    runtime: Runtime,
    started: Instant,
    pace: Pace,
    view: Option<View>,
    frames_left: Option<u64>,
    failure: Option<String>,
}

impl Player {
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let steps = self.pace.steps_due(self.started.elapsed().as_secs_f64());
        for _ in 0..steps {
            self.runtime.step(Pace::step_length());
        }
        let Some(view) = self.view.as_mut() else {
            return;
        };
        view.renderer.render(&Frame { clear: BACKGROUND });
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            if *left == 0 {
                event_loop.exit();
                return;
            }
        }
        view.window.request_redraw();
    }
}

impl ApplicationHandler for Player {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("PlaceWright")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let made = event_loop
            .create_window(attributes)
            .map_err(|error| format!("cannot open a window: {error}"))
            .and_then(|window| {
                let window = Arc::new(window);
                let size = window.inner_size();
                let renderer =
                    pollster::block_on(WgpuRenderer::new(window.clone(), size.width, size.height))
                        .map_err(|error| error.to_string())?;
                Ok(View {
                    renderer: Box::new(renderer),
                    window,
                })
            });
        match made {
            Ok(view) => {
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
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Let go of the renderer and the window while the event loop is still alive.
        self.view = None;
    }
}

fn run(options: &Options) -> Result<(), String> {
    let runtime = load(&options.place)?;
    let started = Instant::now();
    runtime.set_clock(move || started.elapsed().as_secs_f64());
    runtime.set_script_timeout(DEFAULT_SCRIPT_TIMEOUT);
    runtime.start_scripts();

    let event_loop = EventLoop::new().map_err(|error| format!("cannot start: {error}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut player = Player {
        runtime,
        started,
        pace: Pace::default(),
        view: None,
        frames_left: options.frames,
        failure: None,
    };
    event_loop
        .run_app(&mut player)
        .map_err(|error| format!("the window failed: {error}"))?;
    match player.failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn main() -> ExitCode {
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
            ExitCode::FAILURE
        }
    }
}
