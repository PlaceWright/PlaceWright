//! Custom meshes and adornments drawn on a device and read back pixel by pixel. Skipped
//! where there is no graphics adapter.

use std::sync::Arc;

use crate::support::{close, near, renderer, rgb};
use placewright_mesh::{Bone, FacePose, Frame as Rest, Mesh, Vertex};
use placewright_render::{
    Adorn, AdornCorner, AdornDepth, AlphaMode, Block, Blocks, Camera, Color, Detail, Face,
    Fidelity, Fit, Frame, Image, Lay, Lighting, MapKind, Maps, Material, Model, ModelMap,
    ModelMesh, Placing, Renderer, Shade, Shape, Skin, Surface, Texture, Tiling, Transform,
    WgpuRenderer,
};

const SIZE: u32 = 400;
const RED: Color = Color::new(1.0, 0.0, 0.0);
const GREEN: Color = Color::new(0.0, 1.0, 0.0);

/// A mesh in a box this large, its middle five studs before the camera. A stud there is
/// 40 pixels.
fn block(mesh: &str, size: [f32; 3]) -> Block {
    Block {
        transform: Transform {
            position: [0.0, 0.0, -5.0],
            ..Transform::IDENTITY
        },
        size,
        shape: Shape::Block,
        bevel: 0.0,
        color: Color::new(0.5, 0.5, 0.5),
        transparency: 0.0,
        cast_shadow: true,
        faded_here: false,
        material: Material::SmoothPlastic,
        reflectance: 0.0,
        finish: Default::default(),
        surfaces: Vec::new(),
        model: Some(Box::new(Model {
            mesh: mesh.into(),
            fit: Fit::Fill,
            pose: Vec::new(),
            limbs: Vec::new(),
            face: Vec::new(),
            double_sided: false,
            skin: None,
            shade: Shade::Times,
            fidelity: Fidelity::Automatic,
        })),
    }
}

fn frame(blocks: Vec<Block>, adorns: Vec<Adorn>) -> Frame {
    Frame {
        clear: Color::new(0.0, 0.0, 0.0),
        camera: Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
            ..Camera::default()
        },
        lighting: Lighting::default(),
        blocks: blocks.into(),
        highlights: Vec::new(),
        terrain: None,
        time: 0.0,
        vignette: None,
        gui: Vec::new(),
        viewports: Vec::new(),
        pointer: None,
        effects: None,
        adorns,
        post: Default::default(),
    }
}

/// A flat upright strip two studs wide and four high, facing the camera, in eight rows,
/// its upper half held by a second bone.
fn strip() -> Mesh {
    let mut mesh = Mesh::default();
    let rest = |y: f32| Rest {
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        position: [0.0, y, 0.0],
    };
    let bone = |name: &str, parent, y| Bone {
        name: name.into(),
        parent,
        rest: rest(y),
    };
    mesh.bones = vec![bone("Low", None, -2.0), bone("High", Some(0), 0.0)];
    for row in 0..=8u32 {
        let y = row as f32 / 2.0 - 2.0;
        let share = (y + 0.5).clamp(0.0, 1.0);
        for x in [-1.0, 1.0] {
            mesh.vertices.push(Vertex {
                position: [x, y, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [(x + 1.0) / 2.0, 0.5 - y / 4.0],
                color: [255; 4],
            });
            mesh.weights
                .push([(0, 1.0 - share), (1, share), (0, 0.0), (0, 0.0)]);
        }
        if row > 0 {
            let n = row * 2;
            mesh.triangles
                .extend([[n - 2, n - 1, n + 1], [n - 2, n + 1, n]]);
        }
    }
    mesh
}

fn on_processor() -> Option<WgpuRenderer> {
    let attached = crate::support::graphics()?
        .off_screen(SIZE, SIZE, true)
        .bent_on_processor();
    Some(WgpuRenderer::attached(attached))
}

fn draw(renderer: &mut WgpuRenderer, frame: &Frame) -> Image {
    renderer.capture(frame).unwrap()
}

/// How many pixels of two pictures differ.
fn differs(a: &Image, b: &Image) -> usize {
    let all = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y)));
    all.filter(|(x, y)| !near(rgb(a, *x, *y), rgb(b, *x, *y), 4))
        .count()
}

