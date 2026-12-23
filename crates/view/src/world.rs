//! One frame of a game, as every host runs and draws it.

use placewright_client::Client;
use placewright_render::{
    Automatic, Camera, Color, Detail, Frame, FrameTimes, Lighting, Pointer, Post, Renderer,
};
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;
use placewright_scene::{Adornments, EffectsCache, TerrainCache};
use placewright_simulation::pace::Pace;

use crate::work::{Budget, Work};

/// What is shown until there is a sky to draw, and behind a loading screen.
const BACKGROUND: Color = Color::new(0.45, 0.62, 0.84);

/// The longest a frame is taken to have lasted, in seconds, however long it did.
const LONGEST_FRAME: f64 = 0.25;

/// Hears what each part of a frame does, for a host that measures its frames.
pub trait Meter {
    /// Runs `work`, the part of the frame called `name`.
    fn part<T>(&mut self, name: &'static str, work: impl FnOnce() -> T) -> T;
}

/// Measures nothing.
impl Meter for () {
    fn part<T>(&mut self, _: &'static str, work: impl FnOnce() -> T) -> T {
        work()
    }
}

/// What the host settles of a picture between the client's frame and the drawing.
#[derive(Clone, Debug, Default)]
pub struct Shot {
    pub camera: Camera,
    /// The pointer to draw in the picture, if the host draws it there.
    pub pointer: Option<Pointer>,
}

/// A picture to draw, and what went wrong making it, to warn of.
pub struct Picture {
    pub frame: Frame,
    pub warnings: Vec<String>,
}

/// What a host keeps between the frames of a game to run and draw them.
///
/// A frame is [`step`](Self::step), then what the host does of its own, such as its
/// camera and its pointer, then [`picture`](Self::picture), which leaves the frame
/// ready to be given to the renderer. The simulation steps that are due come first,
/// then input and the render step, then the picture: the picture must show the tree as
/// the render step saw it, or the camera a script places there trails a moving
/// character by a frame's steps.
pub struct WorldView {
    /// The images the pictures name, from the game's pack; `None` draws none, and no
    /// interface.
    pub images: Option<ImageFeed>,
    /// The interface as it was last painted.
    gui: GuiPainter,
    /// The terrain's mesh, kept while the terrain stays the same.
    terrain: TerrainCache,
    effects: EffectsCache,
    adornments: Adornments,
    pace: Pace,
    /// The clock's reading at the last frame, and how long after the one before it
    /// that frame is taken to have come.
    last_frame: Option<f64>,
    passed: f64,
    /// Which kind of work spread over frames last had a frame's budget first, and
    /// which has this frame's, if any has work.
    last_turn: Work,
    turn: Option<Work>,
    /// Whether the client held its steps as the last frame began.
    held: bool,
    /// How many pieces of what the last picture needed the renderer had still to
    /// ready.
    graphics_left: usize,
    /// How many images have been given to the renderer.
    images_given: usize,
}

impl WorldView {
    pub fn new(images: Option<ImageFeed>) -> WorldView {
        WorldView {
            images,
            gui: GuiPainter::new(),
            terrain: TerrainCache::new(),
            effects: EffectsCache::new(),
            adornments: Adornments::default(),
            pace: Pace::default(),
            last_frame: None,
            passed: 0.0,
            last_turn: Work::Graphics,
            turn: None,
            held: false,
            // Not known to be ready until a picture has been.
            graphics_left: 1,
            images_given: 0,
        }
    }

    /// Runs the client's frame at `now`, in seconds on the host's clock, with the
    /// steps that are due, after building the terrain's body while `budget` lasts.
    /// Returns how many seconds the frame is taken to have lasted.
    pub fn step(
        &mut self,
        client: &mut Client,
        now: f64,
        budget: &Budget,
        meter: &mut impl Meter,
    ) -> Result<f64, String> {
        let since = now - self.last_frame.replace(now).unwrap_or(now);
        self.passed = since.clamp(0.0, LONGEST_FRAME);
        self.held = client.holds_steps();
        let steps = self.pace.steps_due(now);
        client.set_into_next(self.pace.into_next());
        // The kinds of work spread over frames that have some take turns at the
        // frame's budget, so none holds the others back; one that comes later in the
        // frame has what the one whose turn it is leaves, once that one has nothing
        // left.
        self.turn = self.last_turn.next(|work| self.has(client, work));
        self.last_turn = self.turn.unwrap_or(self.last_turn);
        let building = self.may(client, Work::Body);
        meter.part("terrain body", || {
            client.build_terrain(&mut budget.in_turn(building))
        });
        meter.part("client", || client.frame(steps, self.passed))?;
        Ok(self.passed)
    }

