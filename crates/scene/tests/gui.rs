//! The interface painted: which quads an object becomes, and when a layer is painted
//! again.

use std::rc::Rc;

use placewright_core::input::MouseButton;
use placewright_core::value::{EnumValue, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::{Gui, View};
use placewright_pack::image::encode_png;
use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_render::{GuiLayer, GuiPaint, GuiPlace, GuiQuad, Lighting};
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
