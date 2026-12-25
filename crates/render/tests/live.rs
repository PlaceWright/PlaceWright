//! Images that change as the game runs, drawn on a device and read back pixel by pixel.
//! Skipped where there is no graphics adapter.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

// It has what the other tests use too.
#[allow(dead_code)]
mod support;

use std::rc::Rc;

use placewright_render::{
    Block, Camera, Color, Face, Fidelity, Fit, Frame, GuiLayer, GuiPaint, GuiPlace, GuiQuad,
    GuiShapes, Image, Lighting, LiveImage, MapKind, Material, Model, ModelMesh, Placing, Renderer,
    Shade, Shape, Surface, Tiling, Transform, WgpuRenderer,
};
use support::{renderer, rgb};

const SIZE: u32 = 200;

/// An image named "drawn" on the near side of a plain block on the left, of a mesh in the
/// middle, and in the interface on the right.
fn frame() -> Frame {
    let block = |x: f32, mesh: Option<&str>| Block {
        transform: Transform::at([x, 0.0, -5.0]),
        size: [2.0; 3],
        shape: Shape::Block,
        bevel: 0.0,
        color: Color::WHITE,
        transparency: 0.0,
        cast_shadow: false,
        faded_here: false,
        material: Material::SmoothPlastic,
        reflectance: 0.0,
        finish: Default::default(),
        surfaces: vec![Surface {
            face: Face::Back,
            image: "drawn".into(),
            tiling: Tiling::Stretch,
            tint: Color::WHITE,
            transparency: 0.0,
            placing: Placing::default(),
            order: 1,
            maps: None,
            pixelated: false,
        }],
        model: mesh.map(|mesh| {
            Box::new(Model {
                mesh: mesh.into(),
                fit: Fit::Fill,
                pose: Vec::new(),
                face: Vec::new(),
                double_sided: false,
                skin: None,
                shade: Shade::Times,
                fidelity: Fidelity::Automatic,
            })
        }),
    };
    let quad = GuiQuad {
        paint: GuiPaint::Image {
            name: "drawn".into(),
            uv: [0.0, 0.0, 1.0, 1.0],
            tile: [1.0; 2],
            pixelated: false,
        },
        ..GuiQuad::filled([140.0, 80.0, 180.0, 120.0], [1.0; 4])
    };
    Frame {
        clear: Color::new(0.0, 0.0, 0.0),
        camera: Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
            ..Camera::default()
        },
        lighting: Lighting::default(),
        blocks: vec![block(-3.0, None), block(0.0, Some("box"))],
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        effects: None,
        adorns: Vec::new(),
        post: Default::default(),
        gui: vec![GuiLayer {
            place: GuiPlace::Screen { offset: [0.0; 2] },
            shapes: Rc::new(GuiShapes {
                main: 0..1,
                quads: vec![quad],
                ..Default::default()
            }),
        }],
        viewports: Vec::new(),
        pointer: None,
    }
}

/// An image a script draws on, and how it is held for a mesh and for all else.
struct Drawn {
    rgba: Vec<u8>,
    lives: [LiveImage; 2],
}

impl Drawn {
    fn new(side: u32) -> Drawn {
        Drawn {
            rgba: vec![0; (side * side * 4) as usize],
            lives: [None, Some(MapKind::Over)].map(|kind| LiveImage::new(kind, [side; 2])),
        }
    }

    /// Fills a rectangle and gives what changed. Returns how many bytes that is.
    fn fill(
        &mut self,
        renderer: &mut WgpuRenderer,
        at: [u32; 2],
        size: [u32; 2],
        color: [u8; 4],
    ) -> usize {
        let wide = self.lives[0].size()[0];
        for y in at[1]..at[1] + size[1] {
            for x in at[0]..at[0] + size[0] {
                let n = (y * wide + x) as usize * 4;
                self.rgba[n..n + 4].copy_from_slice(&color);
            }
        }
        let mut written = 0;
        for live in &mut self.lives {
            let patches = live.patch(&self.rgba, at, size);
            written += patches.iter().map(|patch| patch.bytes()).sum::<usize>();
            renderer.patch_image("drawn", live, &patches);
        }
        written
    }
}

