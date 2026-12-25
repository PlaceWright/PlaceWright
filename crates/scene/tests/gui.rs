//! The interface painted: which quads an object becomes, and when a layer is painted
//! again.

use std::rc::Rc;

use placewright_core::input::MouseButton;
use placewright_core::value::{CFrame, EnumValue, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::path::{write_points, ControlPoint, POINTS};
use placewright_gui::{Gui, View};
use placewright_pack::image::encode_png;
use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_render::{
    GuiCast, GuiGradient, GuiGradientShape, GuiLayer, GuiPaint, GuiPlace, GuiQuad, Lighting,
};
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;

const PICTURE: &str = "rbxassetid://7";

struct World {
    model: DataModel,
    gui: Gui,
    images: ImageFeed,
    painter: GuiPainter,
    screen: InstanceId,
}

fn px(x: i32, y: i32) -> Value {
    let side = |offset| UDim { scale: 0.0, offset };
    Value::UDim2(UDim2 {
        x: side(x),
        y: side(y),
    })
}

impl World {
    /// With an image of 40 by 20 pixels to come.
    fn new() -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let players = model.create_service("Players").unwrap();
        let player = model.create_unchecked("Player").unwrap();
        model.set_parent(player, Some(players)).unwrap();
        let own = model.create_unchecked("PlayerGui").unwrap();
        model.set_parent(own, Some(player)).unwrap();
        let screen = model.create("ScreenGui").unwrap();
        model.set_parent(screen, Some(own)).unwrap();
        let mut gui = Gui::default();
        gui.attach(&mut model, player);

        let mut pack = PackBuilder::new();
        pack.add(
            PICTURE,
            Kind::Image,
            encode_png(40, 20, &[255; 3200]).unwrap(),
        );
        let mut fetch = MemoryFetch::new();
        let pack = pack.build("test", Sides::CLIENT).unwrap();
        fetch.insert_folder("pack", pack.folder());
        let location = Location::Folder("pack".to_owned());
        World {
            model,
            gui,
            images: ImageFeed::new(Loader::new(Box::new(fetch), location)),
            painter: GuiPainter::new(),
            screen,
        }
    }

    fn put(&mut self, parent: InstanceId, class: &str, set: &[(&str, Value)]) -> InstanceId {
        let id = self.model.create(class).unwrap();
        for (name, value) in set {
            self.model.set(id, name, value.clone()).unwrap();
        }
        self.model.set_parent(id, Some(parent)).unwrap();
        id
    }

    fn paint(&mut self) -> Vec<GuiLayer> {
        let view = View {
            size: [800.0, 600.0],
            camera: None,
        };
        self.gui.refresh(&mut self.model, &view);
        let lighting = Lighting::default();
        self.painter
            .paint(&mut self.gui, &mut self.images, &lighting)
    }

    /// Painted once every image has come.
    fn complete(&mut self) -> Vec<GuiLayer> {
        self.paint();
        for now in 0..10 {
            assert_eq!(self.images.poll(f64::from(now)), [""; 0]);
        }
        self.paint()
    }
}

fn pictures(layers: &[GuiLayer]) -> Vec<(GuiQuad, [f32; 4], [f32; 2])> {
    let quads = &layers[0].shapes.quads;
    quads
        .iter()
        .filter_map(|quad| match &quad.paint {
            GuiPaint::Image { uv, tile, .. } => Some((quad.clone(), *uv, *tile)),
            _ => None,
        })
        .collect()
}

fn picture(world: &mut World, size: (i32, i32), scale_type: u32) -> InstanceId {
    let item = Value::Enum(EnumValue {
        enum_name: "ScaleType".into(),
        value: scale_type,
    });
    let screen = world.screen;
    world.put(
        screen,
        "ImageLabel",
        &[
            ("Size", px(size.0, size.1)),
            ("Image", Value::string(PICTURE)),
            ("ScaleType", item),
        ],
    )
}

