//! The world of the place that is open, as a picture: read from its tree with no client and
//! no scripts, in the way a client's is, and drawn by the same renderer.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

use placewright_client::FontFeed;
use placewright_core::adorn::Wires;
use placewright_core::DataModel;
use placewright_gui::{Gui, View};
use placewright_native::work::runner;
use placewright_pack::{MemoryFetch, Side};
use placewright_render::{Automatic, Camera, Detail, Frame, Left, Renderer, TerrainChunk};
use placewright_roles::BUILD_ID;
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;
use placewright_view::work::Budget;
use placewright_view::{Scenery, Seen};

use crate::document::Document;
use crate::output::Level;
use crate::pick::Surfaces;

/// The longest the effects run on by for one picture, in seconds.
const LONGEST: f64 = 0.1;

/// What is shown of a place, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub camera: Camera,
    /// In the window's pixels.
    pub size: [u32; 2],
    /// The window's pixels to a pixel of the interface.
    pub scale: f32,
    /// Whether the place's own interfaces are shown.
    pub interfaces: bool,
}

/// What a place's picture is made with. It is all made anew for another place.
pub struct Stage {
    place: u64,
    /// Which state of the project's assets its files are of.
    content: u64,
    scenery: Scenery,
    gui: Gui,
    painter: GuiPainter,
    /// The files pictures need, being read on a thread of their own, and then what reads them.
    coming: Option<Receiver<Result<MemoryFetch, String>>>,
    images: Option<ImageFeed>,
    fonts: Option<FontFeed>,
    last: Option<f64>,
    left: Left,
    moves: bool,
    said: Vec<(Level, String)>,
}

impl Stage {
    /// One for a place, whose project's assets are at this [state](crate::assets::Assets).
    pub fn new(document: &mut Document, content: u64) -> Stage {
        let mut gui = Gui::default();
        gui.fonts
            .find_system_fonts_with(placewright_native::system_fonts::finder());
        gui.attach_saved(document.drawn());
        let mut scenery = Scenery::default();
        scenery.mesh_with(runner("mesh"), at_once());
        let mut stage = Stage {
            place: document.serial(),
            content,
            scenery,
            gui,
            painter: GuiPainter::new(),
            coming: None,
            images: None,
            fonts: None,
            last: None,
            left: Left::UNKNOWN,
            moves: false,
            said: Vec::new(),
        };
        stage.read_files(document);
        stage
    }

    /// Gives what was drawn since the last time to who asks where a line meets it.
    pub fn tell_surfaces(&mut self, surfaces: &mut Surfaces, frame: &Frame) {
        surfaces.set_terrain(frame.terrain.as_ref().map(|terrain| &terrain.mesh));
        let images = self.images.as_mut();
        for (name, mesh) in images.map(ImageFeed::take_meshes).unwrap_or_default() {
            surfaces.add_mesh(name, &mesh);
        }
    }

    /// Whether it is this place's.
    pub fn is_of(&self, document: &Document) -> bool {
        self.place == document.serial()
    }

    /// Reads the engine's own content and the assets beside the place, which takes a while,
    /// on a thread.
    fn read_files(&mut self, document: &Document) {
        let (send, coming) = mpsc::channel();
        // A tree that was made and not opened has no file, and nothing beside it.
        let (around, unions) = (document.around(), Arc::clone(document.unions()));
        let read =
            move || {
                let files = placewright_assets::built_in_files(BUILD_ID, Side::Client, |builder| {
                    match around {
                        Some(around) => {
                            placewright_native::loose::add_place(builder, &around, &unions)
                        }
                        None => Ok(()),
                    }
                });
                // The stage may be gone by now.
                let _ = send.send(files);
            };
        let started = std::thread::Builder::new()
            .name("content".to_owned())
            .spawn(read);
        match started {
            Ok(_) => self.coming = Some(coming),
            Err(error) => self.say(format!("cannot read what the place shows: {error}")),
        }
    }

    /// Reads the files again once some of the project's assets are others. What is shown stays
    /// until they have come.
    pub fn follow_files(&mut self, document: &Document, content: u64) {
        if self.content != content && self.coming.is_none() {
            self.content = content;
            self.read_files(document);
        }
    }

    fn say(&mut self, words: String) {
        self.said.push((Level::Warning, words));
    }

