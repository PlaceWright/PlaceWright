//! Interfaces drawn on a device and read back pixel by pixel. Each test is skipped where
//! there is no graphics adapter.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod support;

use std::rc::Rc;

use placewright_render::{
    Block, Camera, Color, Frame, GuiCast, GuiGradient, GuiGradientShape, GuiGradientTile, GuiGroup,
    GuiJoin, GuiLayer, GuiPaint, GuiPlace, GuiQuad, GuiShadow, GuiShape, GuiShapes, Image,
    Lighting, Material, PlainLight, Pointer, Renderer, Shape, Sky, Transform, Viewport,
    WgpuRenderer,
};
use support::{close, renderer, rgb};

const WHITE: [f32; 4] = [1.0; 4];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn frame(gui: Vec<GuiLayer>) -> Frame {
    Frame {
        clear: Color::WHITE,
        camera: Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
            ..Camera::default()
        },
        lighting: Lighting::default(),
        blocks: Vec::new(),
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        effects: None,
        adorns: Vec::new(),
        post: Default::default(),
        gui,
        viewports: Vec::new(),
        pointer: None,
    }
}

/// Shapes that are all drawn, with no group.
fn shapes(quads: Vec<GuiQuad>) -> GuiShapes {
    GuiShapes {
        main: 0..quads.len() as u32,
        quads,
        ..Default::default()
    }
}

fn screen(shapes: GuiShapes) -> GuiLayer {
    GuiLayer {
        place: GuiPlace::Screen { offset: [0.0; 2] },
        shapes: Rc::new(shapes),
    }
}

fn picture(renderer: &mut WgpuRenderer, shapes: GuiShapes) -> Image {
    renderer.capture(&frame(vec![screen(shapes)])).unwrap()
}

/// How much black there is on the white picture, in pixels.
fn ink(image: &Image) -> f32 {
    image
        .rgba()
        .chunks(4)
        .map(|pixel| 1.0 - f32::from(pixel[0]) / 255.0)
        .sum()
}

/// Draws something and checks the pixels.
type Check = fn(&mut WgpuRenderer);

/// All that is checked, with one renderer for each kind of target: making one compiles
/// every shader there is.
#[test]
fn interfaces_are_drawn_as_they_are_asked_for() {
    let checks: [(&str, Check); 21] = [
        (
            "a shadow is as dark in all as what casts it",
            a_shadow_is_as_dark_in_all_as_what_casts_it,
        ),
        (
            "a rectangle on whole pixels is crisp and colours are as given",
            a_rectangle_on_whole_pixels_is_crisp_and_colours_are_as_given,
        ),
        (
            "rounded corners cover what a circle does",
            rounded_corners_cover_what_a_circle_does,
        ),
        (
            "an outline turns a corner as its join says",
            an_outline_turns_a_corner_as_its_join_says,
        ),
        (
            "a clip hides what is outside it and does not turn",
            a_clip_hides_what_is_outside_it_and_does_not_turn,
        ),
        (
            "a turned rectangle keeps its area",
            a_turned_rectangle_keeps_its_area,
        ),
        (
            "a gradient runs from its first stop to its last",
            a_gradient_runs_from_its_first_stop_to_its_last,
        ),
        (
            "an image repeats without a seam and shows only its part",
            an_image_repeats_without_a_seam_and_shows_only_its_part,
        ),
        (
            "a pixelated image has hard edges and a smooth one does not",
            a_pixelated_image_has_hard_edges_and_a_smooth_one_does_not,
        ),
        (
            "a group is seen through as one",
            a_group_is_seen_through_as_one,
        ),
        (
            "glyphs show how much the atlas covers",
            glyphs_show_how_much_the_atlas_covers,
        ),
        (
            "a layer in the world is hidden by what is before it unless on top",
            a_layer_in_the_world_is_hidden_by_what_is_before_it_unless_on_top,
        ),
        (
            "a layer in the world is lit and seen from behind",
            a_layer_in_the_world_is_lit_and_seen_from_behind,
        ),
        (
            "the pointer stays above an interface",
            the_pointer_stays_above_an_interface,
        ),
        (
            "a layer moves changes and goes without its old shapes",
            a_layer_moves_changes_and_goes_without_its_old_shapes,
        ),
        (
            "a turned group shows its own turned corners",
            a_turned_group_shows_its_own_turned_corners,
        ),
        (
            "a gradient runs out from a point and round it",
            a_gradient_runs_out_from_a_point_and_round_it,
        ),
        (
            "a viewport shows its world over what is behind it",
            a_viewport_shows_its_world_over_what_is_behind_it,
        ),
        (
            "a viewport is lit by its own light alone",
            a_viewport_is_lit_by_its_own_light_alone,
        ),
        (
            "a viewport takes a tint and a clip and goes when it is not asked for",
            a_viewport_takes_a_tint_and_a_clip_and_goes_when_it_is_not_asked_for,
        ),
        (
            "metal in a viewport mirrors its sky and no other",
            metal_in_a_viewport_mirrors_its_sky_and_no_other,
        ),
    ];
    for encodes in [true, false] {
        let Some(mut renderer) = renderer(64, 64, encodes) else {
            return;
        };
        for (name, check) in checks {
            println!("{name}, into a target that encodes sRGB itself: {encodes}");
            check(&mut renderer);
        }
    }
}

fn image_paint(name: &str, tile: [f32; 2]) -> GuiPaint {
    GuiPaint::Image {
        name: name.into(),
        uv: [0.0, 0.0, 1.0, 1.0],
        tile,
        pixelated: false,
    }
}