/// All that is checked, with one renderer that bends meshes on the device and one that
/// bends them on the processor: making one compiles every shader there is.
#[test]
fn models_are_drawn_as_they_are_asked_for() {
    let (Some(mut device), Some(mut processor)) = (renderer(SIZE, SIZE, true), on_processor())
    else {
        return;
    };
    a_mesh_bends_alike_on_the_device_and_on_the_processor(&mut device, &mut processor);
    a_face_moves_alike_on_the_device_and_on_the_processor(&mut device, &mut processor);
    a_decal_lies_on_the_side_of_a_mesh_its_face_names(&mut device);
    a_mesh_painted_by_its_vertices_shows_them_or_the_parts_colour(&mut device);
    a_mesh_far_away_is_drawn_at_a_lesser_level_of_detail(&mut device);
    adornments_are_hidden_or_not_as_they_ask(&mut device);
    a_parallel_camera_draws_what_is_far_as_large_as_what_is_near(&mut device);
    a_pixelated_image_keeps_its_pixels_and_a_glowing_one_gives_light(&mut device);
    what_is_hidden_from_this_player_alone_still_casts_its_shadow(&mut device);
    what_stands_in_the_open_is_lit_as_the_open_down_to_its_foot(&mut device);
    an_image_in_blocks_is_drawn_as_its_pixels_are(&mut device);
    what_is_kept_from_the_last_frame_is_drawn_as_if_laid_out_anew(&mut device);
    shadows_kept_while_some_move_are_as_if_all_were_drawn_anew(&mut device, &mut processor);
    a_shadow_that_waits_is_late_and_then_right(&mut device, &mut processor);
}

/// A mesh moves before a wall and stops, where each shadow map may wait three frames.
fn a_shadow_that_waits_is_late_and_then_right(late: &mut WgpuRenderer, prompt: &mut WgpuRenderer) {
    late.set_detail(Detail {
        shadow_waits: [3; 3],
        ..Detail::FULL
    });
    let shown = |turn: usize| {
        let mut wall = block("", [40.0, 40.0, 1.0]);
        wall.model = None;
        wall.transform.position = [0.0, 0.0, -9.0];
        let mut one = block("kept box", [0.8; 3]);
        one.transform.position = [turn.min(10) as f32 * 0.1, 0.0, -6.0];
        let mut frame = frame(vec![wall, one], Vec::new());
        frame.lighting.global_shadows = true;
        frame.lighting.sun_direction = [-0.41, 0.41, 0.82];
        frame
    };
    let mut lates = 0;
    for turn in 0..14 {
        let (was, now) = (draw(late, &shown(turn)), draw(prompt, &shown(turn)));
        lates += usize::from(differs(&was, &now) > 0);
        assert!(turn < 13 || was == now, "at turn {turn}");
    }
    assert!((5..=10).contains(&lates), "{lates} pictures had it late");
    late.set_detail(Detail::FULL);
}

/// Some meshes before a wall, of which one always moves, so that what stands still gets a
/// shadow map of its own. Then others begin to move, stop, come and go, each of which shows at
/// once.
fn shadows_kept_while_some_move_are_as_if_all_were_drawn_anew(
    kept: &mut WgpuRenderer,
    anew: &mut WgpuRenderer,
) {
    for renderer in [&mut *kept, &mut *anew] {
        let mesh = placewright_mesh::Solid::block().into_mesh();
        renderer.set_mesh("kept box", Some(ModelMesh::new(mesh)));
    }
    let plain = |size: [f32; 3], position: [f32; 3]| {
        let mut plain = block("", size);
        plain.model = None;
        plain.transform.position = position;
        plain
    };
    let shown = |turn: usize| {
        let mut blocks = vec![plain([40.0, 40.0, 1.0], [0.0, 0.0, -9.0])];
        let mut put = |x: f32, y: f32| {
            let mut one = block("kept box", [0.8; 3]);
            one.transform.position = [x, y, -6.0];
            blocks.push(one);
        };
        let moves = |from: usize, to: usize| (turn.clamp(from, to) - from) as f32 * 0.02;
        put(-3.0 + moves(0, 400), 2.0);
        // Overlaps what the first casts, and stands still.
        put(0.0, 1.6);
        // Begins to move, and stops for good.
        put(moves(20, 40), 0.0);
        // Comes, and goes.
        put(if (30..200).contains(&turn) { 2.0 } else { 90.0 }, -1.0);
        if turn >= 45 {
            put(-2.0, -1.5);
        }
        if (50..180).contains(&turn) {
            // A block that moves in every frame for a time, over what stands still, and stops.
            let x = turn.clamp(60, 110) as f32 * 0.03 - 2.5;
            blocks.push(plain([0.6; 3], [x, -1.7, -6.0]));
        }
        let mut frame = frame(blocks, Vec::new());
        frame.lighting.global_shadows = true;
        frame.lighting.sun_direction = [-0.41, 0.41, 0.82];
        frame
    };
    for turn in 0..300 {
        let picture = draw(kept, &shown(turn));
        let told = [
            5, 12, 20, 21, 30, 40, 41, 45, 50, 51, 62, 69, 70, 100, 111, 160, 161, 170, 180, 200,
            299,
        ];
        if told.contains(&turn) {
            // With the sun elsewhere between, each map is drawn whole.
            let mut elsewhere = shown(turn);
            elsewhere.lighting.sun_direction = [0.41, 0.41, 0.82];
            let other = draw(anew, &elsewhere);
            assert!(differs(&other, &picture) > 1000, "no shadow shows");
            let whole = draw(anew, &shown(turn));
            assert_eq!(differs(&picture, &whole), 0, "at turn {turn}");
        }
    }
}