#[test]
fn a_picture_waits_for_its_image_and_then_fits_or_crops_it() {
    let mut w = World::new();
    picture(&mut w, (100, 100), 3);
    assert!(pictures(&w.paint()).is_empty());
    let shown = pictures(&w.complete());
    assert_eq!(shown[0].0.half, [50.0, 25.0]);
    assert_eq!(shown[0].1, [0.0, 0.0, 1.0, 1.0]);

    let mut w = World::new();
    picture(&mut w, (100, 100), 4);
    let shown = pictures(&w.complete());
    assert_eq!(shown[0].0.half, [50.0, 50.0]);
    assert_eq!(shown[0].1, [0.25, 0.0, 0.75, 1.0]);
}

#[test]
fn slices_keep_their_corners_and_shrink_them_only_without_room() {
    let mut w = World::new();
    let label = picture(&mut w, (100, 60), 1);
    let slice = placewright_core::value::Rect {
        min: [5.0, 5.0],
        max: [35.0, 15.0],
    };
    w.model
        .set(label, "SliceCenter", Value::Rect(slice))
        .unwrap();
    let shown = pictures(&w.complete());
    assert_eq!(shown.len(), 9);
    assert_eq!(shown[0].0.half, [2.5, 2.5]);
    assert_eq!(shown[0].1, [0.0, 0.0, 0.125, 0.25]);
    assert_eq!(shown[4].0.half, [45.0, 25.0]);
    // Six pixels are too few for two corners of five: only the corners are left.
    w.model.set(label, "Size", px(6, 6)).unwrap();
    let shown = pictures(&w.paint());
    assert_eq!(shown.len(), 4);
    assert_eq!(shown[0].0.half, [1.5, 1.5]);
}

#[test]
fn tiles_repeat_and_a_sheet_shows_one_cell() {
    let mut w = World::new();
    let label = picture(&mut w, (100, 60), 2);
    w.model.set(label, "TileSize", px(20, 30)).unwrap();
    assert_eq!(pictures(&w.complete())[0].2, [5.0, 2.0]);
    w.model
        .set(label, "ImageRectOffset", Value::Vector2([10.0, 0.0]))
        .unwrap();
    w.model
        .set(label, "ImageRectSize", Value::Vector2([20.0, 10.0]))
        .unwrap();
    assert_eq!(pictures(&w.paint())[0].1, [0.25, 0.0, 0.75, 0.5]);
}

#[test]
fn only_a_layer_that_changed_is_painted_again() {
    let mut w = World::new();
    let screen = w.screen;
    let button = w.put(screen, "TextButton", &[("Size", px(50, 50))]);
    let first = w.paint();
    let again = w.paint();
    assert!(Rc::ptr_eq(&first[0].shapes, &again[0].shapes));
    assert_eq!(w.painter.painted(), 1);
    // Something of the tree that is not an interface's changes nothing.
    let workspace = w.model.create_service("Workspace").unwrap();
    w.put(workspace, "Folder", &[]);
    w.paint();
    assert_eq!(w.painter.painted(), 1);
    w.model
        .set(button, "BackgroundColor3", Value::Color3([0.5, 0.5, 0.5]))
        .unwrap();
    let grey = w.paint();
    let fill = |layers: &[GuiLayer]| {
        let quads = &layers[0].shapes.quads;
        let fills = quads.iter().filter(|quad| quad.band.is_none());
        fills.map(|quad| quad.colour[0]).next().unwrap()
    };
    assert_eq!(fill(&grey), 0.5);
    // Under the pointer, and pressed, it darkens.
    let open = |_: [f32; 3], _: [f32; 3]| None;
    w.gui.pointer_moved(&mut w.model, [10.0, 70.0], &open);
    let hovered = fill(&w.paint());
    w.gui
        .button_down(&mut w.model, MouseButton::Left, false, &open);
    let pressed = fill(&w.paint());
    assert!(pressed < hovered && hovered < 0.5, "{hovered} {pressed}");
}