fn a_rectangle_on_whole_pixels_is_crisp_and_colours_are_as_given(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 48);
    let colour = [0.2, 0.4, 0.6, 1.0];
    let image = picture(
        renderer,
        shapes(vec![
            GuiQuad::filled([10.0, 8.0, 31.0, 20.0], colour),
            GuiQuad::filled([40.0, 8.0, 60.0, 20.0], [0.0, 0.0, 0.0, 0.5]),
        ]),
    );
    for y in 0..48 {
        for x in 0..40 {
            let inside = (10..31).contains(&x) && (8..20).contains(&y);
            let wanted = if inside { [51, 102, 153] } else { [255; 3] };
            assert_eq!(rgb(&image, x, y), wanted, "at {x}, {y}");
        }
    }
    // Mixed as sRGB numbers: half black over white is the middle grey.
    close(rgb(&image, 50, 12), [127; 3], 1);
}

fn rounded_corners_cover_what_a_circle_does(renderer: &mut WgpuRenderer) {
    renderer.resize(128, 128);
    let quad = |corners| GuiQuad {
        corners,
        ..GuiQuad::filled([14.0, 14.0, 114.0, 114.0], BLACK)
    };
    let image = picture(renderer, shapes(vec![quad([500.0; 4])]));
    let circle = std::f32::consts::PI * 2500.0;
    assert!((ink(&image) - circle).abs() < 15.0, "{}", ink(&image));
    // Only the top right is rounded.
    let image = picture(renderer, shapes(vec![quad([0.0, 40.0, 0.0, 0.0])]));
    let cut = (1.0 - std::f32::consts::FRAC_PI_4) * 1600.0;
    assert!((10_000.0 - cut - ink(&image)).abs() < 5.0);
    assert_eq!(rgb(&image, 14, 14), [0; 3]);
    assert_eq!(rgb(&image, 113, 14), [255; 3]);
    assert_eq!(rgb(&image, 113, 113), [0; 3]);
}

fn an_outline_turns_a_corner_as_its_join_says(renderer: &mut WgpuRenderer) {
    renderer.resize(100, 100);
    let mut drawn = |join| {
        let quad = GuiQuad {
            band: Some((0.0, 20.0, join)),
            ..GuiQuad::filled([30.0, 30.0, 70.0, 70.0], BLACK)
        };
        picture(renderer, shapes(vec![quad]))
    };
    let sides = 4.0 * 40.0 * 20.0;
    for (join, corner) in [
        (GuiJoin::Round, std::f32::consts::FRAC_PI_4),
        (GuiJoin::Bevel, 0.5),
        (GuiJoin::Mitre, 1.0),
    ] {
        let image = drawn(join);
        let wanted = sides + 4.0 * 400.0 * corner;
        let got = ink(&image);
        assert!((got - wanted).abs() < 8.0, "{join:?}: {got}, not {wanted}");
        // Crisp on both sides of the band, and nothing within.
        assert_eq!(rgb(&image, 50, 9), [255; 3]);
        assert_eq!(rgb(&image, 50, 10), [0; 3]);
        assert_eq!(rgb(&image, 50, 29), [0; 3]);
        assert_eq!(rgb(&image, 50, 30), [255; 3]);
    }
}

fn a_clip_hides_what_is_outside_it_and_does_not_turn(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    let quad = GuiQuad {
        rotation: 45.0,
        clip: [20.0, 25.0, 40.0, 35.0],
        ..GuiQuad::filled([0.0, 0.0, 64.0, 64.0], BLACK)
    };
    let image = picture(renderer, shapes(vec![quad]));
    for y in 0..64 {
        for x in 0..64 {
            let inside = (20..40).contains(&x) && (25..35).contains(&y);
            let wanted = if inside { [0; 3] } else { [255; 3] };
            assert_eq!(rgb(&image, x, y), wanted, "at {x}, {y}");
        }
    }
}

fn a_turned_rectangle_keeps_its_area(renderer: &mut WgpuRenderer) {
    renderer.resize(128, 128);
    let quad = GuiQuad {
        rotation: 30.0,
        ..GuiQuad::filled([34.0, 54.0, 94.0, 74.0], BLACK)
    };
    let image = picture(renderer, shapes(vec![quad]));
    assert!((ink(&image) - 1200.0).abs() < 4.0, "{}", ink(&image));
    // Clockwise: the right end is lower.
    let at = |x: f32, y: f32| rgb(&image, x as u32, y as u32);
    assert_eq!(at(64.0 + 22.0, 64.0 + 12.5), [0; 3]);
    assert_eq!(at(64.0 + 22.0, 64.0 - 12.5), [255; 3]);
}

fn a_gradient_runs_from_its_first_stop_to_its_last(renderer: &mut WgpuRenderer) {
    renderer.resize(120, 40);
    let gradient = |tile, wide: f32| GuiGradient {
        stops_colour: vec![(0.0, [1.0, 0.0, 0.0]), (1.0, [0.0, 0.0, 1.0])],
        stops_alpha: Vec::new(),
        along: [1.0 / wide, 0.0],
        start: -10.0 / wide,
        across: Default::default(),
        shape: GuiGradientShape::Line,
        tile,
    };
    let quad = |top: f32, index| GuiQuad {
        gradient: Some(index),
        ..GuiQuad::filled([10.0, top, 110.0, top + 10.0], WHITE)
    };
    let mut wanted = shapes(vec![
        quad(0.0, 0),
        quad(10.0, 1),
        quad(20.0, 2),
        quad(30.0, 3),
    ]);
    wanted.gradients = vec![
        gradient(GuiGradientTile::Clamp, 100.0),
        gradient(GuiGradientTile::Repeat, 50.0),
        gradient(GuiGradientTile::Mirror, 50.0),
        GuiGradient {
            // A step in colour, and alpha to nothing.
            stops_colour: vec![
                (0.0, [1.0, 0.0, 0.0]),
                (0.5, [1.0, 0.0, 0.0]),
                (0.5, [0.0, 0.0, 1.0]),
                (1.0, [0.0, 0.0, 1.0]),
            ],
            stops_alpha: vec![(0.0, 1.0), (1.0, 0.0)],
            ..gradient(GuiGradientTile::Clamp, 100.0)
        },
    ];
    let image = picture(renderer, wanted);
    close(rgb(&image, 10, 5), [254, 0, 1], 1);
    close(rgb(&image, 60, 5), [126, 0, 129], 1);
    close(rgb(&image, 109, 5), [1, 0, 254], 1);
    close(rgb(&image, 59, 15), [3, 0, 252], 1);
    close(rgb(&image, 60, 15), [252, 0, 3], 1);
    close(rgb(&image, 60, 25), [3, 0, 252], 1);
    close(rgb(&image, 109, 25), [252, 0, 3], 1);
    close(rgb(&image, 59, 35), [255, 126, 126], 2);
    close(rgb(&image, 60, 35), [129, 129, 255], 2);
    close(rgb(&image, 109, 35), [254, 254, 255], 1);
}