/// A smooth image on a block's face and over a mesh, given as pixels and then in blocks.
fn an_image_in_blocks_is_drawn_as_its_pixels_are(renderer: &mut WgpuRenderer) {
    if !renderer.takes_blocks().bc {
        return;
    }
    let image = Image::from_fn(256, 256, |x, y| [x as u8, y as u8, 128, 255]);
    let uses = [None, Some(MapKind::Over)];
    let texture = Texture::new(&image, &uses, &mut |_, width, height, data| {
        let settings = intel_tex_2::bc7::opaque_basic_settings();
        let surface = intel_tex_2::RgbaSurface {
            data,
            width,
            height,
            stride: width * 4,
        };
        intel_tex_2::bc7::compress_blocks(&settings, &surface)
    });
    let texture = Texture::read(&texture.unwrap().write()).unwrap();
    let mesh = placewright_mesh::Solid::block().into_mesh();
    renderer.set_mesh("in blocks", Some(ModelMesh::new(mesh)));
    let mut plain = block("", [2.0; 3]);
    plain.model = None;
    plain.transform.position = [-1.2, 0.0, -5.0];
    let mut meshed = block("in blocks", [2.0; 3]);
    meshed.transform.position = [1.2, 0.0, -5.0];
    for block in [&mut plain, &mut meshed] {
        block.surfaces = vec![Surface {
            face: Face::Back,
            image: "picture".into(),
            tiling: Tiling::Stretch,
            tint: Color::WHITE,
            transparency: 0.0,
            placing: Placing::default(),
            order: 1,
            maps: None,
            pixelated: false,
        }];
    }
    let shown = frame(vec![plain, meshed], Vec::new());
    let bare = draw(renderer, &shown);
    let map = ModelMap::new(MapKind::Over, image.clone());
    renderer.set_image("picture", &image);
    renderer.set_map("picture", MapKind::Over, Some(map));
    let pixels = draw(renderer, &shown);
    assert!(differs(&bare, &pixels) > 5000, "the image shows");
    renderer.set_block_image("picture", texture.whole().unwrap());
    renderer.set_map("picture", MapKind::Over, texture.map(MapKind::Over));
    let blocks = draw(renderer, &shown);
    assert_eq!(differs(&pixels, &blocks), 0);
    renderer.forget("picture");
}

fn what_is_kept_from_the_last_frame_is_drawn_as_if_laid_out_anew(renderer: &mut WgpuRenderer) {
    let solid = |solid: placewright_mesh::Solid| Some(ModelMesh::new(solid.into_mesh()));
    renderer.set_mesh("kept box", solid(placewright_mesh::Solid::block()));
    let at = |mesh: &str, x: f32, y: f32| {
        let mut block = block(mesh, [1.0; 3]);
        block.transform.position = [x, y, -5.0];
        block
    };
    let mut blocks: Blocks = (0..5)
        .map(|n| at(["kept box", "late ball"][n % 2], n as f32 - 2.0, 0.0))
        .collect();
    let check = |renderer: &mut WgpuRenderer, blocks: &Blocks, what: &str| {
        let mut shown = frame(Vec::new(), Vec::new());
        shown.blocks = blocks.clone();
        let kept = draw(renderer, &shown);
        shown.blocks = blocks.to_vec().into();
        assert_eq!(differs(&kept, &draw(renderer, &shown)), 0, "{what}");
        let seen = |x: &u32| rgb(&kept, *x, 200) != [0; 3];
        (0..SIZE).filter(seen).count()
    };
    let before = check(renderer, &blocks, "at first");
    renderer.set_mesh("late ball", solid(placewright_mesh::Solid::ball()));
    let came = check(renderer, &blocks, "a mesh that came");
    assert!(came > before, "{came} {before}");
    blocks.set(1, at("kept box", -1.0, 2.0));
    check(renderer, &blocks, "another mesh");
    blocks.set(4, at("kept box", 2.0, -2.0));
    check(renderer, &blocks, "moved");
    blocks.swap_remove(0);
    check(renderer, &blocks, "one gone");
    let mut covered = at("kept box", 0.0, -2.0);
    covered.model.as_mut().unwrap().skin = Some(Skin {
        color: Some("late image".into()),
        maps: Maps::default(),
        alpha: AlphaMode::Opaque,
        tint: Color::WHITE,
        shines_as_material: true,
        lay: Lay::Own,
        pixelated: false,
    });
    blocks.push(covered);
    check(renderer, &blocks, "an image not there");
    for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
        let map = ModelMap::new(MapKind::Color, image_of(color));
        renderer.set_map("late image", MapKind::Color, Some(map));
        check(renderer, &blocks, "an image that came");
    }
    renderer.forget("late image");
    renderer.set_mesh("kept box", None);
    check(renderer, &blocks, "what was let go of");
}