    /// Takes the files once they have come.
    fn take_files(&mut self, renderer: &dyn Renderer) {
        let Some(coming) = &self.coming else {
            return;
        };
        let files = match coming.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(files) => files,
            Err(TryRecvError::Disconnected) => Err("its thread stopped".to_owned()),
        };
        self.coming = None;
        match files {
            Ok(files) => {
                let loader =
                    || placewright_assets::built_in_over(BUILD_ID, Side::Client, files.clone());
                let mut images = ImageFeed::new(loader());
                images.set_runner(runner("images"), at_once());
                images.take_blocks(renderer.takes_blocks());
                // From now on it says which it gives.
                images.take_meshes();
                self.images = Some(images);
                self.fonts = Some(FontFeed::new(loader()));
            }
            Err(error) => self.say(format!("the place's images cannot be read: {error}")),
        }
    }

    /// The picture of the place at `now`, in seconds on the clock of `budget`. What the
    /// renderer lacks for it is given to it as far as the budget lasts.
    pub fn picture(
        &mut self,
        document: &mut Document,
        shot: &Shot,
        renderer: &mut dyn Renderer,
        now: f64,
        budget: &Budget,
    ) -> Frame {
        self.take_files(renderer);
        let passed = now - self.last.replace(now).unwrap_or(now);
        if let Some(fonts) = &mut self.fonts {
            let warnings = fonts.run(&mut self.gui, now);
            self.said
                .extend(warnings.into_iter().map(|w| (Level::Warning, w)));
        }
        let Shot {
            camera,
            size,
            scale,
            interfaces,
        } = *shot;
        self.gui.scale = scale;
        let through = View {
            size: size.map(|side| side as f32 / scale),
            beyond: [0.0; 4],
            camera: Some(placewright_gui::Camera {
                cframe: placewright_core::value::CFrame {
                    position: camera.transform.position,
                    rotation: camera.transform.rotation,
                },
                field_of_view: camera.field_of_view,
                parallel: camera.parallel,
                takes_in: camera.takes_in,
            }),
        };
        self.gui.refresh(document.drawn(), &through);
        let model = document.model();
        let seen = Seen {
            model,
            wires: &Wires::default(),
            fonts: &mut self.gui.fonts,
            camera,
            time: now,
            passed: passed.clamp(0.0, LONGEST),
            asked: &[],
        };
        let mut frame = self.scenery.read(seen, &mut budget.in_turn(true));
        let warning = self.scenery.take_warning();
        self.said.extend(warning.map(|w| (Level::Warning, w)));
        if let Some(images) = &mut self.images {
            if interfaces {
                frame.gui = self.painter.paint(&mut self.gui, images);
                self.painter.deliver(renderer);
                frame.viewports = placewright_scene::viewports(model, &self.painter.views());
            }
            images.follow(model);
            images.want_frame(&frame);
            let warnings = images.poll_within(now, &mut budget.in_turn(true));
            self.said
                .extend(warnings.into_iter().map(|w| (Level::Warning, w)));
            images.deliver_within(renderer, &mut budget.in_turn(true));
        }
        self.scenery.deliver(renderer);
        match renderer.prepare(&frame, &mut budget.in_turn(true)) {
            Ok(left) => self.left = left,
            Err(error) => {
                self.left = Left::default();
                self.said.push((Level::Error, error.to_string()));
            }
        }
        self.moves = moves(model, &frame);
        frame
    }

    /// Whether another picture of the same would show more: something in it is still to
    /// come.
    pub fn waits(&self) -> bool {
        let images = self.images.as_ref();
        self.coming.is_some()
            || images.is_some_and(|images| images.pending() + images.ready() > 0)
            || self.fonts.as_ref().is_some_and(|fonts| fonts.pending() > 0)
            || self.scenery.terrain_waiting() > 0
            || self.left.total() > 0
    }

    /// Has the world drawn in this much detail.
    pub fn set_detail(&mut self, detail: &Detail) {
        self.scenery.set_detail(detail);
    }

    /// Has the world drawn in as much detail as pictures so long apart, in seconds, leave
    /// time for, where `worked` of it went before the last was drawn.
    pub fn pick_detail(
        &mut self,
        automatic: &mut Automatic,
        renderer: &mut dyn Renderer,
        interval: f64,
        worked: f64,
    ) {
        self.scenery
            .pick_detail(automatic, renderer, interval, worked);
    }

    /// Whether something in the last picture moves by itself.
    pub fn moves(&self) -> bool {
        self.moves
    }

    /// What there is to say of what could not be shown, told once.
    pub fn take_said(&mut self) -> Vec<(Level, String)> {
        std::mem::take(&mut self.said)
    }

    /// Hears that the renderer is another, which holds nothing.
    pub fn renew(&mut self, renderer: &dyn Renderer) {
        if let Some(images) = &mut self.images {
            images.renew(renderer.takes_blocks());
        }
        self.painter.renew();
        self.scenery.renew();
        self.left = Left::UNKNOWN;
    }

    /// Draws one picture after another until nothing in it is still to come, and gives the
    /// last. The clock of its pictures stands still at 0.
    pub fn whole_picture(
        &mut self,
        document: &mut Document,
        shot: &Shot,
        renderer: &mut dyn Renderer,
    ) -> Frame {
        let clock = || 0.0;
        loop {
            let frame = self.picture(
                document,
                shot,
                renderer,
                0.0,
                &Budget::of(&clock, f64::INFINITY),
            );
            if !self.waits() {
                return frame;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

/// How many pieces of work are done beside the window at a time.
fn at_once() -> usize {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    (threads / 2).clamp(1, 8)
}

/// The classes that send something out by themselves.
const LIVELY: &[&str] = &[
    "ParticleEmitter",
    "Fire",
    "Smoke",
    "Sparkles",
    "Beam",
    "VideoFrame",
];

/// Whether anything in a place's picture moves by itself: particles, water and clouds.
fn moves(model: &DataModel, frame: &Frame) -> bool {
    let waves = frame.terrain.as_ref().is_some_and(|terrain| {
        let wet = |chunk: &TerrainChunk| !chunk.water.indices.is_empty();
        terrain.water.wave_size > 0.0
            && terrain.water.wave_speed > 0.0
            && terrain.mesh.chunks().any(|(_, chunk)| wet(chunk))
    });
    // One that was deleted is kept, and is in no place.
    let lively = |class: &&str| !model.under(model.root(), class).is_empty();
    waves || frame.post.clouds.is_some() || LIVELY.iter().any(lively)
}
