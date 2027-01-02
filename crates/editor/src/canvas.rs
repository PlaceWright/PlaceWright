//! The window as pixels: the layout of `egui` and the world within it, drawn by the engine's
//! renderer on its one graphics device. It is the same with a window and without one, so
//! that a test draws what a person sees.

use std::collections::HashMap;
use std::time::Duration;

use egui::{ColorImage, ImageData, PlatformOutput, RawInput, TextureId, ViewportId};
use placewright_render::{
    Attached, Automatic, Image, Overlay, OverlayMesh, OverlayVertex, Presented, Renderer,
    WgpuRenderer,
};
use placewright_view::work::Budget;

use crate::stage::{Shot, Stage};
use crate::Editor;

/// How long the world's own work of getting ready may take in one picture, in seconds:
/// short enough that the window answers all the while.
const BUDGET: f64 = 0.008;

/// Pictures of the world further apart than this, in seconds, had a rest between them, which
/// tells nothing of how long one takes. A shorter rest is taken for a slow picture, which does
/// no harm: what picks the detail goes by the middle one of many.
const RESTED: f64 = 1.0;

/// What a layout leaves for the window to do.
pub struct Laid {
    pub platform: PlatformOutput,
    /// When it is to be laid out again, if nothing happens before.
    pub again: Duration,
}

pub struct Canvas {
    pub ctx: egui::Context,
    pub renderer: WgpuRenderer,
    stage: Option<Stage>,
    /// The layout's images, which a new renderer is given again.
    images: HashMap<TextureId, ColorImage>,
    /// The window's size in pixels, and how many of them a point is.
    size: [u32; 2],
    scale: f32,
    /// What the world's picture was last drawn from.
    drawn: Option<(u64, u64, Shot)>,
    /// What picks how much detail the world is drawn in, where it is picked.
    automatic: Option<Automatic>,
    /// When the world was last drawn and shown, if it was in the last picture.
    last: Option<f64>,
}

impl Canvas {
    /// A canvas for a window of this many pixels, `scale` of them to a point.
    pub fn new(attached: Attached, size: [u32; 2], scale: f32) -> Canvas {
        Canvas {
            ctx: egui::Context::default(),
            renderer: renderer(attached, size),
            stage: None,
            images: HashMap::new(),
            size,
            scale,
            drawn: None,
            automatic: None,
            last: None,
        }
    }

    /// Has the world drawn in as much detail as the machine has time for, as a game is, on a
    /// display that shows a picture every `period` seconds. Otherwise it is drawn in all there
    /// is, so that a picture to compare is the same on every machine.
    pub fn pick_detail(&mut self, period: f64) {
        self.automatic
            .get_or_insert_with(Automatic::new)
            .set_display(period);
    }

    /// Draws with another device from now on, as after the last was lost.
    pub fn renew(&mut self, attached: Attached) {
        self.renderer = renderer(attached, self.size);
        for (id, image) in &self.images {
            self.renderer
                .set_overlay_image(image_id(*id), None, &pixels(image));
        }
        if let Some(stage) = &mut self.stage {
            stage.renew(&self.renderer);
        }
        if let Some(automatic) = &self.automatic {
            self.renderer.set_detail(automatic.detail());
        }
        self.drawn = None;
    }

    pub fn resize(&mut self, size: [u32; 2], scale: f32) {
        self.scale = scale;
        if size[0] > 0 && size[1] > 0 {
            self.size = size;
            self.renderer.set_window(size[0], size[1]);
        }
    }