#[test]
fn a_canvas_group_is_one_picture_faded_together() {
    let mut w = World::new();
    let screen = w.screen;
    let group = w.put(
        screen,
        "CanvasGroup",
        &[
            ("Size", px(100, 100)),
            ("GroupTransparency", Value::Number(0.25)),
        ],
    );
    w.put(group, "Frame", &[("Size", px(50, 50))]);
    let layers = w.paint();
    let shapes = &layers[0].shapes;
    assert_eq!(shapes.groups.len(), 1);
    assert_eq!(shapes.groups[0].bounds, [0.0, 0.0, 100.0, 100.0]);
    let main = &shapes.quads[shapes.main.start as usize..shapes.main.end as usize];
    assert_eq!(main.len(), 1);
    assert_eq!(main[0].paint, GuiPaint::Group(0));
    assert_eq!(main[0].colour[3], 0.75);
}

/// On a display set to 175% a pixel of the interface is 1.75 of the picture's, which its
/// edges are on whole ones of, while scripts read it as it was laid out.
#[test]
fn a_larger_display_scale_paints_it_larger_and_lays_it_out_alike() {
    let mut w = World::new();
    let screen = w.screen;
    let frame = w.put(
        screen,
        "Frame",
        &[
            ("Position", px(10, 20)),
            ("Size", px(100, 41)),
            ("BorderSizePixel", Value::Int(0)),
        ],
    );
    let edges = |layers: &[GuiLayer]| {
        let quad = &layers[0].shapes.quads[0];
        let [x, y] = quad.centre;
        let [w, h] = quad.half;
        [x - w, y - h, x + w, y + h]
    };
    assert_eq!(edges(&w.paint()), [10.0, 20.0, 110.0, 61.0]);
    w.gui.scale = 1.75;
    let layers = w.paint();
    assert_eq!(edges(&layers), [18.0, 35.0, 193.0, 107.0]);
    let GuiPlace::Screen { offset } = layers[0].place else {
        panic!("{:?}", layers[0].place);
    };
    assert_eq!(offset, [0.0, 102.0]);
    let size = w.model.get(frame, "AbsoluteSize").unwrap();
    assert_eq!(size, Value::Vector2([100.0, 41.0]));
}

fn views(layers: &[GuiLayer]) -> Vec<(GuiQuad, Rc<str>)> {
    let quads = layers.iter().flat_map(|layer| &layer.shapes.quads);
    quads
        .filter_map(|quad| match &quad.paint {
            GuiPaint::View(name) => Some((quad.clone(), name.clone())),
            _ => None,
        })
        .collect()
}

fn at(x: f32, y: f32, z: f32) -> Value {
    Value::CFrame(CFrame::from_position([x, y, z]))
}

