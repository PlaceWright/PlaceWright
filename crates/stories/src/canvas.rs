//! The window as pixels: a layout of `egui` and the stories' pictures within it, drawn by the
//! engine's renderer on its one graphics device. It is the same with a window and without one,
//! so that a test draws what a person sees.

use std::collections::HashMap;
use std::time::Duration;

use egui::epaint::text::VariationCoords;
use egui::{
    ColorImage, FontData, FontDefinitions, FontFamily, FontTweak, ImageData, PlatformOutput,
    RawInput, TextureId, ViewportId,
};
use placewright_render::{
    Attached, Image, Overlay, OverlayMesh, OverlayVertex, Presented, Renderer, WgpuRenderer,
};

/// What a layout leaves for the window to do.
pub struct Laid {
    pub platform: PlatformOutput,
    /// When it is to be laid out again, if nothing happens before.
    pub again: Duration,
}

pub struct Canvas {
    pub ctx: egui::Context,
    pub renderer: WgpuRenderer,
    /// The layout's images, which a new renderer is given again.
    images: HashMap<TextureId, ColorImage>,
    /// The window's size in pixels, and how many of them a point is.
    size: [u32; 2],
    scale: f32,
}

impl Canvas {
    /// A canvas for a window of this many pixels, `scale` of them to a point.
    pub fn new(attached: Attached, size: [u32; 2], scale: f32) -> Canvas {
        let ctx = egui::Context::default();
        set_up(&ctx);
        Canvas {
            ctx,
            renderer: renderer(attached, size),
            images: HashMap::new(),
            size,
            scale,
        }
    }

    /// Draws with another device from now on, as after the last was lost.
    pub fn renew(&mut self, attached: Attached) {
        self.renderer = renderer(attached, self.size);
        for (id, image) in &self.images {
            self.renderer
                .set_overlay_image(image_id(*id), None, &pixels(image));
        }
    }

    pub fn resize(&mut self, size: [u32; 2], scale: f32) {
        self.scale = scale;
        if size[0] > 0 && size[1] > 0 {
            self.size = size;
            self.renderer.set_window(size[0], size[1]);
        }
    }

    /// Lays the window out for what the person did since the last time.
    pub fn lay_out(&mut self, mut input: RawInput, show: impl FnMut(&mut egui::Ui)) -> Laid {
        let root = input.viewports.entry(ViewportId::ROOT).or_default();
        root.native_pixels_per_point = Some(self.scale);
        let mut full = self.ctx.run_ui(input, show);
        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.take_image(*id, delta);
            }
        }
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

    /// Shows the window as it was last laid out, with the stories' pictures as they are now.
    pub fn show(&mut self) -> Presented {
        self.renderer.show_window(None)
    }

    /// The pixels of the window as it was last laid out.
    pub fn capture(&mut self) -> Result<Image, String> {
        let image = self
            .renderer
            .capture_window(&placewright_view::empty_frame());
        image.map_err(|error| error.to_string())
    }
}

/// Gives a context our letters, which are the editor's and the wizard's.
fn set_up(ctx: &egui::Context) {
    let wix: &[u8] = include_bytes!("../../../assets/fonts/WixMadeforText.ttf");
    let mono: &[u8] = include_bytes!("../../../assets/fonts/RobotoMono.ttf");
    let mut all = FontDefinitions::default();
    for (name, bytes, family) in [
        ("wix", wix, FontFamily::Proportional),
        ("mono", mono, FontFamily::Monospace),
    ] {
        let tweak = FontTweak {
            coords: VariationCoords::new([(b"wght", 400.0)]),
            ..FontTweak::default()
        };
        let data = FontData::from_static(bytes).tweak(tweak);
        all.font_data.insert(name.to_owned(), data.into());
        let chain = all.families.entry(family).or_default();
        chain.insert(0, name.to_owned());
    }
    ctx.set_fonts(all);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 3.0);
        // A debug build marks in orange each box whose edge is between pixels.
        #[cfg(debug_assertions)]
        {
            style.debug.show_unaligned = false;
        }
    });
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