    /// Lays the editor out for what the person did since the last time.
    pub fn lay_out(&mut self, editor: &mut Editor, mut input: RawInput) -> Laid {
        let root = input.viewports.entry(ViewportId::ROOT).or_default();
        root.native_pixels_per_point = Some(self.scale);
        let mut full = self.ctx.run_ui(input, |ui| editor.ui(ui));
        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.take_image(*id, delta);
            }
        }
        // What is freed is drawn no more, and its number is never used again.
        for id in &full.textures_delta.free {
            self.images.remove(id);
        }
        let scale = full.pixels_per_point;
        let shapes = self.ctx.tessellate(full.shapes, scale);
        self.renderer.set_overlay(overlay(shapes, scale));
        let again = full.viewport_output.get(&ViewportId::ROOT);
        full.textures_delta.clear();
        Laid {
            platform: full.platform_output,
            again: again.map_or(Duration::MAX, |root| root.repaint_delay),
        }
    }

    fn take_image(&mut self, id: TextureId, delta: &egui::epaint::ImageDelta) {
        let ImageData::Color(image) = &delta.image;
        let at = delta.pos.map(|at| at.map(|n| n as u32));
        self.renderer
            .set_overlay_image(image_id(id), at, &pixels(image));
        match (delta.pos, self.images.get_mut(&id)) {
            (None, _) => drop(self.images.insert(id, (**image).clone())),
            (Some([x, y]), Some(held)) => {
                let ([wide, high], across) = (image.resolution(), held.resolution()[0]);
                for row in 0..high {
                    let (from, to) = (row * wide, (y + row) * across + x);
                    held.pixels_mut()[to..to + wide]
                        .copy_from_slice(&image.pixels()[from..from + wide]);
                }
            }
            (Some(_), None) => {}
        }
    }

    /// The world as it was last laid out is to be shown, if there is a place open.
    fn shot(&mut self, editor: &mut Editor) -> Option<Shot> {
        let (Some(document), Some(shown)) = (&mut editor.state.document, editor.state.shown) else {
            self.stage = None;
            self.drawn = None;
            return None;
        };
        let content = editor.state.assets.content;
        if let Some(stage) = self.stage.as_mut().filter(|stage| stage.is_of(document)) {
            stage.follow_files(document, content);
        }
        if !self
            .stage
            .as_ref()
            .is_some_and(|stage| stage.is_of(document))
        {
            let mut stage = Stage::new(document, content);
            if let Some(automatic) = &self.automatic {
                stage.set_detail(&automatic.detail());
            }
            self.stage = Some(stage);
        }
        let scale = self.scale;
        let size = [shown.rect.width(), shown.rect.height()];
        let size = size.map(|side| (side * scale).round().max(1.0) as u32);
        self.renderer.resize(size[0], size[1]);
        Some(Shot {
            camera: shown.camera,
            size,
            scale,
            interfaces: editor.state.preferences.interfaces,
        })
    }

    /// Shows the window as it was last laid out. The world is drawn anew only if it looks
    /// other than it did: with `moving` false, what moves by itself stands still. `clock` is
    /// in seconds, and the picture was `began` at a time on it.
    pub fn show(
        &mut self,
        editor: &mut Editor,
        clock: &dyn Fn() -> f64,
        began: f64,
        moving: bool,
    ) -> Presented {
        let shot = self.shot(editor);
        let world = shot
            .zip(editor.state.document.as_mut())
            .zip(self.stage.as_mut());
        let frame = world.and_then(|((shot, document), stage)| {
            let key = (document.serial(), document.revision(), shot);
            let same = self.drawn == Some(key);
            if same && !stage.waits() && !(moving && stage.moves()) {
                return None;
            }
            self.drawn = Some(key);
            let budget = Budget::of(clock, BUDGET);
            let frame = stage.picture(document, &shot, &mut self.renderer, clock(), &budget);
            stage.tell_surfaces(&mut editor.state.surfaces, &frame);
            for (level, words) in stage.take_said() {
                editor.state.output.say(level, words);
            }
            Some(frame)
        });
        let worked = clock() - began;
        let shown = self.renderer.show_window(frame.as_ref());
        if shown == Presented::Skipped {
            self.drawn = None;
        }
        // Only pictures of the world that follow one another tell how long one takes.
        let now = (frame.is_some() && shown == Presented::Yes).then(clock);
        let interval = now.zip(self.last).map(|(now, last)| now - last);
        self.last = now;
        if let (Some(interval), Some(stage), Some(automatic)) = (
            interval.filter(|interval| *interval < RESTED),
            &mut self.stage,
            &mut self.automatic,
        ) {
            stage.pick_detail(automatic, &mut self.renderer, interval, worked);
        }
        shown
    }

    /// Whether the world's picture is to be drawn again though nobody did anything: more of
    /// it is to come, or with `moving`, something in it moves by itself.
    pub fn is_restless(&self, moving: bool) -> bool {
        let stage = self.stage.as_ref();
        stage.is_some_and(|stage| stage.waits() || (moving && stage.moves()))
    }

    /// The pixels of the window as it was last laid out, with everything in the world waited
    /// for and its clock at 0.
    pub fn capture(&mut self, editor: &mut Editor) -> Result<Image, String> {
        let shot = self.shot(editor);
        let world = shot
            .zip(editor.state.document.as_mut())
            .zip(self.stage.as_mut());
        let frame = match world {
            Some(((shot, document), stage)) => {
                let frame = stage.whole_picture(document, &shot, &mut self.renderer);
                stage.tell_surfaces(&mut editor.state.surfaces, &frame);
                for (level, words) in stage.take_said() {
                    editor.state.output.say(level, words);
                }
                frame
            }
            None => placewright_view::empty_frame(),
        };
        self.drawn = None;
        let image = self.renderer.capture_window(&frame);
        image.map_err(|error| error.to_string())
    }
}

fn renderer(attached: Attached, size: [u32; 2]) -> WgpuRenderer {
    let mut renderer = WgpuRenderer::attached(attached);
    // Pipelines are made on threads of their own, and the window answers meanwhile.
    renderer.set_runner(placewright_native::work::runner("pipelines"));
    renderer.set_window(size[0], size[1]);
    renderer
}

fn pixels(image: &ColorImage) -> Image {
    let [width, height] = image.resolution().map(|side| side as u32);
    Image::from_fn(width, height, |x, y| {
        image.pixels()[(y * width + x) as usize].to_array()
    })
}

/// The overlay image an `egui` texture is drawn from.
fn image_id(id: TextureId) -> u64 {
    match id {
        TextureId::Managed(id) => id,
        TextureId::User(id) => id | 1 << 63,
    }
}

/// `egui`'s triangles, in points, as the renderer's overlay, in pixels.
fn overlay(shapes: Vec<egui::ClippedPrimitive>, scale: f32) -> Overlay {
    let meshes = shapes.into_iter().filter_map(|shape| {
        let egui::epaint::Primitive::Mesh(mesh) = shape.primitive else {
            return None;
        };
        let egui::Rect { min, max } = shape.clip_rect;
        let corners = mesh.vertices.iter().map(|corner| OverlayVertex {
            position: [corner.pos.x * scale, corner.pos.y * scale],
            uv: [corner.uv.x, corner.uv.y],
            colour: corner.color.to_array(),
        });
        Some(OverlayMesh {
            image: image_id(mesh.texture_id),
            clip: [min.x, min.y, max.x, max.y].map(|edge| edge * scale),
            vertices: corners.collect(),
            indices: mesh.indices,
        })
    });
    Overlay {
        meshes: meshes.collect(),
    }
}