#[test]
fn a_viewport_frame_shows_what_is_in_it_as_its_camera_sees_it() {
    let mut w = World::new();
    let screen = w.screen;
    let set = [
        ("Size", px(120, 80)),
        ("ImageColor3", Value::Color3([1.0, 0.5, 0.0])),
        ("ImageTransparency", Value::Number(0.25)),
        ("Ambient", Value::Color3([0.5, 0.25, 1.0])),
        ("LightDirection", Value::Vector3([0.0, -2.0, 0.0])),
    ];
    let frame = w.put(screen, "ViewportFrame", &set);
    w.put(frame, "UICorner", &[]);
    let part = w.put(frame, "Part", &[("CFrame", at(1.0, 0.0, 0.0))]);
    let inner = w.put(frame, "WorldModel", &[]);
    let model = w.put(inner, "Model", &[]);
    w.put(model, "WedgePart", &[]);
    let painted = w.paint();
    let shown = views(&painted);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].0.half, [60.0, 40.0]);
    assert_eq!(shown[0].0.colour, [1.0, 0.5, 0.0, 0.75]);
    assert_eq!(shown[0].0.corners, [8.0; 4]);

    // With no camera it is seen from the place saved with it.
    let seen = placewright_scene::viewports(&w.model, &w.painter.views());
    assert_eq!(seen.len(), 1);
    assert_eq!((&seen[0].name, seen[0].size), (&shown[0].1, [120, 80]));
    assert_eq!(seen[0].frame.blocks.len(), 2);
    assert_eq!(seen[0].frame.camera.transform.position, [0.0; 3]);
    assert!((seen[0].frame.camera.field_of_view - 70.0).abs() < 1e-3);
    let light = seen[0].frame.lighting.plain.unwrap();
    assert_eq!(light.direction, [0.0, -2.0, 0.0]);
    assert_eq!(
        light.ambient,
        placewright_render::Color::new(0.5, 0.25, 1.0)
    );
    assert!(seen[0].frame.lighting.sky.is_none());

    // What moves in it, and its camera, change the picture and not the interface.
    let painted = w.painter.painted();
    let view = [
        ("CFrame", at(0.0, 0.0, 9.0)),
        ("FieldOfView", Value::Number(30.0)),
    ];
    let camera = w.put(frame, "Camera", &view);
    w.model
        .set(frame, "CurrentCamera", Value::Instance(Some(camera)))
        .unwrap();
    w.put(frame, "Sky", &[]);
    w.paint();
    let once = w.painter.painted();
    w.model.set(part, "CFrame", at(4.0, 0.0, 0.0)).unwrap();
    w.model.set(camera, "CFrame", at(0.0, 0.0, 5.0)).unwrap();
    w.model
        .set(frame, "LightColor", Value::Color3([0.0; 3]))
        .unwrap();
    w.paint();
    assert_eq!(w.painter.painted(), once);
    assert!(once > painted);
    let seen = placewright_scene::viewports(&w.model, &w.painter.views());
    assert_eq!(seen[0].frame.blocks[0].transform.position, [4.0, 0.0, 0.0]);
    assert_eq!(seen[0].frame.camera.transform.position, [0.0, 0.0, 5.0]);
    assert_eq!(seen[0].frame.camera.field_of_view, 30.0);
    let sky = seen[0].frame.lighting.sky.as_ref().unwrap();
    assert!(!sky.celestial_bodies_shown && sky.sun.is_none());

    // One that cannot be seen is not drawn at all.
    w.model.set(frame, "Visible", Value::Bool(false)).unwrap();
    w.paint();
    assert!(w.painter.views().is_empty());
}

#[test]
fn an_interface_on_a_part_in_a_viewport_is_no_layer() {
    let mut w = World::new();
    let screen = w.screen;
    let frame = w.put(screen, "ViewportFrame", &[("Size", px(50, 50))]);
    let part = w.put(frame, "Part", &[]);
    let sign = w.put(part, "SurfaceGui", &[]);
    w.put(sign, "Frame", &[("Size", px(50, 50))]);
    let painted = w.paint();
    assert_eq!(painted.len(), 1);
    // Nor does an object there lie in the frame.
    w.put(part, "TextLabel", &[("Size", px(50, 50))]);
    assert_eq!(w.paint()[0].shapes.quads, painted[0].shapes.quads);
}

#[test]
fn a_display_that_shows_more_pixels_draws_a_viewport_with_more() {
    let mut w = World::new();
    let screen = w.screen;
    w.put(screen, "ViewportFrame", &[("Size", px(100, 50))]);
    w.gui.scale = 1.5;
    w.paint();
    assert_eq!(w.painter.views()[0].size, [150, 75]);
}