fn an_image_repeats_without_a_seam_and_shows_only_its_part(renderer: &mut WgpuRenderer) {
    renderer.resize(128, 64);
    // The left half red, the right half blue.
    let halves = Image::from_fn(8, 8, |x, _| {
        if x < 4 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    });
    renderer.set_image("halves", &halves);
    renderer.set_image("grey", &Image::from_fn(64, 64, |_, _| [90, 90, 90, 255]));
    let quad = |edges, paint| GuiQuad {
        paint,
        ..GuiQuad::filled(edges, WHITE)
    };
    let part = GuiPaint::Image {
        name: "halves".into(),
        uv: [0.5, 0.0, 1.0, 1.0],
        tile: [1.0; 2],
        pixelated: false,
    };
    let image = picture(
        renderer,
        shapes(vec![
            quad([0.0, 0.0, 32.0, 8.0], image_paint("halves", [4.0, 1.0])),
            quad([0.0, 10.0, 60.0, 30.0], part),
            // Much smaller than its image, many times over: one flat grey.
            quad([64.0, 0.0, 128.0, 64.0], image_paint("grey", [7.3, 9.1])),
            quad(
                [0.0, 40.0, 60.0, 60.0],
                image_paint("never given", [1.0; 2]),
            ),
        ]),
    );
    for tile in 0..4 {
        for x in 0..8 {
            let wanted = if x < 4 { [255, 0, 0] } else { [0, 0, 255] };
            // A device's filter weights are in steps of 1/256, and one may land a step
            // off the middle of a texel: that much light of the next, which is 13 in
            // sRGB. A seam mixes the halves, which is over 100.
            close(rgb(&image, tile * 8 + x, 4), wanted, 13);
        }
    }
    for x in 0..60 {
        assert_eq!(rgb(&image, x, 20), [0, 0, 255], "the other part at {x}");
        assert_eq!(rgb(&image, x, 50), [255; 3]);
    }
    for y in 0..64 {
        for x in 64..128 {
            close(rgb(&image, x, y), [90; 3], 1);
        }
    }
}

fn a_pixelated_image_has_hard_edges_and_a_smooth_one_does_not(renderer: &mut WgpuRenderer) {
    renderer.resize(80, 40);
    renderer.set_image(
        "two",
        &Image::from_fn(2, 1, |x, _| if x == 0 { [0, 0, 0, 255] } else { [255; 4] }),
    );
    let quad = |left: f32, pixelated| GuiQuad {
        paint: GuiPaint::Image {
            name: "two".into(),
            uv: [0.0, 0.0, 1.0, 1.0],
            tile: [1.0; 2],
            pixelated,
        },
        ..GuiQuad::filled([left, 0.0, left + 40.0, 40.0], WHITE)
    };
    let image = picture(renderer, shapes(vec![quad(0.0, true), quad(40.0, false)]));
    assert_eq!(rgb(&image, 19, 20), [0; 3]);
    assert_eq!(rgb(&image, 20, 20), [255; 3]);
    let middle = rgb(&image, 60, 20)[0];
    assert!((100..230).contains(&middle), "{middle}");
    // Each end is its own colour, with nothing of the far one.
    assert_eq!(rgb(&image, 40, 20), [0; 3]);
    assert_eq!(rgb(&image, 79, 20), [255; 3]);
}

fn a_group_is_seen_through_as_one(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    let shown = |index, edges, alpha| GuiQuad {
        paint: GuiPaint::Group(index),
        ..GuiQuad::filled(edges, [1.0, 1.0, 1.0, alpha])
    };
    let whole = [4.0, 4.0, 60.0, 60.0];
    let group = |quads| GuiGroup {
        quads,
        bounds: whole,
    };
    let quads = vec![
        GuiQuad::filled([10.0, 10.0, 40.0, 40.0], RED),
        GuiQuad::filled([20.0, 20.0, 50.0, 50.0], BLUE),
        // The outer group holds the inner one and a square of its own.
        shown(0, whole, 1.0),
        GuiQuad::filled([44.0, 4.0, 60.0, 12.0], GREEN),
        shown(1, whole, 0.5),
    ];
    let image = picture(
        renderer,
        GuiShapes {
            quads,
            main: 4..5,
            groups: vec![group(0..2), group(2..4)],
            gradients: Vec::new(),
        },
    );
    close(rgb(&image, 15, 15), [255, 127, 127], 1);
    close(rgb(&image, 30, 30), [127, 127, 255], 1);
    close(rgb(&image, 50, 8), [127, 255, 127], 1);
    assert_eq!(rgb(&image, 6, 30), [255; 3]);
    // Its edges are as crisp as the squares in it.
    close(rgb(&image, 10, 10), [255, 127, 127], 1);
    assert_eq!(rgb(&image, 9, 10), [255; 3]);
}