/// The colour, as a letter, a quarter in from the top left and from the bottom right of
/// each of the three places the image is.
fn seen(renderer: &mut WgpuRenderer) -> [String; 3] {
    let image: Image = renderer.capture(&frame()).unwrap();
    let sign = |x, y| {
        let [r, g, b] = rgb(&image, x, y).map(u32::from);
        match r.max(g).max(b) {
            most if most < 40 => '.',
            _ if r > 2 * g && r > 2 * b => 'r',
            _ if g > 2 * r && g > 2 * b => 'g',
            _ => 'w',
        }
    };
    // The near sides are four studs away, where a stud is 25 pixels: 50 pixels wide.
    [25, 100, 160].map(|middle| {
        [sign(middle - 10, 90), sign(middle + 10, 110)]
            .iter()
            .collect()
    })
}

#[test]
fn an_image_that_changes_is_shown_as_it_is_wherever_it_is() {
    let Some(mut renderer) = renderer(SIZE, SIZE, true) else {
        return;
    };
    let solid = placewright_mesh::Solid::block().into_mesh();
    renderer.set_mesh("box", Some(ModelMesh::new(solid)));
    let mut drawn = Drawn::new(64);
    let (red, green) = ([255, 0, 0, 255], [0, 255, 0, 255]);
    drawn.fill(&mut renderer, [0, 0], [64, 64], red);
    assert_eq!(seen(&mut renderer), ["rr"; 3]);
    drawn.fill(&mut renderer, [32, 32], [32, 32], green);
    assert_eq!(seen(&mut renderer), ["rg"; 3]);
    drawn.fill(&mut renderer, [0, 0], [32, 32], green);
    assert_eq!(seen(&mut renderer), ["gg"; 3]);
    // Let go of, it is drawn nowhere: the parts are bare.
    renderer.forget("drawn");
    let bare = seen(&mut renderer);
    assert_eq!(bare[2], "..");
    assert!(bare.iter().all(|seen| !seen.contains('g')), "{bare:?}");
    // One of the same name given anew is another image.
    let mut again = Drawn::new(16);
    again.fill(&mut renderer, [0, 0], [16, 16], red);
    assert_eq!(seen(&mut renderer), ["rr"; 3]);
}

/// Not a check: prints what a small change to a large image costs in each frame, and what
/// changing all of it does. Run it with `cargo test -p placewright-render --release
/// --test live -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn what_a_change_of_a_large_image_costs() {
    let Some(mut renderer) = renderer(SIZE, SIZE, true) else {
        return;
    };
    let solid = placewright_mesh::Solid::block().into_mesh();
    renderer.set_mesh("box", Some(ModelMesh::new(solid)));
    let mut drawn = Drawn::new(1024);
    drawn.fill(&mut renderer, [0, 0], [1024, 1024], [255; 4]);
    let wanted = frame();
    let mut run = |what: &str, side: u32| {
        let (mut give, mut whole, mut bytes) = (Vec::new(), Vec::new(), 0);
        for n in 0..100 {
            let started = std::time::Instant::now();
            if side > 0 {
                let at = [n * 9 % (1025 - side), n * 5 % (1025 - side)];
                bytes = drawn.fill(&mut renderer, at, [side; 2], [n as u8, 0, 0, 255]);
            }
            give.push(started.elapsed().as_secs_f64() * 1e3);
            renderer.render(&wanted);
            whole.push(started.elapsed().as_secs_f64() * 1e3);
        }
        let middle = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        println!(
            "{what}: {:.3} ms to give, {:.3} ms with the frame, {bytes} bytes",
            middle(give),
            middle(whole)
        );
    };
    run("no change", 0);
    run("16 by 16", 16);
    run("128 by 128", 128);
    run("all 1024 by 1024", 1024);
}
