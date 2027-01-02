//! A story as a picture: its interface as the runtime laid it out, over a plain backdrop,
//! drawn by the engine's renderer. Nothing of the world is in it but what a `ViewportFrame`
//! shows.

use std::sync::Arc;

use placewright_client::FontFeed;
use placewright_native::work::runner;
use placewright_render::{
    Detail, Frame, GuiLayer, GuiPlace, GuiQuad, GuiShapes, Image, Left, Level, Renderer,
    WgpuRenderer,
};
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;
use placewright_view::work::Budget;

use crate::play::Play;
use crate::project::Content;

/// How long the work of getting pictures ready may take in one picture, in seconds.
const BUDGET: f64 = 0.006;

/// How many images are decoded beside the window at a time.
const AT_ONCE: usize = 2;

/// What is behind a story.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    #[default]
    Dark,
    Light,
}

impl Backdrop {
    fn colour(self) -> [f32; 4] {
        let grey = match self {
            Backdrop::Dark => 0.13,
            Backdrop::Light => 0.92,
        };
        [grey, grey, grey, 1.0]
    }

    pub fn other(self) -> Backdrop {
        match self {
            Backdrop::Dark => Backdrop::Light,
            Backdrop::Light => Backdrop::Dark,
        }
    }
}

/// What a story is drawn with. It outlives the story's runtime, as what the renderer has made
/// ready is the same for the next.
pub(crate) struct Look {
    pub renderer: WgpuRenderer,
    painter: GuiPainter,
    feeds: Option<(ImageFeed, FontFeed)>,
    left: Left,
    /// What was last drawn, and how.
    drawn: Option<(Vec<GuiLayer>, [u32; 2], Backdrop)>,
    /// Whether what it was last drawn with had in it what changes by itself.
    moves: bool,
    pub said: Vec<String>,
}

/// The pixels of a story `size` large where one of its pixels is `scale` of the picture's.
pub(crate) fn pixels(size: [u32; 2], scale: f32) -> [u32; 2] {
    size.map(|side| (side as f32 * scale).round().max(1.0) as u32)
}

impl Look {
    /// One that the window `of` shows.
    pub fn new(of: &WgpuRenderer) -> Look {
        let mut renderer = of.beside(1, 1);
        renderer.set_runner(runner("pipelines"));
        // There is no world to draw well.
        renderer.set_detail(Level::new(1).map_or(Detail::FULL, Level::detail));
        Look {
            renderer,
            painter: GuiPainter::new(),
            feeds: None,
            left: Left::UNKNOWN,
            drawn: None,
            moves: false,
            said: Vec::new(),
        }
    }

    /// Hears that what it draws is another runtime's from now on.
    pub fn begin(&mut self) {
        self.painter = GuiPainter::new();
        self.feeds = None;
        self.drawn = None;
    }

    fn feed(&mut self, content: &Content) {
        if self.feeds.is_some() {
            return;
        }
        if let (Some(one), Some(two)) = (content.loader(), content.loader()) {
            let mut images = ImageFeed::new(one);
            images.set_runner(runner("images"), AT_ONCE);
            images.take_blocks(self.renderer.takes_blocks());
            self.feeds = Some((images, FontFeed::new(two)));
        }
    }