fn glyphs_show_how_much_the_atlas_covers(renderer: &mut WgpuRenderer) {
    renderer.resize(32, 32);
    let atlas = [64, 64];
    let glyph = GuiQuad {
        paint: GuiPaint::Glyph {
            uv: [10.0, 20.0, 12.0, 22.0],
        },
        ..GuiQuad::filled([5.0, 5.0, 7.0, 7.0], BLACK)
    };
    let layer = screen(shapes(vec![glyph]));
    let shot = |renderer: &mut WgpuRenderer| renderer.capture(&frame(vec![layer.clone()])).unwrap();
    // Nothing until the atlas is given.
    assert_eq!(ink(&shot(renderer)), 0.0);
    renderer.set_gui_glyphs(atlas, [10, 20], 2, 2, &[255, 128, 64, 0]);
    // Patches that do not fit are left out.
    renderer.set_gui_glyphs(atlas, [63, 0], 2, 1, &[255, 255]);
    renderer.set_gui_glyphs(atlas, [0, 0], 2, 1, &[255]);
    let image = shot(renderer);
    let wanted = [
        (5, 5, 0),
        (6, 5, 127),
        (5, 6, 191),
        (6, 6, 255),
        (7, 5, 255),
    ];
    for (x, y, grey) in wanted {
        close(rgb(&image, x, y), [grey; 3], 1);
    }
    // Another size starts empty.
    renderer.set_gui_glyphs([128, 128], [0, 0], 1, 1, &[255]);
    assert_eq!(ink(&shot(renderer)), 0.0);
}

/// A black square two studs wide, straight ahead at this distance.
fn ahead(distance: f32, on_top: bool, light: [f32; 3], colour: [f32; 4]) -> GuiLayer {
    GuiLayer {
        place: GuiPlace::World {
            origin: [-1.0, 1.0, -distance],
            right: [0.02, 0.0, 0.0],
            down: [0.0, -0.02, 0.0],
            on_top,
            light,
        },
        shapes: Rc::new(shapes(vec![GuiQuad::filled(
            [0.0, 0.0, 100.0, 100.0],
            colour,
        )])),
    }
}

fn block(distance: f32) -> Block {
    Block {
        model: None,
        transform: Transform::at([0.0, 0.0, -distance]),
        size: [1.0, 8.0, 1.0],
        shape: Shape::Block,
        bevel: 0.0,
        color: Color::WHITE,
        transparency: 0.0,
        cast_shadow: false,
        faded_here: false,
        material: Material::SmoothPlastic,
        reflectance: 0.0,
        finish: Default::default(),
        surfaces: Vec::new(),
    }
}

fn a_layer_in_the_world_is_hidden_by_what_is_before_it_unless_on_top(renderer: &mut WgpuRenderer) {
    renderer.resize(100, 100);
    // Four studs away, a stud is 12.5 pixels: the square is 25 wide, from 37.5.
    let mut shot = |on_top, blocks| {
        let layer = ahead(4.0, on_top, [1.0; 3], [0.2, 0.4, 0.6, 1.0]);
        let wanted = Frame {
            blocks,
            ..frame(vec![layer])
        };
        renderer.capture(&wanted).unwrap()
    };
    let open = shot(false, Vec::new());
    close(rgb(&open, 50, 50), [51, 102, 153], 1);
    close(rgb(&open, 38, 50), [51, 102, 153], 1);
    close(rgb(&open, 61, 61), [51, 102, 153], 1);
    assert_eq!(rgb(&open, 36, 50), [255; 3]);
    // Half of the pixel its edge crosses.
    assert!((60..240).contains(&rgb(&open, 37, 50)[0]));
    // A block in front hides its middle and not its sides.
    let behind = shot(false, vec![block(3.0)]);
    assert_ne!(rgb(&behind, 50, 50), [51, 102, 153]);
    close(rgb(&behind, 39, 50), [51, 102, 153], 1);
    let over = shot(true, vec![block(3.0)]);
    close(rgb(&over, 50, 50), [51, 102, 153], 1);
    // Lying on a block's face it is not hidden by it.
    let on = shot(false, vec![block(4.5)]);
    close(rgb(&on, 50, 50), [51, 102, 153], 1);
    close(rgb(&on, 45, 42), [51, 102, 153], 1);
}

fn a_layer_in_the_world_is_lit_and_seen_from_behind(renderer: &mut WgpuRenderer) {
    renderer.resize(100, 100);
    let mut layer = ahead(4.0, false, [0.5, 0.0, 1.0], WHITE);
    let image = renderer.capture(&frame(vec![layer.clone()])).unwrap();
    close(rgb(&image, 50, 50), [188, 0, 255], 1);
    // Turned about, its first pixel is at the right.
    if let GuiPlace::World { origin, right, .. } = &mut layer.place {
        (*origin, *right) = ([1.0, 1.0, -4.0], [-0.02, 0.0, 0.0]);
    }
    let image = renderer.capture(&frame(vec![layer])).unwrap();
    close(rgb(&image, 50, 50), [188, 0, 255], 1);
}

fn the_pointer_stays_above_an_interface(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    renderer.set_image("pointer", &Image::from_fn(8, 8, |_, _| [255, 0, 0, 255]));
    let full = || screen(shapes(vec![GuiQuad::filled([0.0, 0.0, 64.0, 64.0], BLUE)]));
    let mut wanted = frame(vec![full()]);
    wanted.pointer = Some(Pointer {
        image: "pointer".into(),
        position: [20.0, 20.0],
        size: [8.0, 8.0],
    });
    let image = renderer.capture(&wanted).unwrap();
    assert_eq!(rgb(&image, 20, 20), [255, 0, 0]);
    assert_eq!(rgb(&image, 27, 27), [255, 0, 0]);
    assert_eq!(rgb(&image, 28, 27), [0, 0, 255]);
}

fn a_layer_moves_changes_and_goes_without_its_old_shapes(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    let square = |colour| {
        screen(shapes(vec![GuiQuad::filled(
            [0.0, 0.0, 10.0, 10.0],
            colour,
        )]))
    };
    let (red, green) = (square(RED), square(GREEN));
    let mut shot = |layers| renderer.capture(&frame(layers)).unwrap();
    let image = shot(vec![red.clone(), green.clone()]);
    assert_eq!(rgb(&image, 5, 5), [0, 255, 0]);
    // The other way round, and one moved.
    let mut moved = red.clone();
    moved.place = GuiPlace::Screen {
        offset: [20.0, 30.0],
    };
    let image = shot(vec![green.clone(), red.clone(), moved]);
    assert_eq!(rgb(&image, 5, 5), [255, 0, 0]);
    assert_eq!(rgb(&image, 25, 35), [255, 0, 0]);
    let image = shot(vec![square(BLUE), green]);
    assert_eq!(rgb(&image, 5, 5), [0, 255, 0]);
    assert_eq!(rgb(&image, 25, 35), [255; 3]);
    assert_eq!(ink(&shot(Vec::new())), 0.0);
}