#[test]
fn a_gradient_runs_from_the_middle_to_the_edge_as_its_type_says() {
    let mut w = World::new();
    let screen = w.screen;
    let frame = w.put(screen, "Frame", &[("Size", px(200, 100))]);
    let kind = |value| {
        Value::Enum(EnumValue {
            enum_name: "GradientType".into(),
            value,
        })
    };
    let gradient = w.put(frame, "UIGradient", &[("Type", kind(1))]);
    let read = |w: &mut World, value| {
        w.model.set(gradient, "Type", kind(value)).unwrap();
        w.paint()[0].shapes.gradients[0].clone()
    };
    // u and v at a point of the frame.
    let across = |g: &GuiGradient, [x, y]: [f32; 2]| {
        let (across, start) = g.across;
        [
            g.along[0] * x + g.along[1] * y + g.start,
            across[0] * x + across[1] * y + start,
        ]
    };
    let near = |got: [f32; 2], wanted: [f32; 2]| {
        assert!(
            (got[0] - wanted[0]).abs() < 1e-4 && (got[1] - wanted[1]).abs() < 1e-4,
            "{got:?}"
        );
    };
    // A radius of a quarter of the width and the height together.
    let radial = read(&mut w, 1);
    assert_eq!(radial.shape, GuiGradientShape::Round);
    near(across(&radial, [100.0, 50.0]), [0.0, 0.0]);
    near(across(&radial, [175.0, 50.0]), [1.0, 0.0]);
    near(across(&radial, [100.0, 125.0]), [0.0, 1.0]);
    let elliptical = read(&mut w, 3);
    near(across(&elliptical, [200.0, 100.0]), [1.0, 1.0]);
    let conical = read(&mut w, 2);
    assert_eq!(conical.shape, GuiGradientShape::Sweep(1.0));
    let linear = read(&mut w, 0);
    assert_eq!(linear.shape, GuiGradientShape::Line);
    near([across(&linear, [200.0, 0.0])[0], 0.0], [1.0, 0.0]);
}

fn item(name: &str, value: u32) -> Value {
    Value::Enum(EnumValue {
        enum_name: name.into(),
        value,
    })
}

fn udim(offset: i32) -> Value {
    Value::UDim(UDim { scale: 0.0, offset })
}

fn solid(quad: &GuiQuad) -> bool {
    matches!(quad.paint, GuiPaint::Solid)
}

#[test]
fn a_shadow_lies_behind_its_box_or_falls_into_it() {
    let mut w = World::new();
    let screen = w.screen;
    let set = [("Size", px(200, 100)), ("BorderSizePixel", Value::Int(0))];
    let frame = w.put(screen, "Frame", &set);
    let shadow = w.put(
        frame,
        "UIShadow",
        &[
            ("BlurRadius", udim(8)),
            ("Offset", px(10, 20)),
            ("Spread", px(4, 4)),
        ],
    );
    let layers = w.paint();
    let quads = &layers[0].shapes.quads;
    assert!(solid(&quads[1]), "the box is over its shadow");
    let GuiPaint::Shadow(cast) = &quads[0].paint else {
        panic!("{:?}", quads[0].paint);
    };
    assert_eq!((cast.blur, &cast.cast), (4.0, &GuiCast::Whole));
    assert_eq!(quads[0].centre, [110.0, 70.0]);
    assert_eq!(quads[0].half, [104.0, 54.0]);
    // Cut out where the box is, so a clear box does not show it.
    w.model
        .set(shadow, "ShowBehindParent", Value::Bool(false))
        .unwrap();
    let layers = w.paint();
    let GuiPaint::Shadow(cast) = &layers[0].shapes.quads[0].paint else {
        panic!();
    };
    let GuiCast::Outside(shape) = &cast.cast else {
        panic!("{cast:?}");
    };
    assert_eq!((shape.offset, shape.half), ([-10.0, -20.0], [100.0, 50.0]));
    w.model.set(shadow, "Inset", Value::Bool(true)).unwrap();
    let layers = w.paint();
    let quads = &layers[0].shapes.quads;
    assert!(solid(&quads[0]));
    let GuiPaint::Shadow(cast) = &quads[1].paint else {
        panic!();
    };
    assert_eq!(quads[1].half, [100.0, 50.0]);
    let GuiCast::Into(shape) = &cast.cast else {
        panic!("{cast:?}");
    };
    assert_eq!((shape.offset, shape.half), ([10.0, 20.0], [96.0, 46.0]));
}

