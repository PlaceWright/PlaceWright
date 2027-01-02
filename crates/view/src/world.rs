//! One frame of a game, as every host runs and draws it.

use std::sync::Arc;

use placewright_client::Client;
use placewright_render::{
    Automatic, Camera, Detail, Frame, FrameTimes, Image, Left, Pointer, Quality, Renderer, Runner,
    Transform,
};
use placewright_scene::cursors::{ARROW, HAND};
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;
use placewright_simulation::pace::Pace;

use crate::display::Display;
use crate::loading::IMAGE_WAIT;
use crate::mouse::Mouse;
use crate::scenery::{Scenery, Seen};
use crate::work::{Budget, Work};

/// The least time a frame gives to decoding what has come, and again to giving it to the
/// renderer, in seconds. Scripts that keep a frame busy for long, as a game's do while it
/// starts, would else leave a character plain for as long as they do. **Proposed.**
const LEAST_FEEDING: f64 = 0.002;

/// The longest a frame is taken to have lasted, in seconds, however long it did.
const LONGEST_FRAME: f64 = 0.25;

/// The most steps a frame runs, however many it is owed: a fifteenth of a second's. Scripts
/// are told of each, so on a slow machine a frame that made up for all of a late one would
/// be later still, and the next one more so. The game runs slow there instead.
/// **Proposed.**
const MOST_STEPS: u32 = 4;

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
    scenery: Scenery,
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
    /// Whether all but the interface of a teleport was ready as the last frame began.
    arrived: bool,
    /// When the interface of a teleport was first shown over this world.
    arriving_since: Option<f64>,
    /// How many pieces of what the last picture needed the renderer had still to
    /// ready.
    graphics_left: Left,
    /// How many images have been given to the renderer.
    images_given: usize,
    /// The pointers of our own, each with the pixel that is its point, as large as this
    /// display shows them, and whether the renderer has them.
    cursors_for: Display,
    cursors: Vec<(&'static str, Image, [u32; 2])>,
    cursors_given: bool,
}

impl WorldView {
    pub fn new(images: Option<ImageFeed>) -> WorldView {
        WorldView {
            images,
            gui: GuiPainter::new(),
            scenery: Scenery::default(),
            pace: Pace::default(),
            last_frame: None,
            passed: 0.0,
            last_turn: Work::Graphics,
            turn: None,
            held: false,
            arrived: false,
            arriving_since: None,
            // Not known to be ready until a picture has been.
            graphics_left: Left::UNKNOWN,
            images_given: 0,
            cursors_for: Display::default(),
            cursors: placewright_scene::cursors::all(1.0),
            cursors_given: false,
        }
    }

    /// Has the terrain meshed with `runner`, in at most `at_once` pieces of work at a time,
    /// beside the frames and not in them.
    pub fn mesh_with(&mut self, runner: Runner, at_once: usize) {
        self.scenery.mesh_with(runner, at_once);
    }

    /// Hears that pictures are given to `renderer` from now on, which holds nothing, as after
    /// the last one's device was lost. All that one was given is given again.
    pub fn renew(&mut self, renderer: &dyn Renderer) {
        if let Some(images) = &mut self.images {
            images.renew(renderer.takes_blocks());
        }
        self.gui.renew();
        self.scenery.renew();
        self.cursors_given = false;
        self.graphics_left = Left::UNKNOWN;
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
        let steps = self.pace.steps_due_at_most(now, MOST_STEPS);
        client.set_into_next(self.pace.into_next());
        self.take_turn(client);
        let building = self.may(client, Work::Body);
        meter.part("terrain body", || {
            client.build_terrain(&mut budget.in_turn(building))
        });
        meter.part("client", || client.frame(steps, self.passed))?;
        self.finish_arriving(client, now);
        Ok(self.passed)
    }

    /// Stands in for [`step`](Self::step) while the game stands still: no time passes, and
    /// what the picture lacks is given to the renderer as ever.
    pub fn stand(&mut self, client: &Client) {
        self.passed = 0.0;
        self.take_turn(client);
    }

    /// The kinds of work spread over frames that have some take turns at the frame's
    /// budget, so none holds the others back; one that comes later in the frame has what
    /// the one whose turn it is leaves, once that one has nothing left.
    fn take_turn(&mut self, client: &Client) {
        self.turn = self.last_turn.next(|work| self.has(client, work));
        self.last_turn = self.turn.unwrap_or(self.last_turn);
    }