/// A glyph atlas of one round dot 14 texels wide, for words that are only dots.
fn dots(renderer: &mut WgpuRenderer) {
    let coverage: Vec<u8> = (0..256)
        .map(|index| {
            let (x, y) = ((index % 16) as f32 - 7.5, (index / 16) as f32 - 7.5);
            ((7.5 - x.hypot(y)).clamp(0.0, 1.0) * 255.0) as u8
        })
        .collect();
    renderer.set_gui_glyphs([256, 256], [0, 0], 16, 16, &coverage);
}

/// Something of everything a layer can hold, 620 by 400 pixels.
fn sheet() -> GuiShapes {
    let panel = [0.13, 0.15, 0.2, 1.0];
    let mut quads = vec![GuiQuad {
        corners: [16.0; 4],
        ..GuiQuad::filled([10.0, 10.0, 610.0, 390.0], panel)
    }];
    for (row, join) in [GuiJoin::Round, GuiJoin::Bevel, GuiJoin::Mitre]
        .into_iter()
        .enumerate()
    {
        for (column, rotation) in [0.0, 12.0, 45.0].into_iter().enumerate() {
            let left = 40.0 + column as f32 * 75.0;
            let top = 40.0 + row as f32 * 70.0;
            let fill = GuiQuad {
                rotation,
                ..GuiQuad::filled([left, top, left + 40.0, top + 30.0], [0.9, 0.6, 0.2, 1.0])
            };
            quads.push(GuiQuad {
                band: Some((0.0, 6.0, join)),
                colour: WHITE,
                ..fill.clone()
            });
            quads.push(fill);
        }
    }
    for (index, corners) in [[4.0; 4], [30.0; 4], [0.0, 20.0, 0.0, 20.0]]
        .into_iter()
        .enumerate()
    {
        let left = 270.0 + index as f32 * 110.0;
        let fill = GuiQuad {
            corners,
            gradient: Some(index as u32),
            ..GuiQuad::filled([left, 40.0, left + 90.0, 90.0], WHITE)
        };
        quads.push(fill.clone());
        for (low, high) in [(0.0, 1.0), (3.0, 5.0)] {
            quads.push(GuiQuad {
                band: Some((low, high, GuiJoin::Round)),
                gradient: None,
                ..fill.clone()
            });
        }
    }
    let ring = |edges, tile, pixelated, rotation| GuiQuad {
        rotation,
        paint: GuiPaint::Image {
            name: "ring".into(),
            uv: [0.0, 0.0, 1.0, 1.0],
            tile,
            pixelated,
        },
        ..GuiQuad::filled(edges, WHITE)
    };
    quads.push(ring([270.0, 110.0, 334.0, 174.0], [1.0; 2], false, 0.0));
    quads.push(ring([344.0, 110.0, 408.0, 174.0], [1.0; 2], true, 0.0));
    quads.push(ring([418.0, 110.0, 482.0, 174.0], [1.0; 2], false, 20.0));
    quads.push(ring([500.0, 110.0, 590.0, 174.0], [5.6, 4.0], false, 0.0));
    for index in 0..30 {
        let left = 270.0 + index as f32 * 11.0;
        let size = 4.0 + index as f32 * 0.4;
        quads.push(GuiQuad {
            paint: GuiPaint::Glyph {
                uv: [0.0, 0.0, 16.0, 16.0],
            },
            rotation: 10.0,
            ..GuiQuad::filled([left, 190.0, left + size, 190.0 + size], WHITE)
        });
    }
    // A scrolled list, cut by its frame.
    for row in 0..6 {
        let top = 225.0 + row as f32 * 26.0;
        quads.push(GuiQuad {
            corners: [6.0; 4],
            clip: [270.0, 235.0, 420.0, 340.0],
            ..GuiQuad::filled([270.0, top, 420.0, top + 22.0], [0.3, 0.5, 0.9, 1.0])
        });
    }
    quads.push(GuiQuad {
        paint: GuiPaint::Group(0),
        corners: [20.0; 4],
        rotation: -8.0,
        ..GuiQuad::filled([450.0, 230.0, 590.0, 350.0], [1.0, 1.0, 1.0, 0.6])
    });
    let main = 0..quads.len() as u32;
    quads.push(GuiQuad::filled(
        [450.0, 230.0, 590.0, 350.0],
        [0.8, 0.2, 0.3, 1.0],
    ));
    quads.push(GuiQuad::filled([470.0, 250.0, 540.0, 320.0], WHITE));
    quads.push(GuiQuad::filled(
        [500.0, 280.0, 570.0, 340.0],
        [0.1, 0.7, 0.4, 1.0],
    ));
    let groups = vec![GuiGroup {
        quads: main.end..quads.len() as u32,
        bounds: [450.0, 230.0, 590.0, 350.0],
    }];
    let gradient = |left: f32, along: [f32; 2], tile| GuiGradient {
        stops_colour: vec![
            (0.0, [1.0, 0.3, 0.3]),
            (0.5, [1.0, 1.0, 0.4]),
            (1.0, [0.3, 0.5, 1.0]),
        ],
        stops_alpha: vec![(0.0, 1.0), (1.0, 0.4)],
        along,
        start: -(left * along[0] + 40.0 * along[1]),
        across: Default::default(),
        shape: GuiGradientShape::Line,
        tile,
    };
    GuiShapes {
        quads,
        main,
        groups,
        gradients: vec![
            gradient(270.0, [1.0 / 90.0, 0.0], GuiGradientTile::Clamp),
            gradient(380.0, [0.0, 1.0 / 25.0], GuiGradientTile::Mirror),
            gradient(490.0, [1.0 / 60.0, 1.0 / 60.0], GuiGradientTile::Repeat),
        ],
    }
}