#[test]
#[allow(clippy::disallowed_methods)] // A test reads a font from disk.
fn a_shadow_of_words_is_drawn_before_them_and_moved() {
    let mut w = World::new();
    let screen = w.screen;
    let label = w.put(
        screen,
        "TextLabel",
        &[
            ("Size", px(200, 100)),
            ("Text", Value::string("i")),
            ("BackgroundTransparency", Value::Number(1.0)),
        ],
    );
    let glyphs = |w: &mut World| -> Vec<GuiQuad> {
        w.paint();
        for id in w.gui.fonts.take_wanted() {
            let file = id.replace("placewright://", "../../assets/");
            w.gui
                .fonts
                .supply(&id, std::fs::read(file).unwrap().into())
                .unwrap();
        }
        let quads = w.paint()[0].shapes.quads.clone();
        let glyph = |quad: &GuiQuad| !solid(quad);
        quads.into_iter().filter(glyph).collect()
    };
    let alone = glyphs(&mut w);
    assert_eq!(alone.len(), 1);
    w.put(
        label,
        "UIShadow",
        &[("Mode", item("ApplyShadowMode", 1)), ("Offset", px(5, 7))],
    );
    let both = glyphs(&mut w);
    assert_eq!(both.len(), 2);
    assert_eq!(both[1].centre, alone[0].centre);
    let [x, y] = alone[0].centre;
    assert_eq!(both[0].centre, [x + 5.0, y + 7.0]);
}

#[test]
fn a_path_is_a_thick_line_with_round_joints() {
    let mut w = World::new();
    let screen = w.screen;
    let point = |x: i32, y: i32| {
        let Value::UDim2(position) = px(x, y) else {
            unreachable!()
        };
        ControlPoint {
            position,
            ..ControlPoint::default()
        }
    };
    let points = [point(0, 0), point(100, 0), point(100, 60)];
    let path = w.put(
        screen,
        "Path2D",
        &[
            (POINTS, write_points(&points)),
            ("Thickness", Value::Number(6.0)),
        ],
    );
    let quads = w.paint()[0].shapes.quads.clone();
    assert_eq!(quads.len(), 3, "two sides and a joint");
    assert_eq!((quads[0].centre, quads[0].half), ([50.0, 0.0], [50.0, 3.0]));
    assert_eq!(quads[1].rotation, 90.0);
    assert_eq!((quads[2].centre, quads[2].half), ([100.0, 0.0], [3.0; 2]));
    assert_eq!(quads[2].corners, [3.0; 4]);
    w.model.set(path, "Closed", Value::Bool(true)).unwrap();
    let quads = w.paint()[0].shapes.quads.clone();
    assert_eq!(quads.len(), 6, "a side and a joint for each point");
    w.model
        .set(path, "Transparency", Value::Number(0.5))
        .unwrap();
    let layers = w.paint();
    let shapes = &layers[0].shapes;
    let main = &shapes.quads[shapes.main.start as usize..shapes.main.end as usize];
    assert_eq!(main.len(), 1, "faded as one picture");
    assert_eq!(main[0].colour[3], 0.5);
}

#[test]
fn a_ready_made_look_replaces_the_background() {
    let mut w = World::new();
    let screen = w.screen;
    let red = Value::Color3([1.0, 0.0, 0.0]);
    let set = [("Size", px(200, 100)), ("BackgroundColor3", red)];
    let frame = w.put(screen, "Frame", &set);
    let is_red = |layers: &[GuiLayer]| {
        let quads = &layers[0].shapes.quads;
        quads.iter().any(|quad| quad.colour == [1.0, 0.0, 0.0, 1.0])
    };
    assert!(is_red(&w.paint()));
    for style in 1..=6 {
        let style = item("FrameStyle", style);
        w.model.set(frame, "Style", style).unwrap();
        let layers = w.paint();
        assert!(!is_red(&layers) && !layers[0].shapes.quads.is_empty());
    }
    let button = w.put(screen, "ImageButton", &[("Size", px(200, 100))]);
    let mut seen = Vec::new();
    for style in 1..=5 {
        let style = item("ButtonStyle", style);
        w.model.set(button, "Style", style).unwrap();
        let quads = w.paint()[0].shapes.quads.clone();
        assert!(!seen.contains(&quads));
        seen.push(quads);
    }
    w.model.set(button, "Selected", Value::Bool(true)).unwrap();
    assert_ne!(Some(&w.paint()[0].shapes.quads), seen.last());
}

