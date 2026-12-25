//! What each `ViewportFrame` shows, as a picture within the picture.
//!
//! See `.claude/docs/design/gui.md`.

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId};
use placewright_render::{Camera, Color, Frame, Lighting, PlainLight, Post, Sky, Viewport};

use crate::parts::look::Variants;
use crate::parts::worn::Worn;
use crate::{block, color, lighting, placed, transform};

/// A `ViewportFrame` the interface shows, and how large in the picture's pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub id: InstanceId,
    pub size: [u32; 2],
}

/// The name a `ViewportFrame`'s picture goes by.
pub(crate) fn name_of(id: InstanceId) -> Rc<str> {
    format!("viewport {id:?}").into()
}

/// The picture of each: every part in it, a model's and a `WorldModel`'s too, in its own
/// light, as its `CurrentCamera` sees them. One with no camera is seen from the place
/// saved or replicated with it.
pub fn viewports(model: &DataModel, shown: &[Shown]) -> Vec<Viewport> {
    if shown.is_empty() {
        return Vec::new();
    }
    let variants = Variants::default();
    let worn = Worn::of(model);
    worn.refresh(model);
    let picture = |shown: &Shown| {
        let inside = model.descendants(shown.id).unwrap_or_default().into_iter();
        let blocks = inside.filter_map(|id| block(model, id, &variants, &worn));
        let of = model.read(shown.id);
        let ambient = color(of, "Ambient", Color::WHITE);
        Viewport {
            name: name_of(shown.id),
            size: shown.size,
            frame: Rc::new(Frame {
                // What a mirror shows where there is no sky.
                clear: ambient,
                camera: camera(model, shown.id),
                lighting: Lighting {
                    plain: Some(PlainLight {
                        ambient,
                        light: color(of, "LightColor", Color::WHITE),
                        direction: of.finite_vector("LightDirection").unwrap_or_default(),
                    }),
                    sky: lighting::child(model, shown.id, "Sky").map(|sky| Sky {
                        sun: None,
                        moon: None,
                        star_count: 0,
                        celestial_bodies_shown: false,
                        ..lighting::sky(model, sky)
                    }),
                    ..Lighting::default()
                },
                blocks: blocks.collect(),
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
            }),
        }
    };
    shown.iter().map(picture).collect()
}

fn camera(model: &DataModel, frame: InstanceId) -> Camera {
    let of = model.read(frame);
    let plain = Camera::default();
    match of.instance_of("CurrentCamera", "Camera") {
        Some(camera) => Camera {
            transform: transform(model, camera).unwrap_or(plain.transform),
            field_of_view: model
                .read(camera)
                .number("FieldOfView", plain.field_of_view),
            ..plain
        },
        None => Camera {
            transform: of.cframe("CameraCFrame").map_or(plain.transform, placed),
            // Kept in radians, as places are saved.
            field_of_view: of
                .number("CameraFieldOfView", plain.field_of_view.to_radians())
                .to_degrees(),
            ..plain
        },
    }
}