fn a_mesh_bends_alike_on_the_device_and_on_the_processor(
    device: &mut WgpuRenderer,
    processor: &mut WgpuRenderer,
) {
    // The upper bone leans a quarter turn over to the right.
    let (sin, cos) = (-0.8_f32).sin_cos();
    let leaning = Transform {
        position: [0.0, 0.0, 0.0],
        rotation: [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]],
    };
    let low = Transform {
        position: [0.0, -2.0, 0.0],
        ..Transform::IDENTITY
    };
    let mut bent = block("strip", [2.0, 4.0, 1.0]);
    let model = bent.model.as_mut().unwrap();
    model.pose = vec![(Arc::from("Low"), low), (Arc::from("High"), leaning)];
    model.double_sided = true;
    let mut straight = bent.clone();
    straight.model.as_mut().unwrap().pose[1].1 = Transform::IDENTITY;
    let mut draws = |of: &Block| {
        [&mut *device, &mut *processor].map(|renderer| {
            renderer.set_mesh("strip", Some(ModelMesh::new(strip())));
            draw(renderer, &frame(vec![of.clone()], Vec::new()))
        })
    };
    let [a, b] = draws(&bent);
    assert!(differs(&a, &b) < 60, "{} pixels differ", differs(&a, &b));
    let [c, d] = draws(&straight);
    assert!(differs(&c, &d) < 60, "{} pixels differ", differs(&c, &d));
    assert!(differs(&a, &c) > 2000, "it does not bend");
}

fn image_of(color: [u8; 4]) -> Image {
    Image::new(4, 4, color.repeat(16)).unwrap()
}

fn a_decal_lies_on_the_side_of_a_mesh_its_face_names(renderer: &mut WgpuRenderer) {
    let solid = placewright_mesh::Solid::ball().into_mesh();
    renderer.set_mesh("ball", Some(ModelMesh::new(solid)));
    let red = ModelMap::new(MapKind::Over, image_of([255, 0, 0, 255]));
    renderer.set_map("red", MapKind::Over, Some(red));
    let mut ball = block("ball", [4.0; 3]);
    let bare = draw(renderer, &frame(vec![ball.clone()], Vec::new()));
    let decal = |face| Surface {
        face,
        image: "red".into(),
        tiling: Tiling::Stretch,
        tint: Color::WHITE,
        transparency: 0.0,
        placing: Placing::default(),
        order: 1,
        maps: None,
        pixelated: false,
    };
    ball.surfaces = vec![decal(Face::Back)];
    let front = draw(renderer, &frame(vec![ball.clone()], Vec::new()));
    let [r, g, b] = rgb(&front, 200, 200);
    assert!(r > 60 && g < r / 3 && b < r / 3, "{:?}", [r, g, b]);
    ball.surfaces = vec![decal(Face::Front)];
    let behind = draw(renderer, &frame(vec![ball], Vec::new()));
    close(rgb(&behind, 200, 200), rgb(&bare, 200, 200), 3);
}

