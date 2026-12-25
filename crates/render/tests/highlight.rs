//! Highlights drawn on a device and read back pixel by pixel. Skipped where there is no
//! graphics adapter.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod support;

use placewright_render::{
    Block, Camera, Color, Frame, Highlight, Image, Lighting, Material, Renderer, Shape, Transform,
    WgpuRenderer,
};
use support::{close, near, renderer, rgb};

/// Tall enough for an outline of three pixels.
const SIZE: [u32; 2] = [900, 900];
const WHITE: [u8; 3] = [255; 3];
const RED: Color = Color::new(1.0, 0.0, 0.0);
const GREEN: Color = Color::new(0.0, 1.0, 0.0);

/// A box one stud deep whose near face stands `away` before the camera. A stud there is
/// 450 pixels over `away`.
fn block(at: [f32; 2], away: f32, size: [f32; 2]) -> Block {
    Block {
        transform: Transform {
            position: [at[0], at[1], -away - 0.5],
            ..Transform::IDENTITY
        },
        size: [size[0], size[1], 1.0],
        shape: Shape::Block,
        bevel: 0.0,
        color: Color::new(0.4, 0.4, 0.4),
        transparency: 0.0,
        cast_shadow: false,
        faded_here: false,
        material: Material::SmoothPlastic,
        reflectance: 0.0,
        finish: Default::default(),
        surfaces: Vec::new(),
        model: None,
    }
}

fn mark(blocks: &[usize]) -> Highlight {
    Highlight {
        fill: RED,
        fill_transparency: 0.0,
        outline: Color::WHITE,
        outline_transparency: 0.0,
        on_top: true,
        inside: None,
        blocks: blocks.to_vec(),
    }
}

fn draw(renderer: &mut WgpuRenderer, blocks: &[Block], highlights: &[Highlight]) -> Image {
    let frame = Frame {
        clear: Color::new(0.0, 0.0, 0.0),
        camera: Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
            ..Camera::default()
        },
        lighting: Lighting::default(),
        blocks: blocks.to_vec(),
        highlights: highlights.to_vec(),
        terrain: None,
        time: 0.0,
        vignette: None,
        gui: Vec::new(),
        viewports: Vec::new(),
        pointer: None,
        effects: None,
        adorns: Vec::new(),
        post: Default::default(),
    };
    renderer.capture(&frame).unwrap()
}

/// How many pixels of a row are this colour, or near it.
fn count(image: &Image, y: u32, wanted: [u8; 3]) -> usize {
    let near = |x: &u32| near(rgb(image, *x, y), wanted, 12);
    (0..SIZE[0]).filter(near).count()
}

#[test]
fn highlights_are_drawn_as_they_are_asked_for() {
    for encodes in [true, false] {
        let Some(mut renderer) = renderer(SIZE[0], SIZE[1], encodes) else {
            return;
        };
        a_fill_is_laid_as_srgb_numbers_and_an_outline_outside_it(&mut renderer);
        several_parts_are_outlined_as_one(&mut renderer);
        one_behind_a_wall_shows_only_if_it_is_on_top(&mut renderer);
        the_nearer_one_is_drawn_over_the_farther(&mut renderer);
        what_is_clear_leaves_the_picture_alone(&mut renderer);
    }
}

fn a_fill_is_laid_as_srgb_numbers_and_an_outline_outside_it(renderer: &mut WgpuRenderer) {
    // 225 pixels wide and high, in the middle: 337.5 to 562.5.
    let blocks = [block([0.0; 2], 4.0, [2.0; 2])];
    let bare = draw(renderer, &blocks, &[]);
    let image = draw(renderer, &blocks, &[mark(&[0])]);
    assert_eq!(rgb(&image, 450, 450), [255, 0, 0]);
    assert_eq!(rgb(&image, 341, 450), [255, 0, 0]);
    assert_eq!(rgb(&image, 336, 450), WHITE);
    assert_eq!(rgb(&image, 563, 450), WHITE);
    assert_eq!(rgb(&image, 450, 336), WHITE);
    // Beyond it the picture is as it was.
    for at in [[331, 450], [569, 450], [450, 331], [450, 569], [0, 0]] {
        assert_eq!(rgb(&image, at[0], at[1]), rgb(&bare, at[0], at[1]));
    }

    let half = Highlight {
        fill_transparency: 0.5,
        outline: GREEN,
        outline_transparency: 0.5,
        ..mark(&[0])
    };
    let image = draw(renderer, &blocks, &[half]);
    let mix = |under: [u8; 3], over: [u16; 3]| {
        [0, 1, 2].map(|i| ((u16::from(under[i]) + over[i]) / 2) as u8)
    };
    close(
        rgb(&image, 450, 450),
        mix(rgb(&bare, 450, 450), [255, 0, 0]),
        3,
    );
    close(
        rgb(&image, 336, 450),
        mix(rgb(&bare, 336, 450), [0, 255, 0]),
        3,
    );
}