#[test]
fn a_scroll_bar_is_drawn_with_the_images_it_is_given() {
    let mut w = World::new();
    let screen = w.screen;
    let list = w.put(
        screen,
        "ScrollingFrame",
        &[
            ("Size", px(200, 100)),
            ("CanvasSize", px(400, 400)),
            ("ScrollBarThickness", Value::Int(10)),
            ("TopImage", Value::string(PICTURE)),
            ("MidImage", Value::string(PICTURE)),
            ("BottomImage", Value::string("")),
        ],
    );
    assert!(pictures(&w.paint()).is_empty(), "the image has not come");
    let shown = pictures(&w.complete());
    assert_eq!(shown.len(), 4, "a top and a middle on each bar");
    let turned = shown.iter().filter(|(quad, ..)| quad.rotation == -90.0);
    assert_eq!(turned.count(), 2);
    let end = &shown[0].0;
    assert_eq!(end.half, [5.0, 5.0]);
    assert!(w.model.is_a(list, "ScrollingFrame").unwrap_or(false));
}

#[test]
fn an_image_that_has_come_says_so() {
    let mut w = World::new();
    let label = picture(&mut w, (100, 100), 0);
    w.paint();
    let loaded = |w: &World| w.model.get(label, "IsLoaded").unwrap();
    assert_eq!(loaded(&w), Value::Bool(false));
    w.complete();
    w.paint();
    assert_eq!(loaded(&w), Value::Bool(true));
}

#[test]
#[allow(clippy::disallowed_methods)] // A test reads a font from disk.
fn what_an_input_method_composes_is_underlined() {
    let mut w = World::new();
    let screen = w.screen;
    let typed = w.put(
        screen,
        "TextBox",
        &[
            ("Size", px(200, 100)),
            ("Text", Value::string("ab")),
            ("ClearTextOnFocus", Value::Bool(false)),
            ("BackgroundTransparency", Value::Number(1.0)),
            ("BorderSizePixel", Value::Int(0)),
        ],
    );
    w.paint();
    w.gui.capture(&mut w.model, typed);
    w.paint();
    for id in w.gui.fonts.take_wanted() {
        let file = id.replace("placewright://", "../../assets/");
        let font = std::fs::read(file).unwrap().into();
        w.gui.fonts.supply(&id, font).unwrap();
    }
    let lines = |w: &mut World| -> Vec<[f32; 2]> {
        let quads = w.paint()[0].shapes.quads.clone();
        quads.iter().filter(|q| solid(q)).map(|q| q.half).collect()
    };
    assert_eq!(lines(&mut w).len(), 1, "the caret alone");
    let composed = placewright_gui::Edit::Compose {
        text: "xyz".to_owned(),
        clause: Some((1, 2)),
    };
    let placewright_core::input::InputEvent::Text(due) = w.gui.hand(composed) else {
        panic!();
    };
    w.gui.type_text(&mut w.model, &due.to_string());
    let [all, chosen, caret] = lines(&mut w)[..] else {
        panic!();
    };
    assert!(all[0] > chosen[0] && all[1] == 0.5 && chosen[1] == 1.0);
    assert!(caret[1] > caret[0]);
}

#[test]
fn a_video_fills_its_frame_with_round_corners_and_not_by_its_background() {
    let mut w = World::new();
    let screen = w.screen;
    let frame = w.put(screen, "VideoFrame", &[("Size", px(160, 90))]);
    w.put(frame, "UICorner", &[]);
    let shown = pictures(&w.paint());
    let [(quad, uv, tile)] = &shown[..] else {
        panic!("{shown:?}");
    };
    assert_eq!((quad.half, quad.colour), ([80.0, 45.0], [1.0; 4]));
    assert_eq!((*uv, *tile), ([0.0, 0.0, 1.0, 1.0], [1.0; 2]));
    assert_eq!(quad.corners, [8.0; 4]);
    // What it plays has nothing laid out or painted anew.
    let before = w.paint();
    w.model.set(frame, "Playing", Value::Bool(true)).unwrap();
    let time = Value::Number(3.0);
    w.model.set(frame, "TimePosition", time).unwrap();
    assert_eq!(before[0].shapes.quads, w.paint()[0].shapes.quads);
}