fn a_mesh_painted_by_its_vertices_shows_them_or_the_parts_colour(renderer: &mut WgpuRenderer) {
    let solid = placewright_mesh::Solid::block().colored([0, 200, 0]);
    renderer.set_mesh("box", Some(ModelMesh::new(solid.into_mesh())));
    let mut shown = |shade, color| {
        let mut part = block("box", [4.0, 4.0, 1.0]);
        part.color = color;
        part.model.as_mut().unwrap().shade = shade;
        rgb(&draw(renderer, &frame(vec![part], Vec::new())), 200, 200)
    };
    let [r, g, b] = shown(Shade::Paint, Color::WHITE);
    assert!(g > 60 && r < g / 3 && b < g / 3, "{:?}", [r, g, b]);
    let [r, g, b] = shown(Shade::None, RED);
    assert!(r > 60 && g < r / 3 && b < r / 3, "{:?}", [r, g, b]);
    // Under a tiled material image (as a union with UsePartColor off has), a painted
    // mesh keeps each face's own vertex colour instead of the part's tint.
    let map = ModelMap::new(MapKind::Color, image_of([255, 255, 255, 255]));
    renderer.set_map("tiled white", MapKind::Color, Some(map));
    let mut tiled = |shade, color| {
        let mut part = block("box", [4.0, 4.0, 1.0]);
        part.color = color;
        let model = part.model.as_mut().unwrap();
        model.shade = shade;
        model.skin = Some(Skin {
            color: Some("tiled white".into()),
            maps: Maps::default(),
            alpha: AlphaMode::Opaque,
            tint: RED,
            shines_as_material: true,
            lay: Lay::Tiled {
                studs: 2.0,
                organic: false,
            },
            pixelated: false,
        });
        rgb(&draw(renderer, &frame(vec![part], Vec::new())), 200, 200)
    };
    let [r, g, b] = tiled(Shade::Paint, Color::WHITE);
    assert!(g > 60 && r < g / 3 && b < g / 3, "painted: {:?}", [r, g, b]);
    let [r, g, b] = tiled(Shade::None, RED);
    assert!(
        r > 60 && g < r / 3 && b < r / 3,
        "part colour: {:?}",
        [r, g, b]
    );
    renderer.forget("tiled white");
}

fn a_mesh_far_away_is_drawn_at_a_lesser_level_of_detail(renderer: &mut WgpuRenderer) {
    // The full mesh is a square; the lesser level is its lower half alone.
    let vertex = |x: f32, y: f32| Vertex {
        position: [x, y, 0.0],
        normal: [0.0, 0.0, 1.0],
        color: [255; 4],
        ..Default::default()
    };
    let mesh = Mesh {
        vertices: vec![
            vertex(-0.5, -0.5),
            vertex(0.5, -0.5),
            vertex(0.5, 0.5),
            vertex(-0.5, 0.5),
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        lesser: vec![vec![[0, 1, 2]]],
        ..Mesh::default()
    };
    renderer.set_mesh("card", Some(ModelMesh::new(mesh)));
    // It fills the same of the picture however far it is. What only the full mesh covers
    // is its upper left.
    let mut whole = |away: f32, fidelity| {
        let mut card = block("card", [away, away, 1.0]);
        card.transform.position[2] = -away;
        card.model.as_mut().unwrap().fidelity = fidelity;
        let mut shown = frame(vec![card], Vec::new());
        shown.camera.transform = Transform::IDENTITY;
        let image = draw(renderer, &shown);
        assert!(
            rgb(&image, 260, 260)[0] > 20,
            "{away}: its lower right shows"
        );
        rgb(&image, 140, 140)[0] > 20
    };
    assert!(whole(200.0, Fidelity::Automatic));
    assert!(!whole(300.0, Fidelity::Automatic));
    assert!(whole(300.0, Fidelity::Precise));
    assert!(!whole(20.0, Fidelity::Performance));
}

/// A square two studs wide facing the camera, `away` before it.
fn square(at: [f32; 2], away: f32, color: Color, depth: AdornDepth) -> Adorn {
    let corner = |x: f32, y: f32| {
        AdornCorner::new([at[0] + x, at[1] + y, -away], [0.0, 0.0, 1.0], color, 0.0)
    };
    let (a, b) = (corner(-1.0, -1.0), corner(1.0, -1.0));
    let (c, d) = (corner(1.0, 1.0), corner(-1.0, 1.0));
    Adorn {
        corners: vec![a, b, c, a, c, d],
        image: None,
        lit: false,
        depth,
    }
}

fn adornments_are_hidden_or_not_as_they_ask(renderer: &mut WgpuRenderer) {
    renderer.set_mesh(
        "box",
        Some(ModelMesh::new(placewright_mesh::Solid::block().into_mesh())),
    );
    let wall = block("box", [8.0, 8.0, 1.0]);
    let bare = draw(renderer, &frame(vec![wall.clone()], Vec::new()));
    let own = rgb(&bare, 200, 200);
    let mut shown = |adorns: Vec<Adorn>| {
        let image = draw(renderer, &frame(vec![wall.clone()], adorns));
        rgb(&image, 200, 200)
    };
    let one = |away, depth| vec![square([0.0; 2], away, RED, depth)];
    // Before the wall it shows as it is, in any light.
    assert_eq!(shown(one(3.0, AdornDepth::Hidden)), [255, 0, 0]);
    assert_eq!(shown(one(8.0, AdornDepth::Hidden)), own);
    assert_eq!(shown(one(8.0, AdornDepth::OnTop(0))), [255, 0, 0]);
    let [r, g, _] = shown(one(8.0, AdornDepth::Through));
    assert!(r > own[0] && r < 255 && g < own[1] && g > 0, "{r} {g}");
    // The higher number is over the lower, though it is farther.
    let two = vec![
        square([0.0; 2], 6.0, GREEN, AdornDepth::OnTop(2)),
        square([0.0; 2], 3.0, RED, AdornDepth::OnTop(1)),
    ];
    assert_eq!(shown(two), [0, 255, 0]);
    // A line is as wide in pixels as it says.
    let mut line = Adorn {
        depth: AdornDepth::OnTop(0),
        ..Adorn::default()
    };
    line.line([0.0, -3.0, -20.0], [0.0, 3.0, -20.0], 9.0, RED, 0.0);
    let image = draw(renderer, &frame(Vec::new(), vec![line]));
    let wide = (0..SIZE).filter(|x| rgb(&image, *x, 200) == [255, 0, 0]);
    assert!((8..=10).contains(&wide.count()));
}

/// The rows and the columns a colour is found in, each as its first and its last.
fn found(image: &Image, is: impl Fn([u8; 3]) -> bool) -> Option<[u32; 4]> {
    let all = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y)));
    all.filter(|(x, y)| is(rgb(image, *x, *y)))
        .fold(None, |edges, (x, y)| {
            let [left, right, top, bottom] = edges.unwrap_or([x, x, y, y]);
            Some([left.min(x), right.max(x), top.min(y), bottom.max(y)])
        })
}