fn several_parts_are_outlined_as_one(renderer: &mut WgpuRenderer) {
    // Two that touch, the second farther back, and a third apart from them.
    let blocks = [
        block([-1.0, 0.0], 4.0, [2.0; 2]),
        block([1.0, 0.0], 4.4, [2.4, 2.0]),
        block([3.0, 0.0], 4.0, [0.5, 2.0]),
    ];
    let image = draw(renderer, &blocks, &[mark(&[0, 1, 2])]);
    // Four edges are crossed, and none where the first two meet.
    let lines = count(&image, 450, WHITE);
    assert!((8..=16).contains(&lines), "{lines}");
    let apart = draw(renderer, &blocks, &[mark(&[0]), mark(&[1]), mark(&[2])]);
    assert!(count(&apart, 450, WHITE) > lines + 1);
}

fn one_behind_a_wall_shows_only_if_it_is_on_top(renderer: &mut WgpuRenderer) {
    // The wall hides what is left of the middle.
    let blocks = [
        block([0.0; 2], 4.0, [2.0; 2]),
        block([-2.0, 0.0], 2.0, [4.0, 4.0]),
    ];
    let bare = draw(renderer, &blocks, &[]);
    let on_top = draw(renderer, &blocks, &[mark(&[0])]);
    assert_eq!(rgb(&on_top, 400, 450), [255, 0, 0]);
    assert_eq!(rgb(&on_top, 336, 450), WHITE);
    let occluded = Highlight {
        on_top: false,
        ..mark(&[0])
    };
    let image = draw(renderer, &blocks, &[occluded]);
    assert_eq!(rgb(&image, 500, 450), [255, 0, 0]);
    assert_eq!(rgb(&image, 400, 450), rgb(&bare, 400, 450));
    assert_eq!(rgb(&image, 336, 450), rgb(&bare, 336, 450));
    // What shows is outlined all round, along the wall's edge too.
    assert_eq!(rgb(&image, 448, 450), WHITE);
}

fn the_nearer_one_is_drawn_over_the_farther(renderer: &mut WgpuRenderer) {
    let blocks = [
        block([0.0; 2], 6.0, [6.0; 2]),
        block([0.0; 2], 4.0, [2.0; 2]),
    ];
    let farther = Highlight {
        fill: Color::new(0.0, 0.0, 1.0),
        ..mark(&[0])
    };
    let nearer = Highlight {
        outline: GREEN,
        ..mark(&[1])
    };
    for on_top in [true, false] {
        let of = |highlight: &Highlight| Highlight {
            on_top,
            ..highlight.clone()
        };
        let image = draw(renderer, &blocks, &[of(&farther), of(&nearer)]);
        assert_eq!(rgb(&image, 450, 450), [255, 0, 0]);
        assert_eq!(rgb(&image, 336, 450), [0, 255, 0]);
        assert_eq!(rgb(&image, 300, 450), [0, 0, 255]);
    }
    // One on top shows through one that is not, though that is nearer.
    let below = Highlight {
        on_top: false,
        ..nearer
    };
    let image = draw(renderer, &blocks, &[farther, below]);
    assert_eq!(rgb(&image, 450, 450), [0, 0, 255]);
}

fn what_is_clear_leaves_the_picture_alone(renderer: &mut WgpuRenderer) {
    let blocks = [block([0.0; 2], 4.0, [2.0; 2])];
    let bare = draw(renderer, &blocks, &[]);
    let clear = Highlight {
        fill_transparency: 1.0,
        outline_transparency: 1.0,
        ..mark(&[0])
    };
    // Nor does one that marks nothing, or a block the frame does not have.
    let image = draw(renderer, &blocks, &[clear, mark(&[]), mark(&[7])]);
    assert!(image.rgba() == bare.rgba());
    let line = Highlight {
        fill_transparency: 1.0,
        ..mark(&[0])
    };
    let image = draw(renderer, &blocks, &[line]);
    assert_eq!(rgb(&image, 450, 450), rgb(&bare, 450, 450));
    assert_eq!(rgb(&image, 336, 450), WHITE);
}