    /// Takes away the interface that a teleport showed on the way, once the place can be
    /// seen without it, as the loading screen would go.
    fn finish_arriving(&mut self, client: &Client, now: f64) {
        if !client.runtime.shows_arriving_gui() {
            return;
        }
        let since = *self.arriving_since.get_or_insert(now);
        let images = self.images_left() > 0 && now - since <= IMAGE_WAIT;
        let held = self.held || client.holds_steps();
        let ready = !images && !held && self.terrain_left(client) == 0 && self.graphics_left() == 0;
        // Twice in turn, as a renderer that draws beside the host says what waited after the
        // frame before.
        if std::mem::replace(&mut self.arrived, ready) && ready {
            client.runtime.arriving_gui_done();
        }
    }

    /// The image scripts or the interface have the pointer wear: that of a
    /// `UIDragDetector` it drags with or is over, of a detector in the world, or else the
    /// game's `MouseIcon`. Empty for the usual one.
    pub fn icon(client: &Client) -> String {
        let dragging = client.runtime.gui().drag_cursor();
        if let Some(icon) = dragging {
            return icon.to_string();
        }
        let usual = client.runtime.mouse_icon();
        match client.reaching_icon() {
            // The hand of a detector that names no image gives way to the game's own.
            Some(icon) if icon.is_empty() && usual.is_empty() => HAND.to_owned(),
            Some(icon) if !icon.is_empty() => icon.to_string(),
            _ => usual,
        }
    }

    /// The pointer the picture is to hold, if the system's own is not to show: an image
    /// of the game's that a script chose, wherever the pointer is, by its middle and at
    /// its own size; or one of ours where the pointer is held. The arrow does not show
    /// while the pointer is held at the middle, as in first person: only an image a
    /// script chose does. `None` where scripts hid it too. The system's pointer stands
    /// in for an image until it has come. Either is as
    /// large as its pixels are in the interface.
    pub fn pointer(&mut self, client: &Client, mouse: &Mouse, display: Display) -> Option<Pointer> {
        if !client.runtime.mouse_icon_enabled() {
            return None;
        }
        if self.cursors_for != display {
            self.cursors_for = display;
            self.cursors = placewright_scene::cursors::all(display.scale());
            self.cursors_given = false;
        }
        let icon = Self::icon(client);
        let ours = |name: &str| self.cursors.iter().find(|(ours, ..)| *ours == name);
        let named = ours(&icon);
        if named.is_none() && !icon.is_empty() {
            let name: Arc<str> = icon.into();
            let size = self
                .images
                .as_mut()
                .and_then(|images| images.size_of(&name));
            if let Some(size) = size {
                let size = size.map(|side| side as f32 * display.scale());
                let at = display.to_picture(mouse.at());
                return Some(Pointer {
                    image: name,
                    position: [at[0] - size[0] / 2.0, at[1] - size[1] / 2.0],
                    size,
                });
            }
        }
        let at = display.to_picture(mouse.held_at()?);
        let arrow = || ours(ARROW).filter(|_| !mouse.centred());
        let (name, image, hot) = named.or_else(arrow)?;
        Some(Pointer {
            image: (*name).into(),
            position: [at[0] - hot[0] as f32, at[1] - hot[1] as f32],
            size: [image.width() as f32, image.height() as f32],
        })
    }

