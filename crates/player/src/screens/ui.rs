//! Screens drawn over the picture: laid out with `egui`, which needs no window and no
//! graphics of its own, and drawn by the renderer as its overlay. The window's
//! pointer is handed in; what each screen shows is the caller's.

use egui::{Event, Pos2, Rect, Vec2};
use placewright_render::{Image, Overlay, OverlayMesh, OverlayVertex, Renderer};
use winit::event::{ElementState, MouseButton, WindowEvent};

/// The layout and the pointer's events since the last frame.
pub struct Ui {
    context: egui::Context,
    events: Vec<Event>,
    /// The window's pixels to a point of layout.
    scale: f32,
    /// Where the pointer is, in pixels.
    pointer: Option<Pos2>,
}

impl Ui {
    pub fn new(scale: f32) -> Ui {
        let context = egui::Context::default();
        context.set_visuals(egui::Visuals::dark());
        Ui {
            context,
            events: Vec::new(),
            scale: scale.max(0.5),
            pointer: None,
        }
    }

    /// Takes in what the window says of the pointer and of its own scale.
    pub fn window_event(&mut self, event: &WindowEvent) {
        let at = |pixels: Pos2, scale: f32| Pos2::new(pixels.x / scale, pixels.y / scale);
        match event {
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = (*scale_factor as f32).max(0.5);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let pixels = Pos2::new(position.x as f32, position.y as f32);
                self.pointer = Some(pixels);
                self.events
                    .push(Event::PointerMoved(at(pixels, self.scale)));
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = None;
                self.events.push(Event::PointerGone);
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(pixels) = self.pointer {
                    self.events.push(Event::PointerButton {
                        pos: at(pixels, self.scale),
                        button: egui::PointerButton::Primary,
                        pressed: *state == ElementState::Pressed,
                        modifiers: Default::default(),
                    });
                }
            }
            _ => {}
        }
    }

    /// Lays out one frame of a screen over a picture of `size` pixels, at `time`
    /// seconds, and hands it to `renderer` as its overlay. Returns what `screen`
    /// returned.
    pub fn draw<T>(
        &mut self,
        renderer: &mut dyn Renderer,
        size: [u32; 2],
        time: f64,
        mut screen: impl FnMut(&mut egui::Ui) -> T,
    ) -> T {
        let scale = self.scale;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(size[0] as f32 / scale, size[1] as f32 / scale),
            )),
            time: Some(time),
            events: std::mem::take(&mut self.events),
            focused: true,
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let mut out = None;
        let mut full = self.context.run_ui(input, |ui| out = Some(screen(ui)));
        let mut textures = std::mem::take(&mut full.textures_delta);
        for (id, deltas) in &textures.set {
            for delta in deltas {
                let egui::ImageData::Color(image) = &delta.image;
                let rgba = image
                    .pixels()
                    .iter()
                    .flat_map(|pixel| pixel.to_array())
                    .collect();
                let [width, height] = image.resolution();
                if let Some(image) = Image::new(width as u32, height as u32, rgba) {
                    let at = delta.pos.map(|[x, y]| [x as u32, y as u32]);
                    renderer.set_overlay_image(image_id(*id), at, &image);
                }
            }
        }
        // Every change is applied; the renderer keeps what was freed until it is
        // replaced, which costs only memory.
        textures.clear();
        let ppp = full.pixels_per_point;
        let primitives = self.context.tessellate(full.shapes, ppp);
        renderer.set_overlay(overlay(primitives, ppp));
        out.expect("egui runs the screen at least once")
    }
}

/// The overlay image an `egui` texture is drawn from.
fn image_id(id: egui::TextureId) -> u64 {
    match id {
        egui::TextureId::Managed(id) => id,
        egui::TextureId::User(id) => id | 1 << 63,
    }
}

/// `egui`'s triangles, in points, as the renderer's overlay, in pixels.
fn overlay(primitives: Vec<egui::ClippedPrimitive>, ppp: f32) -> Overlay {
    let meshes = primitives
        .into_iter()
        .filter_map(|primitive| {
            let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive else {
                return None;
            };
            let clip = primitive.clip_rect;
            Some(OverlayMesh {
                image: image_id(mesh.texture_id),
                clip: [clip.min.x, clip.min.y, clip.max.x, clip.max.y].map(|edge| edge * ppp),
                vertices: mesh
                    .vertices
                    .iter()
                    .map(|vertex| OverlayVertex {
                        position: [vertex.pos.x * ppp, vertex.pos.y * ppp],
                        uv: [vertex.uv.x, vertex.uv.y],
                        colour: vertex.color.to_array(),
                    })
                    .collect(),
                indices: mesh.indices,
            })
        })
        .collect();
    Overlay { meshes }
}
