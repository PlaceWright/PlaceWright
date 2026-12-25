//! Terrain drawn on a device with the images and maps of a material variant, and read
//! back pixel by pixel. Skipped where there is no graphics adapter.

use std::rc::Rc;

use crate::support::{renderer, rgb};
use placewright_render::{
    Camera, Color, Frame, Image, Lighting, Renderer, Sky, Terrain, TerrainChunk, TerrainImage,
    TerrainMaterial, TerrainMesh, TerrainTiling, TerrainTriangles, Transform, Water, WgpuRenderer,
};

const SIZE: u32 = 200;

/// A wall of the first slot a place sets itself, facing the camera five studs away and
/// filling the picture: 20 pixels to a stud.
fn wall() -> Rc<TerrainMesh> {
    let mut mesh = TerrainMesh::new();
    let solid = TerrainTriangles {
        positions: [[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]]
            .map(|[x, y]| [x, y, -5.0])
            .to_vec(),
        normals: vec![[0.0, 0.0, 1.0]; 4],
        ups: Vec::new(),
        materials: vec![21; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
        triangle_materials: vec![21; 2],
    };
    mesh.set(
        [0; 3],
        TerrainChunk {
            solid,
            ..TerrainChunk::default()
        },
    );
    Rc::new(mesh)
}

/// A place's own slot of concrete, white, with this image on every face.
fn frame(mesh: &Rc<TerrainMesh>, image: TerrainImage, lighting: Lighting) -> Frame {
    let mut materials = vec![TerrainMaterial::colour_alone(Color::WHITE, 2); 21];
    let mut slot = TerrainMaterial::colour_alone(Color::new(0.5, 0.5, 0.5), 2);
    slot.side = Some(image);
    materials.push(slot);
    Frame {
        clear: Color::new(0.0, 0.0, 0.0),
        camera: Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
            ..Camera::default()
        },
        lighting,
        blocks: Vec::new(),
        highlights: Vec::new(),
        terrain: Some(Terrain {
            mesh: Rc::clone(mesh),
            materials,
            water: Water::default(),
            grass: None,
        }),
        time: 0.0,
        vignette: None,
        gui: Vec::new(),
        viewports: Vec::new(),
        pointer: None,
        effects: None,
        adorns: Vec::new(),
        post: Default::default(),
    }
}

/// Draws a frame once every image named has been handed over and every pipeline made.
fn draw(renderer: &mut WgpuRenderer, frame: &Frame, images: &[(&str, &Image)]) -> Image {
    renderer.capture(frame).unwrap();
    for (name, image) in images {
        renderer.set_image(name, image);
    }
    renderer.capture(frame).unwrap()
}

fn plain(color: [u8; 3]) -> Image {
    Image::from_fn(8, 8, |_, _| [color[0], color[1], color[2], 255])
}

fn blank() -> TerrainImage {
    TerrainImage {
        name: None,
        tiling: TerrainTiling::Regular,
        ..TerrainImage::new("", 4.0)
    }
}

fn mean(image: &Image, from: [u32; 2], to: [u32; 2]) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for y in from[1]..to[1] {
        for x in from[0]..to[0] {
            let at = rgb(image, x, y);
            for c in 0..3 {
                sum[c] += f32::from(at[c]);
            }
        }
    }
    let count = ((to[0] - from[0]) * (to[1] - from[1])) as f32;
    sum.map(|n| n / count)
}

/// No light at all but what things give off.
fn dark() -> Lighting {
    Lighting {
        brightness: 0.0,
        ambient: Color::new(0.0, 0.0, 0.0),
        outdoor_ambient: Color::new(0.0, 0.0, 0.0),
        environment_diffuse_scale: 0.0,
        environment_specular_scale: 0.0,
        ..Lighting::default()
    }
}

/// The sun behind the camera, to one side: `right` is where it stands.
fn sun_from(right: f32) -> Lighting {
    Lighting {
        sun_direction: [0.7 * right, 0.5, 0.51],
        moon_direction: [-0.7 * right, -0.5, -0.51],
        ..Lighting::default()
    }
}

/// All that one renderer can check: making one compiles every shader there is.
#[test]
fn a_variants_images_and_maps_are_drawn_on_the_ground() {
    let Some(mut renderer) = renderer(SIZE, SIZE, true) else {
        return;
    };
    a_variants_glow_map_lights_the_ground_in_the_dark_in_its_own_light(&mut renderer);
    a_variants_normal_map_leans_the_ground_towards_the_light_or_away(&mut renderer);
    a_variants_metalness_map_makes_the_ground_mirror_in_its_own_colour(&mut renderer);
    an_organic_variants_copies_do_not_show_and_a_regular_ones_do(&mut renderer);
}

fn a_variants_glow_map_lights_the_ground_in_the_dark_in_its_own_light(renderer: &mut WgpuRenderer) {
    let mesh = wall();
    // Its left half glows, a tile to 40 studs, whose first quarter the wall's right is.
    let mask = Image::from_fn(8, 8, |x, _| {
        let n = if x < 4 { 255 } else { 0 };
        [n, n, n, 255]
    });
    let glowing = TerrainImage {
        glow: Some("mask".into()),
        light: [0.0, 3.0, 0.0],
        studs: 40.0,
        ..blank()
    };
    let picture = draw(renderer, &frame(&mesh, glowing, dark()), &[("mask", &mask)]);
    let right = mean(&picture, [120, 80], [180, 120]);
    let left = mean(&picture, [20, 80], [80, 120]);
    assert!(right[1] > 60.0 && right[1] > 4.0 * right[0], "{right:?}");
    assert!(left[1] < right[1] / 4.0, "{left:?} {right:?}");
}

