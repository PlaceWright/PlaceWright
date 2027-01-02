//! The picture as a part of a window, drawn on a device and read back.

use crate::live::frame;
use crate::support::{close, renderer, rgb};
use placewright_render::{Image, Overlay, OverlayMesh, OverlayVertex, Renderer};

/// A rectangle of an overlay image in the window's pixels.
fn quad(image: u64, [left, top, right, bottom]: [f32; 4], colour: [u8; 4]) -> OverlayMesh {
    let corner = |x: f32, y: f32, u: f32, v: f32| OverlayVertex {
        position: [x, y],
        uv: [u, v],
        colour,
    };
    OverlayMesh {
        image,
        clip: [0.0, 0.0, 400.0, 300.0],
        vertices: vec![
            corner(left, top, 0.0, 0.0),
            corner(right, top, 1.0, 0.0),
            corner(right, bottom, 1.0, 1.0),
            corner(left, bottom, 0.0, 1.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

#[test]
fn a_part_of_a_window_is_the_picture_a_whole_window_has() {
    for encodes in [true, false] {
        let Some(mut plain) = renderer(200, 120, encodes) else {
            return;
        };
        let Some(mut renderer) = renderer(200, 120, encodes) else {
            return;
        };
        let paper = Image::from_fn(8, 8, |_, _| [200, 40, 40, 255]);
        for renderer in [&mut plain, &mut renderer] {
            renderer.set_image("drawn", &paper);
        }
        let wanted = plain.capture(&frame()).unwrap();

        let white = Image::from_fn(1, 1, |_, _| [255; 4]);
        renderer.set_overlay_image(1, None, &white);
        renderer.set_window(400, 300);
        let overlay = |right: f32, bottom: f32| Overlay {
            meshes: vec![
                quad(1, [0.0, 0.0, 400.0, 300.0], [10, 20, 30, 255]),
                quad(Overlay::PICTURE, [50.0, 60.0, right, bottom], [255; 4]),
                // Something over the picture, as a menu is.
                quad(1, [50.0, 60.0, 70.0, 80.0], [90, 200, 90, 255]),
                // And something half seen through, mixed in sRGB as its layout has it.
                quad(1, [0.0, 280.0, 20.0, 300.0], [128, 128, 128, 128]),
            ],
        };
        renderer.set_overlay(overlay(250.0, 180.0));
        let window = renderer.capture_window(&frame()).unwrap();
        assert_eq!([window.width(), window.height()], [400, 300]);
        close(rgb(&window, 20, 20), [10, 20, 30], 1);
        close(rgb(&window, 60, 70), [90, 200, 90], 1);
        close(rgb(&window, 10, 290), [133, 138, 143], 1);
        for (x, y) in (0..200).flat_map(|x| (0..120).map(move |y| (x, y))) {
            if x >= 20 || y >= 20 {
                close(rgb(&window, x + 50, y + 60), rgb(&wanted, x, y), 1);
            }
        }

        // The part is made larger: the picture is drawn at its new size.
        renderer.resize(300, 200);
        renderer.set_overlay(overlay(350.0, 260.0));
        let larger = renderer.capture_window(&frame()).unwrap();
        plain.resize(300, 200);
        let wanted = plain.capture(&frame()).unwrap();
        for (x, y) in [(150, 100), (299, 199), (20, 199), (100, 90)] {
            close(rgb(&larger, x + 50, y + 60), rgb(&wanted, x, y), 1);
        }
    }
}

#[test]
fn a_window_shows_the_pictures_of_renderers_beside_its_own() {
    for encodes in [true, false] {
        let Some(mut plain) = renderer(200, 120, encodes) else {
            return;
        };
        let Some(mut window) = renderer(400, 300, encodes) else {
            return;
        };
        let paper = Image::from_fn(8, 8, |_, _| [200, 40, 40, 255]);
        plain.set_image("drawn", &paper);
        window.set_window(400, 300);
        let mut beside = window.beside(200, 120);
        beside.set_image("drawn", &paper);
        beside.draw_beside(&frame());
        window.show_beside(7, &beside);
        window.set_overlay(Overlay {
            meshes: vec![quad(7, [50.0, 60.0, 250.0, 180.0], [255; 4])],
        });
        let wanted = plain.capture(&frame()).unwrap();
        // What the window draws of its own shows nowhere, as nothing names it.
        let shown = window.capture_window(&frame()).unwrap();
        close(rgb(&shown, 20, 20), [0, 0, 0], 1);
        for (x, y) in (0..200).flat_map(|x| (0..120).map(move |y| (x, y))) {
            close(rgb(&shown, x + 50, y + 60), rgb(&wanted, x, y), 1);
        }

        window.forget_overlay_image(7);
        let gone = window.capture_window(&frame()).unwrap();
        close(rgb(&gone, 100, 100), [0, 0, 0], 1);
    }
}