fn a_parallel_camera_draws_what_is_far_as_large_as_what_is_near(renderer: &mut WgpuRenderer) {
    let part = |x: f32, away: f32, color| {
        let mut block = block("", [2.0, 2.0, 2.0]);
        block.model = None;
        block.transform.position = [x, 0.0, -away];
        block.color = color;
        block
    };
    // A stud is 20 pixels.
    let camera = Camera {
        transform: Transform::IDENTITY,
        parallel: Some(10.0),
        ..Camera::default()
    };
    let blocks = vec![part(-5.0, 5.0, RED), part(5.0, 900.0, GREEN)];
    let mut shown = frame(blocks, Vec::new());
    shown.camera = camera;
    let image = draw(renderer, &shown);
    let red = found(&image, |[r, g, b]| r > 50 && g < r / 3 && b < r / 3).unwrap();
    let green = found(&image, |[r, g, b]| g > 50 && r < g / 3 && b < g / 3).unwrap();
    let by_eye = |got: [u32; 4], wanted: [u32; 4]| {
        assert!(
            got.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1),
            "{got:?}, not {wanted:?}"
        );
    };
    by_eye(red, [80, 119, 180, 219]);
    by_eye(green, [280, 319, 180, 219]);
    // What is nearer hides what is farther, and what is stretched is twice as wide.
    shown.blocks = vec![part(0.0, 900.0, RED), part(0.0, 899.0, GREEN)].into();
    shown.camera.takes_in = [0.5, 1.0];
    let image = draw(renderer, &shown);
    assert_eq!(found(&image, |[r, g, _]| r > 50 && g < r / 3), None);
    let green = found(&image, |[r, g, b]| g > 50 && r < g / 3 && b < g / 3).unwrap();
    by_eye(green, [160, 239, 180, 219]);
}