fn a_variants_normal_map_leans_the_ground_towards_the_light_or_away(renderer: &mut WgpuRenderer) {
    let mesh = wall();
    // Every pixel leans to the image's right, which is the wall's.
    let leaning = TerrainImage {
        normal: Some("lean".into()),
        ..blank()
    };
    let lean = plain([210, 128, 220]);
    let mut lit = |right: f32| {
        let frame = frame(&mesh, leaning.clone(), sun_from(right));
        mean(
            &draw(renderer, &frame, &[("lean", &lean)]),
            [80, 80],
            [120, 120],
        )[1]
    };
    let (towards, away) = (lit(1.0), lit(-1.0));
    assert!(towards > away + 25.0, "{towards} {away}");
}

fn a_variants_metalness_map_makes_the_ground_mirror_in_its_own_colour(renderer: &mut WgpuRenderer) {
    let mesh = wall();
    let images = [
        ("red", &plain([255, 40, 40])),
        ("smooth", &plain([20, 20, 20])),
        ("white", &plain([255; 3])),
        ("sky", &plain([200; 3])),
    ];
    let side = Some(Rc::from("sky"));
    let sky = Sky {
        back: side.clone(),
        down: side.clone(),
        front: side.clone(),
        left: side.clone(),
        right: side.clone(),
        up: side,
        sun: None,
        moon: None,
        sun_angular_size: 21.0,
        moon_angular_size: 11.0,
        star_count: 0,
        celestial_bodies_shown: false,
        turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };
    let mut lit = |metal: bool, mirrored: f32| {
        let image = TerrainImage {
            tiling: TerrainTiling::Regular,
            roughness: Some("smooth".into()),
            metalness: metal.then(|| "white".into()),
            ..TerrainImage::new("red", 4.0)
        };
        let lighting = Lighting {
            environment_diffuse_scale: 1.0,
            environment_specular_scale: mirrored,
            sky: Some(sky.clone()),
            ..sun_from(1.0)
        };
        let frame = frame(&mesh, image, lighting);
        mean(&draw(renderer, &frame, &images), [80, 80], [120, 120])
    };
    let (plain, metal) = (lit(false, 1.0), lit(true, 1.0));
    // Metal takes no light but what it mirrors, and that in red.
    assert!((plain[0] - metal[0]).abs() > 15.0, "{plain:?} {metal:?}");
    assert!(metal[0] > 1.5 * metal[2], "{metal:?}");
    // With nothing to mirror it is not metal.
    let (plain, metal) = (lit(false, 0.0), lit(true, 0.0));
    for c in 0..3 {
        assert!((plain[c] - metal[c]).abs() < 2.0, "{plain:?} {metal:?}");
    }
}

/// Apart from the others, for it needs renderers that have drawn nothing yet.
#[test]
fn an_image_shows_on_the_ground_whichever_of_the_two_comes_first() {
    let mesh = wall();
    // Colour, and roughness, of other sizes than the ground keeps: one larger with a mark
    // a few pixels wide, one smaller.
    let marked = Image::from_fn(1200, 700, |x, _| {
        let n = if x % 300 < 150 { 40 } else { 200 };
        [n, 90, 30, 255]
    });
    let images = [("marked", &marked), ("rough", &plain([90; 3]))];
    let image = TerrainImage {
        roughness: Some("rough".into()),
        tiling: TerrainTiling::Regular,
        ..TerrainImage::new("marked", 8.0)
    };
    let frame = frame(&mesh, image, sun_from(0.4));
    let Some(mut ground_first) = renderer(SIZE, SIZE, true) else {
        return;
    };
    let after = draw(&mut ground_first, &frame, &images);
    let Some(mut images_first) = renderer(SIZE, SIZE, true) else {
        return;
    };
    for (name, image) in images {
        images_first.set_image(name, image);
    }
    let before = images_first.capture(&frame).unwrap();
    assert!(before == after);
    // A tile of 160 pixels holds four of each stripe.
    let reds: Vec<u8> = (0..SIZE).map(|x| rgb(&after, x, 100)[0]).collect();
    let (low, high) = (reds.iter().min().unwrap(), reds.iter().max().unwrap());
    assert!(high - low > 60, "{reds:?}");
}

fn an_organic_variants_copies_do_not_show_and_a_regular_ones_do(renderer: &mut WgpuRenderer) {
    let mesh = wall();
    // One dark quarter in each tile of two studs, 40 pixels.
    let spot = Image::from_fn(32, 32, |x, y| {
        let n = if x < 16 && y < 16 { 30 } else { 220 };
        [n, n, n, 255]
    });
    // How far the picture differs from itself moved along by one tile.
    let mut repeats = |tiling: TerrainTiling| {
        let image = TerrainImage {
            tiling,
            ..TerrainImage::new("spot", 2.0)
        };
        let picture = draw(
            renderer,
            &frame(&mesh, image, sun_from(0.2)),
            &[("spot", &spot)],
        );
        let mut sum = 0.0;
        for y in 40..160 {
            for x in 40..120 {
                let (a, b) = (rgb(&picture, x, y)[1], rgb(&picture, x + 40, y)[1]);
                sum += (f32::from(a) - f32::from(b)).abs();
            }
        }
        sum / (120.0 * 80.0)
    };
    let regular = repeats(TerrainTiling::Regular);
    let organic = repeats(TerrainTiling::Organic);
    assert!(regular < 6.0, "{regular}");
    assert!(organic > regular + 10.0, "{organic} {regular}");
}
