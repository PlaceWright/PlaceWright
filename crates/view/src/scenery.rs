//! A tree as it looks: the world of a [`Frame`], read the same way for a client that plays
//! it and for an editor that only shows it.

use placewright_core::adorn::{Handle, Wires};
use placewright_core::effects::EffectCommand;
use placewright_core::DataModel;
use placewright_render::{
    Automatic, Camera, Color, Detail, Frame, FrameTimes, Lighting, Post, Renderer, Runner,
};
use placewright_scene::{Adornments, EffectsCache, TerrainCache};
use placewright_text::Fonts;

/// What is shown until there is a sky to draw, and behind a loading screen.
const BACKGROUND: Color = Color::new(0.45, 0.62, 0.84);

/// A tree to read, and what is not in the tree that its picture goes by.
pub struct Seen<'a> {
    pub model: &'a DataModel,
    /// What scripts drew into wireframes.
    pub wires: &'a Wires,
    /// The fonts labels in the world are written in.
    pub fonts: &'a mut Fonts,
    pub camera: Camera,
    /// The clock that moves the water and the clouds, in seconds.
    pub time: f64,
    /// How many seconds the effects run on by.
    pub passed: f64,
    /// What scripts asked of the effects since the last picture.
    pub asked: &'a [EffectCommand],
}

/// What is kept between the pictures of one tree.
#[derive(Default)]
pub struct Scenery {
    /// The terrain's mesh, kept while the terrain stays the same.
    terrain: TerrainCache,
    effects: EffectsCache,
    adornments: Adornments,
}

impl Scenery {
    /// The world of a tree, without the interface. The terrain's chunks that wait are
    /// meshed while `more` says so.
    pub fn read(&mut self, seen: Seen<'_>, more: &mut dyn FnMut() -> bool) -> Frame {
        let Seen { model, camera, .. } = seen;
        let (blocks, highlights) = placewright_scene::kept_blocks(model);
        Frame {
            lighting: placewright_scene::lighting(model),
            blocks,
            highlights,
            effects: (self.effects).read(model, &camera, seen.passed, seen.asked),
            adorns: (self.adornments).read(model, seen.wires, seen.fonts, &camera),
            terrain: self.terrain.read_within(model, more),
            time: seen.time,
            post: placewright_scene::post(model, seen.time),
            camera,
            ..empty_frame()
        }
    }

    /// Has the terrain meshed with `runner`, in at most `at_once` pieces of work at a time,
    /// beside the frames and not in them.
    pub fn mesh_with(&mut self, runner: Runner, at_once: usize) {
        self.terrain.set_runner(runner, at_once);
    }

    /// How many chunks of the terrain wait to be meshed.
    pub fn terrain_waiting(&self) -> usize {
        self.terrain.waiting()
    }

    pub fn take_warning(&mut self) -> Option<String> {
        self.terrain.take_warning()
    }

    /// What the pointer can take hold of in the world, when last [read](Self::read).
    pub fn take_handles(&mut self) -> Vec<Handle> {
        self.adornments.take_handles()
    }

    /// Gives the renderer the letters in the world first drawn since the last call.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        self.adornments.deliver(renderer);
    }

    /// Hears that the renderer is another, which holds nothing.
    pub fn renew(&mut self) {
        self.adornments.renew();
    }

    /// Has the terrain and the effects drawn in this much detail.
    pub fn set_detail(&mut self, detail: &Detail) {
        self.terrain.set_detail(detail);
        self.effects.set_detail(detail);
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
}

/// The picture of nothing: what is shown behind a loading screen.
pub fn empty_frame() -> Frame {
    Frame {
        clear: BACKGROUND,
        camera: Camera::default(),
        lighting: Lighting::default(),
        blocks: Vec::new().into(),
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        effects: None,
        adorns: Vec::new(),
        post: Post::default(),
        gui: Vec::new(),
        viewports: Vec::new(),
        pointer: None,
    }
}