    /// The picture of the client's tree after [`step`](Self::step), from `shot`'s
    /// camera, with the renderer given what it needs to draw it as far as `budget`
    /// allows: the terrain is meshed, the images that have come are decoded and handed
    /// over, and the graphics are readied.
    pub fn picture(
        &mut self,
        client: &Client,
        renderer: &mut dyn Renderer,
        shot: Shot,
        budget: &Budget,
        meter: &mut impl Meter,
    ) -> Result<Picture, String> {
        let now = self.last_frame.unwrap_or(0.0);
        let passed = self.passed;
        let meshing = self.may(client, Work::Mesh);
        let mut frame = meter.part("picture and terrain mesh", || {
            self.read(client, shot, passed, &mut budget.in_turn(meshing))
        });
        let mut warnings: Vec<String> = self.terrain.take_warning().into_iter().collect();
        if let Some(images) = &mut self.images {
            frame.gui = meter.part("interface", || {
                let mut gui = client.runtime.gui();
                let layers = self.gui.paint(&mut gui, images, &frame.lighting);
                self.gui.deliver(renderer);
                layers
            });
        }
        self.adornments.deliver(renderer);
        let feeding = self.may(client, Work::Images);
        if let Some(images) = &mut self.images {
            // An image asked for now is drawn once it has come; until then its surface
            // is not drawn.
            images.want_frame(&frame);
            warnings.extend(meter.part("images", || {
                images.poll_within(now, &mut budget.in_turn(feeding))
            }));
            let ready = images.ready();
            meter.part("images to the renderer", || {
                images.deliver_within(renderer, &mut budget.in_turn(feeding))
            });
            self.images_given += ready - images.ready();
        }
        let readying = self.may(client, Work::Graphics);
        self.graphics_left = meter
            .part("graphics", || {
                renderer.prepare(&frame, &mut budget.in_turn(readying))
            })
            .map_err(|error| error.to_string())?;
        Ok(Picture { frame, warnings })
    }

    /// The world as it stands, behind what the host shows over a game that has
    /// stopped: nothing in it moves on, and it has no interface.
    pub fn still(&mut self, client: &Client, camera: Camera) -> Frame {
        let shot = Shot {
            camera,
            pointer: None,
        };
        self.read(client, shot, 0.0, &mut || false)
    }

    /// What the client's tree looks like now, without the interface. The terrain's
    /// chunks that wait are meshed while `more` says so, and the effects run on by
    /// `passed` seconds.
    fn read(
        &mut self,
        client: &Client,
        shot: Shot,
        passed: f64,
        more: &mut dyn FnMut() -> bool,
    ) -> Frame {
        let asked = client.take_effect_commands();
        let model = client.runtime.model().borrow();
        let (blocks, highlights) = placewright_scene::blocks_and_highlights(&model);
        let effects = self.effects.read(&model, &shot.camera, passed, &asked);
        let time = client.runtime.time();
        let fonts = &mut client.runtime.gui().fonts;
        let adorns = self
            .adornments
            .read(&model, &client.runtime.wires(), fonts, &shot.camera);
        Frame {
            clear: BACKGROUND,
            camera: shot.camera,
            lighting: placewright_scene::lighting(&model),
            blocks,
            highlights,
            terrain: self.terrain.read_within(&model, more),
            time,
            vignette: placewright_scene::death_vignette(client.dying()),
            effects,
            adorns,
            post: placewright_scene::post(&model, time),
            gui: Vec::new(),
            pointer: shot.pointer,
        }
    }

    /// Whether there is work of this kind.
    fn has(&self, client: &Client, work: Work) -> bool {
        match work {
            Work::Body => client.terrain_waiting() > 0,
            Work::Mesh => self.terrain.waiting() > 0,
            Work::Images => self.images_left() > 0,
            Work::Graphics => self.graphics_left > 0,
        }
    }

    /// Whether this kind of work may use what is left of this frame's budget.
    fn may(&self, client: &Client, work: Work) -> bool {
        Work::may(work, self.turn, |work| self.has(client, work))
    }

    /// Has the terrain and the effects drawn in this much detail.
    pub fn set_detail(&mut self, detail: &Detail) {
        self.terrain.set_detail(detail);
        self.effects.set_detail(detail);
    }

    /// Tells `automatic`, which picks the quality level, of a frame that was shown:
    /// `interval` seconds after the one before it, for which the host worked `work`
    /// seconds before drawing it. When it picks another level the renderer and this
    /// draw as that says. Returns the new detail then, and words to log of it.
    pub fn pick_detail(
        &mut self,
        automatic: &mut Automatic,
        renderer: &mut dyn Renderer,
        interval: f64,
        work: f64,
    ) -> Option<(Detail, String)> {
        let change = automatic.frame(FrameTimes {
            interval,
            work,
            device: renderer.device_time(),
        })?;
        let detail = change.to.detail();
        renderer.set_detail(detail);
        self.set_detail(&detail);
        let words = format!(
            "quality level {} to {}: a frame took {:.1} ms to draw",
            change.from.number(),
            change.to.number(),
            change.took * 1000.0
        );
        Some((detail, words))
    }

    /// Whether the client held its steps as the last frame began.
    pub fn held(&self) -> bool {
        self.held
    }

    /// How many images asked for have not been given to the renderer.
    pub fn images_left(&self) -> usize {
        self.images
            .as_ref()
            .map_or(0, |images| images.pending() + images.ready())
    }

    /// How many images have been given to the renderer.
    pub fn images_given(&self) -> usize {
        self.images_given
    }

    /// How many chunks of the terrain wait to be meshed or to have their body built.
    pub fn terrain_left(&self, client: &Client) -> usize {
        client.terrain_waiting() + self.terrain.waiting()
    }

    /// How many pieces of what the last picture needed the renderer had still to
    /// ready.
    pub fn graphics_left(&self) -> usize {
        self.graphics_left
    }
}

/// The picture of nothing: what is shown behind a loading screen.
pub fn empty_frame() -> Frame {
    Frame {
        clear: BACKGROUND,
        camera: Camera::default(),
        lighting: Lighting::default(),
        blocks: Vec::new(),
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        effects: None,
        adorns: Vec::new(),
        post: Post::default(),
        gui: Vec::new(),
        pointer: None,
    }
}