    /// The pointer of our own that the system's is to wear while it shows: the one a
    /// script chose by its name, or the arrow. A name `placewright_scene::cursors` has.
    pub fn worn(&self, client: &Client) -> &'static str {
        let icon = Self::icon(client);
        let named = self.cursors.iter().find(|(ours, ..)| *ours == icon);
        named.map_or(ARROW, |(name, ..)| name)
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
        if shot.pointer.is_some() && !self.cursors_given {
            self.cursors_given = true;
            for (name, image, _) in &self.cursors {
                renderer.set_image(name, image);
            }
        }
        let now = self.last_frame.unwrap_or(0.0);
        let passed = self.passed;
        let meshing = self.may(client, Work::Mesh);
        let mut frame = meter.part("picture and terrain mesh", || {
            self.read(client, shot, passed, &mut budget.in_turn(meshing))
        });
        let mut warnings: Vec<String> = self.scenery.take_warning().into_iter().collect();
        if let Some(images) = &mut self.images {
            frame.gui = meter.part("interface", || {
                let mut gui = client.runtime.gui();
                let layers = self.gui.paint(&mut gui, images);
                self.gui.deliver(renderer);
                layers
            });
            frame.viewports = meter.part("viewports", || {
                let model = client.runtime.model().borrow();
                placewright_scene::viewports(&model, &self.gui.views())
            });
        }
        self.scenery.deliver(renderer);
        let feeding = self.may(client, Work::Images);
        if let Some(images) = &mut self.images {
            // An image asked for now is drawn once it has come; until then its surface
            // is not drawn.
            images.follow(&client.runtime.model().borrow());
            images.want_frame(&frame);
            if client.is_choosing_look() {
                images.want_ahead(client.look_pieces());
            }
            warnings.extend(meter.part("images", || {
                images.poll_within(now, &mut budget.with_least(feeding, LEAST_FEEDING))
            }));
            let ready = images.ready();
            meter.part("images to the renderer", || {
                images.deliver_within(renderer, &mut budget.with_least(feeding, LEAST_FEEDING))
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
        let seen = Seen {
            model: &model,
            wires: &client.runtime.wires(),
            fonts: &mut client.runtime.gui().fonts,
            camera: shot.camera,
            time: client.runtime.time(),
            passed,
            asked: &asked,
        };
        let frame = self.scenery.read(seen, more);
        client.runtime.set_handles(self.scenery.take_handles());
        Frame {
            vignette: placewright_scene::death_vignette(client.dying()),
            pointer: shot.pointer,
            ..frame
        }
    }

    /// Whether there is work of this kind.
    fn has(&self, client: &Client, work: Work) -> bool {
        match work {
            Work::Body => client.terrain_waiting() > 0,
            Work::Mesh => self.scenery.terrain_waiting() > 0,
            Work::Images => self.images_left() > 0,
            Work::Graphics => self.graphics_left() > 0,
        }
    }

    /// Whether this kind of work may use what is left of this frame's budget.
    fn may(&self, client: &Client, work: Work) -> bool {
        Work::may(work, self.turn, |work| self.has(client, work))
    }

    /// Has the terrain and the effects drawn in this much detail.
    pub fn set_detail(&mut self, detail: &Detail) {
        self.scenery.set_detail(detail);
    }

    /// The player chose how much detail is drawn: `automatic`, the renderer and this go by
    /// it from now on. Returns the detail.
    pub fn choose_quality(
        &mut self,
        automatic: &mut Automatic,
        renderer: &mut dyn Renderer,
        quality: Quality,
    ) -> Detail {
        automatic.choose(quality);
        let detail = automatic.detail();
        renderer.set_detail(detail);
        self.set_detail(&detail);
        detail
    }

    /// Tells `automatic`, which picks the quality level and the resolution, of a frame
    /// that was shown: `interval` seconds after the one before it, for which the host
    /// worked `work` seconds before drawing it. When it picks others the renderer and
    /// this draw as that says. Returns the new detail then, and words to log of it.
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
            done_within: renderer.done_within(),
        })?;
        let detail = automatic.detail();
        renderer.set_detail(detail);
        self.set_detail(&detail);
        let words = format!(
            "quality level {} at {:.0}% of the size to {} at {:.0}%: a frame took {:.1} ms to draw",
            change.from.level.number(),
            change.from.resolution * 100.0,
            change.to.level.number(),
            change.to.resolution * 100.0,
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
        client.terrain_waiting() + self.scenery.terrain_waiting()
    }

    /// How many pieces of what the last picture needed the renderer had still to
    /// ready.
    pub fn graphics_left(&self) -> usize {
        self.graphics_left.total()
    }

    /// Whether all that draws the last picture is ready, though ground may still be missing
    /// from it.
    pub fn draws(&self) -> bool {
        self.graphics_left.pipelines == 0
    }
}

/// The camera to draw a client's picture from, as its scripts left it, if there is one.
pub fn camera(client: &Client) -> Option<Camera> {
    let view = client.runtime.camera()?;
    Some(Camera {
        transform: Transform {
            position: view.cframe.position,
            rotation: view.cframe.rotation,
        },
        field_of_view: view.field_of_view,
        parallel: view.parallel,
        takes_in: view.takes_in,
    })
}