fn a_pixelated_image_keeps_its_pixels_and_a_glowing_one_gives_light(renderer: &mut WgpuRenderer) {
    let solid = placewright_mesh::Solid::block().into_mesh();
    renderer.set_mesh("box", Some(ModelMesh::new(solid)));
    let pixels = [[255, 0, 0, 255], [0, 255, 0, 255]].concat();
    let two = Image::new(2, 1, pixels).unwrap();
    let two = ModelMap::new(MapKind::Over, two);
    renderer.set_map("two", MapKind::Over, Some(two));
    let white = ModelMap::new(MapKind::Grey, image_of([255; 4]));
    renderer.set_map("glow", MapKind::Grey, Some(white));
    let mut mixed = |pixelated: bool, light: f32| {
        let mut part = block("box", [4.0, 4.0, 1.0]);
        part.surfaces = vec![Surface {
            face: Face::Back,
            image: "two".into(),
            tiling: Tiling::Stretch,
            tint: Color::WHITE,
            transparency: 0.0,
            placing: Placing::default(),
            order: 1,
            maps: (light > 0.0).then(|| {
                Box::new(Maps {
                    glow: Some("glow".into()),
                    light: [light; 3],
                    ..Maps::default()
                })
            }),
            pixelated,
        }];
        let image = draw(renderer, &frame(vec![part], Vec::new()));
        let row: Vec<_> = (125..275).map(|x| rgb(&image, x, 200)).collect();
        let both = row.iter().filter(|[r, g, _]| *r > 60 && *g > 60);
        (both.count(), row[30])
    };
    let (smooth, plain) = mixed(false, 0.0);
    let (hard, _) = mixed(true, 0.0);
    assert!(smooth > 10 && hard <= 2, "{smooth} {hard}");
    let (_, glowing) = mixed(false, 2.0);
    assert!(glowing[0] > plain[0] + 40, "{glowing:?} {plain:?}");
}

/// The face of the strip: its upper bone goes a stud to the right.
fn a_face_moves_alike_on_the_device_and_on_the_processor(
    device: &mut WgpuRenderer,
    processor: &mut WgpuRenderer,
) {
    let mut mesh = strip();
    let aside = Rest {
        position: [1.0, 0.0, 0.0],
        ..Rest::IDENTITY
    };
    mesh.face = vec![FacePose {
        controls: vec![25],
        bones: vec![(1, aside)],
    }];
    let mut still = block("strip", [2.0, 4.0, 1.0]);
    still.model.as_mut().unwrap().double_sided = true;
    let mut moved = still.clone();
    moved.model.as_mut().unwrap().face = vec![(25, 1.0)];
    let mut draws = |of: &Block| {
        [&mut *device, &mut *processor].map(|renderer| {
            renderer.set_mesh("strip", Some(ModelMesh::new(mesh.clone())));
            draw(renderer, &frame(vec![of.clone()], Vec::new()))
        })
    };
    let ([a, b], [c, _]) = (draws(&moved), draws(&still));
    assert!(differs(&a, &b) < 60, "{} pixels differ", differs(&a, &b));
    // A stud and a half up and right of the middle: only the moved half is there.
    assert_ne!(rgb(&a, 260, 140), [0; 3]);
    assert_eq!(rgb(&c, 260, 140), [0; 3]);
    assert_eq!(rgb(&a, 260, 260), [0; 3]);
}

fn what_is_hidden_from_this_player_alone_still_casts_its_shadow(renderer: &mut WgpuRenderer) {
    renderer.set_mesh("strip", Some(ModelMesh::new(strip())));
    let mesh = block("strip", [2.0, 4.0, 1.0]);
    let plain = Block {
        model: None,
        ..mesh.clone()
    };
    let mut wall = block("", [40.0, 40.0, 1.0]);
    wall.model = None;
    wall.transform.position[2] = -9.0;
    for caster in [mesh, plain] {
        let mut shown = |transparency, faded_here| {
            let caster = Block {
                transparency,
                faded_here,
                ..caster.clone()
            };
            let mut frame = frame(vec![wall.clone(), caster], Vec::new());
            // The sun is behind the camera, above it and to its left.
            frame.lighting.global_shadows = true;
            frame.lighting.sun_direction = [-0.41, 0.41, 0.82];
            draw(renderer, &frame)
        };
        let solid = shown(0.0, false);
        let gone = shown(1.0, false);
        let hidden = shown(1.0, true);
        let half = shown(0.5, true);
        assert!(differs(&hidden, &gone) > 1000, "it casts no shadow");
        // Beside the thing itself the picture is as when it is solid, and in the middle
        // of it is what is behind it.
        let beside = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y)));
        let beside = beside.filter(|(x, y)| !(150..250).contains(x) || !(110..290).contains(y));
        for (x, y) in beside {
            let was = rgb(&solid, x, y);
            for now in [&hidden, &half] {
                assert!(near(rgb(now, x, y), was, 6), "at {x} {y}");
            }
        }
        let middle = |image: &Image| rgb(image, SIZE / 2, SIZE / 2);
        assert_ne!(middle(&hidden), middle(&solid));
    }
}