/// Writes `gui-sheet.ppm` in the system's temporary folder, to be looked at: the sheet
/// on the screen, then the same standing in the world, aslant and small.
#[test]
#[ignore = "writes a picture to look at"]
fn a_sheet_to_look_at() {
    let (width, height) = (1280, 860);
    let Some(mut renderer) = renderer(width, height, true) else {
        return;
    };
    dots(&mut renderer);
    // Clear pixels whose colour is black, as many an image has.
    renderer.set_image(
        "ring",
        &Image::from_fn(16, 16, |x, y| {
            let far = (x as f32 - 7.5).hypot(y as f32 - 7.5);
            if (4.0..7.5).contains(&far) {
                [255, 220, 80, 255]
            } else {
                [0; 4]
            }
        }),
    );
    let shapes = Rc::new(sheet());
    let world = |origin, right, down| GuiLayer {
        place: GuiPlace::World {
            origin,
            right,
            down,
            on_top: false,
            light: [1.0; 3],
        },
        shapes: Rc::clone(&shapes),
    };
    let layers = vec![
        GuiLayer {
            place: GuiPlace::Screen { offset: [0.0; 2] },
            shapes: Rc::clone(&shapes),
        },
        world([0.2, 6.0, -6.0], [0.012, 0.0, -0.012], [0.0, -0.014, 0.0]),
        world([-8.0, -0.2, -8.0], [0.013, 0.0, 0.0], [0.0, -0.012, 0.006]),
        world([4.0, -4.0, -20.0], [0.01, 0.0, 0.0], [0.0, -0.01, 0.0]),
    ];
    let mut wanted = frame(layers);
    wanted.clear = Color::new(0.75, 0.8, 0.85);
    let image = renderer.capture(&wanted).unwrap();
    let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
    out.extend(image.rgba().chunks(4).flat_map(|pixel| &pixel[..3]));
    let path = std::env::temp_dir().join("gui-sheet.ppm");
    std::fs::write(&path, out).unwrap();
    println!("{}", path.display());
}

/// Says what 5,000 quads cost, new each frame and unchanged. Run it alone, with
/// `--release --nocapture`.
#[test]
#[ignore = "measures, and checks nothing"]
fn what_five_thousand_quads_cost() {
    let Some(mut renderer) = renderer(1920, 1080, true) else {
        return;
    };
    dots(&mut renderer);
    renderer.set_image("grey", &Image::from_fn(64, 64, |_, _| [90, 90, 90, 255]));
    let quads: Vec<GuiQuad> = (0..5000)
        .map(|index| {
            let (left, top) = ((index % 100) as f32 * 19.0, (index / 100) as f32 * 21.0);
            GuiQuad {
                paint: match index % 5 {
                    0 => image_paint("grey", [1.0; 2]),
                    1 => GuiPaint::Solid,
                    _ => GuiPaint::Glyph {
                        uv: [0.0, 0.0, 16.0, 16.0],
                    },
                },
                corners: [(index % 2) as f32 * 4.0; 4],
                ..GuiQuad::filled([left, top, left + 16.0, top + 16.0], BLACK)
            }
        })
        .collect();
    println!("{}", renderer.description());
    let mut run = |what: &str, layers: &mut dyn FnMut() -> Vec<GuiLayer>| {
        let (mut cpu, mut gpu) = (Vec::new(), Vec::new());
        for _ in 0..200 {
            let wanted = frame(layers());
            let start = std::time::Instant::now();
            renderer.render(&wanted);
            cpu.push(start.elapsed().as_secs_f64() * 1e3);
            let parts = renderer.pass_times();
            let gui = parts.iter().find(|(name, _)| *name == "gui");
            gpu.push(gui.map_or(0.0, |(_, ms)| *ms));
        }
        let middle = |all: &mut Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        println!(
            "{what}: {:.3} ms of the processor a frame, {:.3} ms of the device for the interface",
            middle(&mut cpu),
            middle(&mut gpu)
        );
    };
    // The first frames wake the device, and are not to be read.
    run("warming up", &mut Vec::new);
    let same = screen(shapes(quads.clone()));
    run("unchanged", &mut || vec![same.clone()]);
    run("new each frame", &mut || {
        vec![screen(shapes(quads.clone()))]
    });
    run("no interface", &mut Vec::new);
}

#[test]
fn the_pointer_has_the_colours_of_its_image_on_every_kind_of_target() {
    for encodes in [true, false] {
        let Some(mut renderer) = support::renderer(64, 64, encodes) else {
            return;
        };
        let wanted = [20, 90, 200];
        let [r, g, b] = wanted;
        renderer.set_image("pointer", &Image::from_fn(8, 8, |_, _| [r, g, b, 255]));
        let mut frame = frame(Vec::new());
        frame.pointer = Some(Pointer {
            image: "pointer".into(),
            position: [20.0, 20.0],
            size: [8.0, 8.0],
        });
        let image = renderer.capture(&frame).unwrap();
        close(rgb(&image, 23, 23), wanted, 1);
    }
}

/// A viewport named `name` that looks at a cube of `color` two studs ahead, which fills
/// the middle half of it each way.
fn viewport(name: &str, block: Block, light: PlainLight) -> Viewport {
    let lighting = Lighting {
        plain: Some(light),
        ..Lighting::default()
    };
    Viewport {
        name: name.into(),
        size: [32, 32],
        frame: Rc::new(Frame {
            lighting,
            blocks: vec![block],
            ..frame(Vec::new())
        }),
    }
}

fn rgb8(r: u8, g: u8, b: u8) -> Color {
    let [r, g, b] = [r, g, b].map(|channel| f32::from(channel) / 255.0);
    Color::new(r, g, b)
}