    /// The picture of a story, and whether all of it is there.
    fn frame(
        &mut self,
        play: &Play,
        size: [u32; 2],
        backdrop: Backdrop,
        budget: &Budget,
        now: f64,
    ) -> Result<Frame, String> {
        let mut frame = placewright_view::empty_frame();
        let Some((images, fonts)) = &mut self.feeds else {
            return Ok(frame);
        };
        let mut gui = play.runtime.gui();
        self.said.extend(fonts.run(&mut gui, now));
        let behind = GuiShapes {
            quads: vec![GuiQuad::filled(
                [0.0, 0.0, size[0] as f32, size[1] as f32],
                backdrop.colour(),
            )],
            main: 0..1,
            ..GuiShapes::default()
        };
        frame.gui.push(GuiLayer {
            place: GuiPlace::Screen { offset: [0.0; 2] },
            shapes: Arc::new(behind),
        });
        let layers = self.painter.paint(&mut gui, images);
        drop(gui);
        let on_screen = |layer: &GuiLayer| matches!(layer.place, GuiPlace::Screen { .. });
        frame.gui.extend(layers.into_iter().filter(on_screen));
        self.painter.deliver(&mut self.renderer);
        let model = play.runtime.model().borrow();
        frame.viewports = placewright_scene::viewports(&model, &self.painter.views());
        images.follow(&model);
        images.want_frame(&frame);
        self.said
            .extend(images.poll_within(now, &mut budget.in_turn(true)));
        images.deliver_within(&mut self.renderer, &mut budget.in_turn(true));
        // Scripts draw into one without the interface being another.
        let drawn_in = model.instances_of("EditableImage").next().is_some();
        self.moves = !frame.viewports.is_empty() || drawn_in;
        let prepared = self.renderer.prepare(&frame, &mut budget.in_turn(true));
        self.left = prepared.map_err(|why| why.to_string())?;
        Ok(frame)
    }

    /// Whether more of the last picture is to come.
    pub fn waits(&self) -> bool {
        self.feeds.as_ref().is_none_or(|(images, fonts)| {
            images.pending() + images.ready() > 0 || fonts.pending() > 0
        }) || self.left.total() > 0
    }

    /// Draws the story, `size` large, for a window that shows a pixel of it as `scale` of its
    /// own, if it looks other than it did. Returns whether it was drawn. Until all of a new
    /// story is there, what was drawn before it stays: a saved file is no flash of a picture
    /// without its words.
    pub fn draw(
        &mut self,
        play: &Play,
        size: [u32; 2],
        scale: f32,
        backdrop: Backdrop,
        content: &Content,
        clock: &dyn Fn() -> f64,
    ) -> Result<bool, String> {
        self.feed(content);
        let pixels = pixels(size, scale);
        play.runtime.set_display_scale(scale);
        self.renderer.resize(pixels[0], pixels[1]);
        let budget = Budget::of(clock, BUDGET);
        let frame = self.frame(play, pixels, backdrop, &budget, clock())?;
        let same = self.drawn.as_ref().is_some_and(|(layers, was, behind)| {
            *was == pixels && *behind == backdrop && alike(layers, &frame.gui)
        });
        if self.feeds.is_none() || (same && !self.moves) || (self.drawn.is_none() && self.waits()) {
            return Ok(false);
        }
        self.renderer.draw_beside(&frame);
        // What was not all there is drawn again once it is.
        self.drawn = (!self.waits()).then_some((frame.gui, pixels, backdrop));
        Ok(true)
    }

    /// The picture as pixels, with all there is to come in it.
    pub fn capture(
        &mut self,
        play: &mut Play,
        size: [u32; 2],
        scale: f32,
        backdrop: Backdrop,
        content: &Content,
    ) -> Result<Image, String> {
        self.feed(content);
        let pixels = pixels(size, scale);
        play.runtime.set_display_scale(scale);
        self.renderer.resize(pixels[0], pixels[1]);
        let clock = || 0.0;
        let budget = Budget::of(&clock, f64::INFINITY);
        // The last of what comes may be laid out otherwise, as words are once their font is
        // there, and may ask for more.
        let mut still = 0;
        loop {
            let frame = self.frame(play, pixels, backdrop, &budget, 0.0)?;
            if self.waits() {
                still = 0;
                std::thread::sleep(std::time::Duration::from_millis(2));
            } else if still == 2 {
                let picture = self.renderer.capture(&frame);
                return picture.map_err(|why| why.to_string());
            } else {
                still += 1;
            }
            play.runtime.render_step(0.0);
        }
    }
}

/// Whether two pictures of one interface show the same. What was not painted anew is the very
/// same in both.
fn alike(one: &[GuiLayer], other: &[GuiLayer]) -> bool {
    one.len() == other.len()
        && one.iter().zip(other).enumerate().all(|(at, (one, other))| {
            // The first is the backdrop.
            at == 0 || (one.place == other.place && Arc::ptr_eq(&one.shapes, &other.shapes))
        })
}
