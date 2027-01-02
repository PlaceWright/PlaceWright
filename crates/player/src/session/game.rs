//! The game the window is in: the client, its frames and the pictures of them.

use std::time::Duration;

use placewright_native::clock::GameClock;
use placewright_render::{Camera, Frame, Quality};
use placewright_roles::{ServerId, UserId};
use placewright_script::{InputEvent, MouseBehavior};
use placewright_simulation::pace::Pace;
use placewright_view::work::Budget;
use placewright_view::{Display, FlyCamera, Loading, Mouse, Shot, WorldView};

use crate::client::Client;
use crate::dev::replay::{FrameClock, Replay};
use crate::dev::timings::Timings;
use crate::machine::memory;
use crate::machine::typing::TextEntry;
use crate::tool::Shared;
use crate::window::view::View;

/// One game the window is in: the client, let in, and what its frames need.
pub struct Game {
    pub client: Client,
    /// Whose seat it holds, given up when it is left.
    pub server: ServerId,
    pub user: UserId,
    /// What is kept between its frames to run and draw them.
    pub world: WorldView,
    /// What the game's clock read when the client was made, which its own counts from.
    pub started: f64,
    /// What its frames are run by.
    pub clock: FrameClock,
    pub camera: FlyCamera,
    pub fly: bool,
    /// Recorded input still to deliver, if a file of it was given.
    pub replay: Option<Replay>,
    /// The quality, and the share of the window's size, it last asked for.
    pub quality_asked: Option<(Quality, Option<f32>)>,
    /// Whether the graphics device is to be lost, as the recording asked, and if so whether
    /// with a panic.
    pub loses: Option<crate::dev::replay::Loss>,
    /// For how long the player is to leave the app, as the recording asked.
    pub leaves: Option<Duration>,
    /// The runtime's time when the world was shown, which the recording counts from.
    pub shown_at: f64,
    /// How long it had been shown, by that, when the recorded input was last asked what is due.
    pub replayed_to: f64,
    /// Where the pointer is, in pixels from the window's top left.
    pub mouse: Mouse,
    /// What the pointer was last made to do, so the window is told only of changes.
    pub pointer_mode: (MouseBehavior, bool, String, Display),
    /// How far the mouse has moved while held, since the last frame told of it.
    pub motion: [f32; 2],
    /// The wait for the world to be ready to be shown.
    pub loading: Loading,
    /// Whether the world, ready to be shown, has been drawn once behind the loading
    /// screen.
    pub warmed: bool,
    /// Whether the loading screen has gone and the world is shown.
    pub shown: bool,
    /// Whether the client held its steps at the last frame.
    pub held: bool,
    /// What its scripts were last told: whether the core menu is open, and whether the
    /// window fills the screen.
    pub menu_open: bool,
    pub fullscreen: bool,
    /// What the system does for a text box that is typed in.
    pub typing: TextEntry,
    /// When the machine was last asked whether it runs short of memory.
    pub memory_asked: f64,
    /// What is beside the game in its window, if anything.
    pub tool: Option<Shared>,
    /// How many of the steps that a standing clock was moved on by it has run.
    pub stepped: u64,
}

/// How long the frame of one step waits for the servers to have run theirs.
const STEPPING: Duration = Duration::from_millis(100);

/// How often the machine is asked whether it runs short of memory, in seconds.
const MEMORY_ASKED_EVERY: f64 = 2.0;

impl Game {
    /// Runs the client's frame and the steps that are due by `clock`, and says what to draw.
    /// Where that stands still so does the client. The work spread over frames stops once
    /// `budget` is spent.
    pub fn step(
        &mut self,
        view: &mut View,
        focused: bool,
        clock: &GameClock,
        budget: &Budget,
        timings: &mut Timings,
    ) -> Result<Frame, String> {
        // One that is moved on a step is no longer standing for this frame, which comes after
        // the same step of the servers here.
        let steps = clock.steps() != self.stepped;
        self.stepped = clock.steps();
        // While a script is stopped in the middle of something, nothing goes on without it.
        let stands = clock.stands() && !steps || self.client.runtime.is_behind();
        if steps && clock.stands() {
            clock.until_at_rest(STEPPING);
        }
        let now = match stands {
            true => self.clock.last(),
            false => self.clock.next(clock.seconds() - self.started, self.shown),
        };
        let delta = std::mem::take(&mut self.motion);
        if delta != [0.0, 0.0] {
            self.client.runtime.push_input(InputEvent::MouseMove {
                position: self.mouse.at(),
                delta,
            });
        }
        if now >= self.memory_asked + MEMORY_ASKED_EVERY {
            self.memory_asked = now;
            self.client.set_low_memory(memory::is_low());
        }
        if stands {
            self.world.stand(&self.client);
            // Recorded input goes on meanwhile.
            self.shown_at -= Pace::step_length();
        } else {
            let passed = self.world.step(&mut self.client, now, budget, timings)?;
            self.camera.advance(passed as f32);
        }
        self.serve_typing(view);
        let shot = Shot {
            pointer: self.apply_pointer_mode(view, focused),
            camera: self.camera(),
        };
        let renderer = view.renderer.as_mut();
        let picture = self
            .world
            .picture(&self.client, renderer, shot, budget, timings)?;
        for warning in picture.warnings {
            eprintln!("placewright-player: {warning}");
        }
        Ok(picture.frame)
    }

    /// The world as it stands, behind the fault screen.
    pub fn still(&mut self) -> Frame {
        let camera = self.camera();
        self.world.still(&self.client, camera)
    }

    /// The camera the picture is drawn from: the place's, or else the free one.
    fn camera(&self) -> Camera {
        self.place_camera().unwrap_or_else(|| self.camera.camera())
    }

    /// The place's camera, which the camera scripts move. With `--fly` it is used
    /// only once a script has taken it over by making it `Scriptable`; until then
    /// the picture comes from the free camera.
    fn place_camera(&self) -> Option<Camera> {
        let view = self.client.runtime.camera()?;
        let taken = || {
            let model = self.client.runtime.model().borrow();
            model.read(view.instance).item_name("CameraType")
        };
        if self.fly && taken().as_deref() != Some("Scriptable") {
            return None;
        }
        placewright_view::camera(&self.client)
    }
}