fn cube(color: Color) -> Block {
    Block {
        transform: Transform::at([0.0, 0.0, -2.5]),
        size: [2.0, 2.0, 1.0],
        color,
        ..block(0.0)
    }
}

/// Light from all round alone, which shows every colour as it is.
fn full_light() -> PlainLight {
    PlainLight {
        ambient: Color::WHITE,
        light: Color::BLACK,
        direction: [0.0, -1.0, 0.0],
    }
}

fn shows(name: &str, edges: [f32; 4], colour: [f32; 4]) -> GuiQuad {
    GuiQuad {
        paint: GuiPaint::View(name.into()),
        ..GuiQuad::filled(edges, colour)
    }
}

fn with_views(quads: Vec<GuiQuad>, viewports: Vec<Viewport>) -> Frame {
    Frame {
        viewports,
        ..frame(vec![screen(shapes(quads))])
    }
}

fn a_turned_group_shows_its_own_turned_corners(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    // A red square turned an eighth, drawn in a group that is shown through the same
    // square with round corners.
    let turned = |paint| GuiQuad {
        rotation: 45.0,
        paint,
        ..GuiQuad::filled([16.0, 16.0, 48.0, 48.0], RED)
    };
    let mut window = turned(GuiPaint::Group(0));
    window.colour = WHITE;
    window.corners = [12.0; 4];
    let image = picture(
        renderer,
        GuiShapes {
            quads: vec![turned(GuiPaint::Solid), window],
            main: 1..2,
            groups: vec![GuiGroup {
                quads: 0..1,
                bounds: [8.0, 8.0, 56.0, 56.0],
            }],
            ..Default::default()
        },
    );
    close(rgb(&image, 32, 32), [255, 0, 0], 1);
    // Along the straight edges it reaches as far as the square does.
    close(rgb(&image, 23, 23), [255, 0, 0], 1);
    // The square's point at the top is cut round, and nothing is outside it.
    close(rgb(&image, 32, 12), [255, 255, 255], 1);
    close(rgb(&image, 18, 18), [255, 255, 255], 1);
}

fn a_gradient_runs_out_from_a_point_and_round_it(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    let shaded = |shape, turns: f32| GuiShapes {
        gradients: vec![GuiGradient {
            stops_colour: vec![(0.0, [0.0; 3]), (1.0, [1.0; 3])],
            stops_alpha: Vec::new(),
            along: [1.0 / 32.0 * turns, 0.0],
            start: -turns,
            across: ([0.0, 1.0 / 32.0 * turns], -turns),
            shape,
            tile: GuiGradientTile::Clamp,
        }],
        ..shapes(vec![GuiQuad {
            gradient: Some(0),
            ..GuiQuad::filled([0.0, 0.0, 64.0, 64.0], WHITE)
        }])
    };
    let image = picture(renderer, shaded(GuiGradientShape::Round, 1.0));
    close(rgb(&image, 32, 32), [6; 3], 6);
    // The same as far out each way.
    close(rgb(&image, 48, 32), [130; 3], 6);
    close(rgb(&image, 32, 15), [130; 3], 6);
    close(rgb(&image, 1, 1), [255; 3], 2);

    // From the right, clockwise: down is a quarter of the way round.
    let image = picture(renderer, shaded(GuiGradientShape::Sweep(1.0), 1.0));
    close(rgb(&image, 60, 33), [4; 3], 6);
    close(rgb(&image, 31, 60), [66; 3], 6);
    close(rgb(&image, 4, 31), [128; 3], 6);
    close(rgb(&image, 32, 4), [190; 3], 6);
    // Half a turn's sweep has ended there.
    let image = picture(renderer, shaded(GuiGradientShape::Sweep(0.5), 1.0));
    close(rgb(&image, 31, 60), [130; 3], 6);
    close(rgb(&image, 32, 4), [255; 3], 2);
}

fn a_viewport_shows_its_world_over_what_is_behind_it(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    let red = cube(rgb8(200, 40, 40));
    let mut glass = cube(rgb8(200, 40, 40));
    glass.transparency = 0.5;
    let frame = with_views(
        vec![
            GuiQuad::filled([0.0, 0.0, 64.0, 32.0], BLUE),
            shows("solid", [0.0, 0.0, 32.0, 32.0], WHITE),
            shows("glass", [32.0, 0.0, 64.0, 32.0], WHITE),
        ],
        vec![
            viewport("solid", red, full_light()),
            viewport("glass", glass, full_light()),
        ],
    );
    let image = renderer.capture(&frame).unwrap();
    close(rgb(&image, 16, 16), [200, 40, 40], 2);
    // Where there is no block, what is behind the viewport shows.
    close(rgb(&image, 2, 2), [0, 0, 255], 1);
    // What can be seen through lets half of it by.
    close(rgb(&image, 48, 16), [100, 20, 148], 3);
    // Drawn again with nothing changed it is the same.
    assert_eq!(renderer.capture(&frame).unwrap().rgba(), image.rgba());
}

fn a_viewport_is_lit_by_its_own_light_alone(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    let lit = |direction| PlainLight {
        ambient: Color::BLACK,
        light: Color::WHITE,
        direction,
    };
    let mut frame = with_views(
        vec![
            shows("lit", [0.0, 0.0, 32.0, 32.0], WHITE),
            shows("unlit", [32.0, 0.0, 64.0, 32.0], WHITE),
        ],
        vec![
            // Light that goes the way the camera looks falls on the face it sees.
            viewport("lit", cube(Color::WHITE), lit([0.0, 0.0, -1.0])),
            viewport("unlit", cube(Color::WHITE), lit([0.0, 0.0, 1.0])),
        ],
    );
    let image = renderer.capture(&frame).unwrap();
    close(rgb(&image, 16, 16), [255; 3], 3);
    close(rgb(&image, 48, 16), [0; 3], 2);
    // The world's own light is no part of it.
    frame.lighting.brightness = 0.0;
    frame.lighting.exposure_compensation = 3.0;
    let image = renderer.capture(&frame).unwrap();
    close(rgb(&image, 16, 16), [255; 3], 3);

    // Neon shows its own colour whatever the light.
    let mut neon = cube(rgb8(20, 160, 220));
    neon.material = Material::Neon;
    let frame = with_views(
        vec![shows("neon", [0.0, 0.0, 32.0, 32.0], WHITE)],
        vec![viewport("neon", neon, lit([0.0, 0.0, 1.0]))],
    );
    let image = renderer.capture(&frame).unwrap();
    close(rgb(&image, 16, 16), [20, 160, 220], 3);
}