/// A ball on a floor, with light in the open alone: the ground under a face that leans over
/// it is no roof to it, and a roof is.
fn what_stands_in_the_open_is_lit_as_the_open_down_to_its_foot(renderer: &mut WgpuRenderer) {
    let slab = |up: f32| {
        let mut slab = block("", [60.0, 1.0, 60.0]);
        slab.model = None;
        slab.transform.position[1] = up;
        slab
    };
    let mut ball = block("", [2.0; 3]);
    ball.model = None;
    ball.shape = Shape::Ball;
    let mut shown = |up: Option<f32>| {
        let mut blocks = vec![slab(-1.5), ball.clone()];
        blocks.extend(up.map(slab));
        let mut frame = frame(blocks, Vec::new());
        frame.lighting = Lighting {
            global_shadows: true,
            brightness: 0.0,
            ambient: Color::new(0.0, 0.0, 0.0),
            outdoor_ambient: Color::new(1.0, 1.0, 1.0),
            environment_diffuse_scale: 0.0,
            environment_specular_scale: 0.0,
            ..Lighting::default()
        };
        draw(renderer, &frame)
    };
    let (open, roofed) = (shown(None), shown(Some(4.0)));
    let above = rgb(&open, 200, 190);
    assert!(above[0] > 60, "{above:?}");
    for y in [205, 210, 215, 220, 225] {
        let below = rgb(&open, 200, y);
        assert!(near(below, above, 6), "at {y}: {below:?}, above {above:?}");
        assert!(rgb(&roofed, 200, y)[0] < 20, "at {y} under a roof");
    }
}

/// Two balls, one just inside the other, as far from the middle of the world as a game may
/// put a stage of its own: the inner one never shows through.
#[test]
fn what_is_far_from_the_middle_of_the_world_is_drawn_as_finely_as_what_is_near() {
    let Some(mut renderer) = renderer(SIZE, SIZE, true) else {
        return;
    };
    // So far out a number holds no less than a 64th of a stud, two pixels here.
    let (sin, cos) = 0.3_f32.sin_cos();
    let mut at = |middle: [f32; 3]| {
        let ball = Block {
            transform: Transform {
                position: middle,
                rotation: [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]],
            },
            shape: Shape::Ball,
            color: RED,
            model: None,
            ..block("", [2.0; 3])
        };
        let mut wanted = frame(vec![ball], Vec::new());
        wanted.camera.transform = Transform {
            position: [middle[0], middle[1], middle[2] + 10.0],
            ..Transform::IDENTITY
        };
        wanted.camera.field_of_view = 16.0;
        renderer.capture(&wanted).unwrap()
    };
    let near = at([0.0; 3]);
    let far = at([0.0, 20_000.0, 200_000.0]);
    let apart = differs(&near, &far);
    assert!(apart < 100, "{apart} pixels differ");
}

/// A target that does not encode sRGB is given its numbers by a curve fitted to what one that
/// does works out.
#[test]
fn a_target_that_does_not_encode_shows_what_one_that_does_shows() {
    let (Some(mut encodes), Some(mut plain)) =
        (renderer(SIZE, SIZE, true), renderer(SIZE, SIZE, false))
    else {
        return;
    };
    let ball = |n: u16| {
        let (column, row) = (f32::from(n % 6), f32::from(n / 6));
        let bright = (f32::from(n) / 35.0).powi(2);
        Block {
            transform: Transform {
                position: [column * 1.6 - 4.0, row * 1.6 - 4.0, -5.0],
                ..Transform::IDENTITY
            },
            shape: Shape::Ball,
            color: Color::new(bright, bright * 0.7, bright * 0.4),
            // Half of them far brighter than white.
            material: [Material::SmoothPlastic, Material::Neon][usize::from(n % 2)],
            model: None,
            ..block("", [1.5; 3])
        }
    };
    let wanted = frame((0..36).map(ball).collect(), Vec::new());
    let (encoded, fitted) = (draw(&mut encodes, &wanted), draw(&mut plain, &wanted));
    let all = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y)));
    // An edge's samples are mixed as light by the one and as numbers by the other.
    let apart = all
        .filter(|(x, y)| !near(rgb(&encoded, *x, *y), rgb(&fitted, *x, *y), 2))
        .count();
    assert!(apart < 6_000, "{apart} pixels differ");
    for n in 0..36 {
        let [x, y] = [n % 6, n / 6].map(|at| (200.0 + 40.0 * (at as f32 * 1.6 - 4.0)) as u32);
        let y = SIZE - y;
        close(rgb(&fitted, x, y), rgb(&encoded, x, y), 2);
    }
}
