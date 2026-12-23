//! The game the window is in: the client, its frames and the pictures of them.

use std::cell::RefCell;
use std::time::Instant;

use placewright_core::Value;
use placewright_render::{Frame, Pointer};
use placewright_roles::{ServerId, UserId};
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;
use placewright_scene::{EffectsCache, TerrainCache};
use placewright_script::{InputEvent, MouseBehavior};

use super::work::{Budget, Work};
use crate::client::Client;
use crate::dev::fly_camera::FlyCamera;
use crate::dev::replay::Replay;
use crate::dev::timings::Timings;
use crate::pace::Pace;
use crate::window::view::{View, BACKGROUND};

/// One game the window is in: the client, let in, and what its frames need.
pub struct Game {
    pub client: Client,
    /// Whose seat it holds, given up when it is left.
    pub server: ServerId,
    pub user: UserId,
    /// The images the pictures name, from the game's pack.
    pub images: ImageFeed,
    /// The interface as it was last painted.
    pub gui: GuiPainter,
    /// The terrain's mesh, kept while the terrain stays the same.
    pub terrain: RefCell<TerrainCache>,
    pub effects: RefCell<EffectsCache>,
    /// The client's clock started here.
    pub started: Instant,
    pub pace: Pace,
    pub camera: FlyCamera,
    pub fly: bool,
    /// Recorded input still to deliver, if a file of it was given.
    pub replay: Option<Replay>,
    /// The clock's reading at the last frame.
    pub last_frame: Option<f64>,
    /// Where the pointer was last seen, in pixels from the window's top left.
    pub pointer: [f32; 2],
    /// What the pointer was last made to do, so the window is told only of changes.
    pub pointer_mode: (MouseBehavior, bool, String),
    /// Where the pointer is held while scripts ask for it to be.
    pub held_at: Option<[f32; 2]>,
    /// How far the mouse has moved while held, since the last frame told of it.
    pub motion: [f32; 2],
    /// The pointer now shown: its name, its point and its size.
    pub pointer_image: Option<(&'static str, [f32; 2], [f32; 2])>,
    /// When the player was let in.
    pub let_in: Instant,
    /// The most chunks of the terrain seen waiting at once while loading, to be
    /// meshed or to have their body built, against which the loading screen
    /// measures how far along it is.
    pub terrain_most: usize,
    /// How many pieces of what the last picture needed the renderer had still to
    /// ready, and the most seen at once while loading.
    pub graphics_left: usize,
    pub graphics_most: usize,
    /// Which kind of work spread over frames has this frame's budget first.
    pub turn: Work,
    /// Whether the world, ready to be shown, has been drawn once behind the loading
    /// screen.
    pub warmed: bool,
    /// Whether the loading screen has gone and the world is shown.
    pub shown: bool,
    /// Whether the client held its steps at the last frame.
    pub held: bool,
}

impl Game {
    /// Runs the client's frame and the steps that are due, and says what to draw.
    /// The work spread over frames, building the terrain's body and decoding and
    /// handing over images, stops once `budget` is spent.
    pub fn step(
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
    pub fn picture(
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
}