fn a_viewport_takes_a_tint_and_a_clip_and_goes_when_it_is_not_asked_for(
    renderer: &mut WgpuRenderer,
) {
    renderer.resize(64, 64);
    let mut quad = shows("tinted", [0.0, 0.0, 64.0, 64.0], [1.0, 0.0, 1.0, 0.5]);
    quad.clip = [0.0, 0.0, 32.0, 64.0];
    let frame = with_views(
        vec![quad],
        vec![viewport("tinted", cube(Color::WHITE), full_light())],
    );
    let image = renderer.capture(&frame).unwrap();
    close(rgb(&image, 26, 32), [255, 128, 255], 2);
    close(rgb(&image, 40, 32), [255; 3], 1);
    let image = renderer
        .capture(&Frame {
            viewports: Vec::new(),
            ..frame
        })
        .unwrap();
    close(rgb(&image, 26, 32), [255; 3], 1);
}

fn metal_in_a_viewport_mirrors_its_sky_and_no_other(renderer: &mut WgpuRenderer) {
    renderer.resize(64, 64);
    let green: Rc<str> = "viewport sky".into();
    renderer.set_image(&green, &Image::from_fn(4, 4, |_, _| [0, 255, 0, 255]));
    let sky = Sky {
        front: Some(Rc::clone(&green)),
        back: Some(Rc::clone(&green)),
        left: Some(Rc::clone(&green)),
        right: Some(Rc::clone(&green)),
        up: Some(Rc::clone(&green)),
        down: Some(green),
        sun: None,
        moon: None,
        sun_angular_size: 0.0,
        moon_angular_size: 0.0,
        star_count: 0,
        celestial_bodies_shown: false,
        turn: Transform::IDENTITY.rotation,
    };
    let mut mirror = cube(Color::WHITE);
    mirror.reflectance = 1.0;
    let plain = viewport("without", mirror.clone(), full_light());
    let mut mirrors = viewport("with", mirror, full_light());
    let mut inside = (*mirrors.frame).clone();
    inside.lighting.sky = Some(sky);
    mirrors.frame = Rc::new(inside);
    let frame = with_views(
        vec![
            shows("with", [0.0, 0.0, 32.0, 32.0], WHITE),
            shows("without", [32.0, 0.0, 64.0, 32.0], WHITE),
        ],
        vec![mirrors, plain],
    );
    let image = renderer.capture(&frame).unwrap();
    let [red, bright, blue] = rgb(&image, 16, 16);
    assert!(
        bright > 150 && red < 60 && blue < 60,
        "{red} {bright} {blue}"
    );
    // The sky is mirrored and is no backdrop.
    close(rgb(&image, 2, 2), [255; 3], 1);
    let [red, bright, blue] = rgb(&image, 48, 16);
    assert!(red.abs_diff(bright) < 4 && blue.abs_diff(bright) < 4);
}

fn a_shadow_is_as_dark_in_all_as_what_casts_it(renderer: &mut WgpuRenderer) {
    let cast = |renderer: &mut WgpuRenderer, blur: f32, cast: GuiCast, corners: [f32; 4]| {
        let mut quad = GuiQuad::filled([20.0, 20.0, 44.0, 44.0], BLACK);
        quad.paint = GuiPaint::Shadow(GuiShadow { blur, cast });
        quad.corners = corners;
        picture(renderer, shapes(vec![quad]))
    };
    let at = |image: &Image, x: u32, y: u32| ink_at(image, x, y);
    let soft = cast(renderer, 3.0, GuiCast::Whole, [0.0; 4]);
    assert!((ink(&soft) - 576.0).abs() < 12.0, "{}", ink(&soft));
    assert!(at(&soft, 32, 32) > 0.97);
    let edge = (at(&soft, 19, 32) + at(&soft, 20, 32)) / 2.0;
    assert!((edge - 0.5).abs() < 0.03, "{edge}");
    assert!(at(&soft, 12, 32) < 0.03);
    // With no blur it is the shape itself.
    let crisp = cast(renderer, 0.0, GuiCast::Whole, [12.0; 4]);
    let round = std::f32::consts::PI * 144.0;
    assert!((ink(&crisp) - round).abs() < 10.0, "{}", ink(&crisp));
    let shape = GuiShape {
        offset: [0.0; 2],
        half: [12.0; 2],
        corners: [0.0; 4],
    };
    let outside = cast(renderer, 3.0, GuiCast::Outside(shape), [0.0; 4]);
    assert_eq!(at(&outside, 21, 32), 0.0);
    assert!(at(&outside, 19, 32) > 0.35);
    // The shade in it is darkest at its edges, and goes with what casts it.
    let into = cast(
        renderer,
        3.0,
        GuiCast::Into(GuiShape {
            offset: [6.0, 0.0],
            ..shape
        }),
        [0.0; 4],
    );
    assert_eq!(at(&into, 18, 32), 0.0);
    assert!(at(&into, 20, 32) > 0.9 && at(&into, 42, 32) < 0.1);
    assert!((at(&into, 34, 20) - 0.43).abs() < 0.06);
}

/// How black one pixel of the white picture is.
fn ink_at(image: &Image, x: u32, y: u32) -> f32 {
    1.0 - f32::from(rgb(image, x, y)[0]) / 255.0
}
