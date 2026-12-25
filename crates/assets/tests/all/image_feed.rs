//! A renderer is fed the images its pictures name, from the pack, exactly as drawn.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::made::Made;
use placewright_core::picture::{Area, Canvas};
use placewright_core::video::Pictures;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::{image, Kind, Loader, Location, MemoryFetch, PackBuilder, Side, Sides};
use placewright_render::{
    Frame, Image, LiveImage, MapKind, ModelMap, ModelMesh, Patch, Presented, RenderError, Renderer,
};
use placewright_scene::images::ImageFeed;
use placewright_scene::{avatar, blocks, lighting, placeholders};

#[derive(Default)]
struct Kept(HashMap<String, Image>);

impl Renderer for Kept {
    fn resize(&mut self, _: u32, _: u32) {}
    fn set_image(&mut self, name: &str, image: &Image) {
        self.0.insert(name.to_owned(), image.clone());
    }
    fn render(&mut self, _: &Frame) -> Presented {
        Presented::Yes
    }
    fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
        Err(RenderError::Capture("not drawn".into()))
    }
    fn description(&self) -> String {
        "kept".into()
    }
}

fn decal(model: &mut DataModel, part: InstanceId, image: &str) {
    let decal = model.create("Decal").unwrap();
    model.set_parent(decal, Some(part)).unwrap();
    model
        .set(decal, "TextureContent", Value::Content(Some(image.into())))
        .unwrap();
}

/// A part with three decals, one naming an image no pack has, and a feed from the
/// engine's own pack.
fn three_decals() -> (DataModel, ImageFeed) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create("Part").unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    decal(&mut model, part, placeholders::GRID);
    decal(&mut model, part, avatar::FACE);
    decal(&mut model, part, "rbxassetid://404");

    let loader = placewright_assets::built_in("test", Side::Client).unwrap();
    (model, ImageFeed::new(loader))
}

#[test]
fn the_images_a_picture_names_come_from_the_pack_as_they_were_drawn() {
    let (model, mut feed) = three_decals();
    let (blocks, lighting) = (blocks(&model), lighting(&model));
    feed.want(&blocks, &lighting);
    feed.want(&blocks, &lighting);
    let warnings = feed.poll(0.0);
    assert_eq!(
        warnings,
        vec!["cannot load the image `rbxassetid://404`: the game's files hold no such asset"]
    );
    assert_eq!(feed.pending(), 0);
    let mut renderer = Kept::default();
    feed.deliver(&mut renderer);
    assert_eq!(renderer.0.len(), 2);
    assert_eq!(renderer.0[placeholders::GRID], placeholders::grid());
    assert_eq!(renderer.0[avatar::FACE], avatar::face());
    // Each is given once.
    feed.want(&blocks, &lighting);
    assert!(feed.poll(1.0).is_empty());
    let mut again = Kept::default();
    feed.deliver(&mut again);
    assert!(again.0.is_empty());
}

#[test]
fn a_host_with_a_budget_decodes_and_gives_the_images_a_few_at_a_time() {
    let (model, mut feed) = three_decals();
    feed.want(&blocks(&model), &lighting(&model));
    assert_eq!(feed.asked(), 3);
    // A budget of one decodes one a call, and gives one a call; one of nothing,
    // none.
    let one = || {
        let mut left = 1;
        move || {
            left -= 1;
            left >= 0
        }
    };
    let mut renderer = Kept::default();
    let mut warnings = feed.poll_within(0.0, &mut || false);
    assert!(warnings.is_empty());
    assert_eq!(feed.ready(), 0);
    let mut calls = 0;
    while feed.pending() > 0 {
        let before = feed.pending();
        warnings.extend(feed.poll_within(f64::from(calls), &mut one()));
        calls += 1;
        assert!(feed.pending() + 1 >= before, "one at most a call");
        assert!(calls < 100);
    }
    assert_eq!(warnings.len(), 1);
    assert_eq!(feed.ready(), 2);
    feed.deliver_within(&mut renderer, &mut || false);
    assert_eq!((renderer.0.len(), feed.ready()), (0, 2));
    feed.deliver_within(&mut renderer, &mut one());
    assert_eq!((renderer.0.len(), feed.ready()), (1, 1));
    feed.deliver_within(&mut renderer, &mut one());
    assert_eq!((renderer.0.len(), feed.ready()), (2, 0));
    assert_eq!(renderer.0[placeholders::GRID], placeholders::grid());
    assert_eq!(renderer.0[avatar::FACE], avatar::face());
}

/// What a renderer was told of meshes and of the images over them: whether each can be
/// had.
#[derive(Default)]
struct Models {
    meshes: HashMap<String, bool>,
    maps: HashMap<(String, MapKind), bool>,
    images: Vec<String>,
    /// How many bytes were written of images that change, by what each is held as.
    patched: HashMap<(String, Option<MapKind>), usize>,
    forgotten: Vec<String>,
}

impl Renderer for Models {
    fn resize(&mut self, _: u32, _: u32) {}
    fn set_image(&mut self, name: &str, _: &Image) {
        self.images.push(name.to_owned());
    }
    fn patch_image(&mut self, name: &str, live: &LiveImage, patches: &[Patch]) {
        let written = patches.iter().map(Patch::bytes).sum::<usize>();
        let key = (name.to_owned(), live.kind());
        *self.patched.entry(key).or_default() += written;
    }
    fn forget(&mut self, name: &str) {
        self.forgotten.push(name.to_owned());
    }
    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        self.meshes.insert(name.to_owned(), mesh.is_some());
    }
    fn set_map(&mut self, name: &str, kind: MapKind, map: Option<ModelMap>) {
        self.maps.insert((name.to_owned(), kind), map.is_some());
    }
    fn render(&mut self, _: &Frame) -> Presented {
        Presented::Yes
    }
    fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
        Err(RenderError::Capture("not drawn".into()))
    }
    fn description(&self) -> String {
        "models".into()
    }
}

const MESH: &[u8] =
    b"version 1.00\n1\n[0,0,0][0,0,1][0,0,0][2,0,0][0,0,1][1,0,0][0,2,0][0,0,1][0,1,0]";

#[test]
fn a_mesh_and_the_images_over_it_come_and_one_that_cannot_is_told() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let content = |name: &str| Value::Content(Some(name.into()));
    for (mesh, paint) in [("mesh", "paint"), ("mesh", "gone"), ("damaged", "paint")] {
        let part = model.create("MeshPart").unwrap();
        model.set_parent(part, Some(workspace)).unwrap();
        model
            .set_unchecked(part, "MeshContent", content(mesh))
            .unwrap();
        let look = model.create("SurfaceAppearance").unwrap();
        model.set_parent(look, Some(part)).unwrap();
        model
            .set_unchecked(look, "ColorMapContent", content(paint))
            .unwrap();
        // One image wanted as two things.
        model
            .set_unchecked(look, "RoughnessMapContent", content("paint"))
            .unwrap();
    }
    let blocks = blocks(&model);
    let paint = image::encode_png(2, 2, &[200; 16]).unwrap();

    for elsewhere in [false, true] {
        let mut pack = PackBuilder::new();
        pack.add("mesh", Kind::Mesh, MESH.to_vec());
        pack.add("damaged", Kind::Mesh, MESH[..40].to_vec());
        pack.add("paint", Kind::Image, paint.clone());
        let mut fetch = MemoryFetch::new();
        fetch.insert_folder("pack", pack.build("test", Sides::CLIENT).unwrap().folder());
        let mut feed = ImageFeed::new(Loader::new(
            Box::new(fetch),
            Location::Folder("pack".into()),
        ));
        if elsewhere {
            let run = |work: Box<dyn FnOnce() + Send>| {
                std::thread::spawn(work);
            };
            feed.set_runner(Box::new(run), 1);
        }
        let mut warnings = Vec::new();
        feed.want_models(&blocks);
        for turn in 0..1000 {
            feed.want_models(&blocks);
            warnings.extend(feed.poll(f64::from(turn)));
            if feed.pending() == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        warnings.sort();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].starts_with("cannot load the image `gone`"));
        assert!(warnings[1].starts_with("cannot load the mesh `damaged`"));
        let mut told = Models::default();
        feed.deliver(&mut told);
        assert_eq!(
            told.meshes,
            HashMap::from([("mesh".into(), true), ("damaged".into(), false)])
        );
        let map = |name: &str, kind| (name.to_owned(), kind);
        assert_eq!(
            told.maps,
            HashMap::from([
                (map("paint", MapKind::Over), true),
                (map("paint", MapKind::Grey), true),
                (map("gone", MapKind::Over), false),
            ])
        );
    }
}

#[test]
fn a_mesh_the_game_makes_is_read_from_its_tree_and_let_go_with_it() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let made = Made::of(&model);
    let name = made.add(MESH.to_vec());
    let part = model.create("MeshPart").unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    let content = Value::Content(Some(name.clone()));
    model.set_unchecked(part, "MeshContent", content).unwrap();

    let loader = placewright_assets::built_in("test", Side::Client).unwrap();
    let mut feed = ImageFeed::new(loader);
    let told = |feed: &mut ImageFeed| {
        feed.follow(&model);
        feed.want_models(&blocks(&model));
        assert!(feed.poll(0.0).is_empty());
        let mut told = Models::default();
        feed.deliver(&mut told);
        (told.meshes.contains_key(&*name), told.forgotten.len())
    };
    assert_eq!(told(&mut feed), (true, 0));
    assert_eq!(told(&mut feed), (false, 0), "it is given once");
    // Made anew under its name, it is given again.
    made.put(&name, MESH.into(), true);
    assert_eq!(told(&mut feed), (true, 0));
    made.remove(&name);
    assert_eq!(told(&mut feed), (false, 1));
    assert_eq!(told(&mut feed), (false, 0));
}

/// A part with a decal, and a mesh with a texture, each showing the image of a name.
fn showing(name: &str) -> DataModel {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create("Part").unwrap();
    decal(&mut model, part, name);
    let mesh = model.create("MeshPart").unwrap();
    for (property, of) in [("MeshContent", "mesh"), ("TextureContent", name)] {
        let content = Value::Content(Some(of.into()));
        model.set_unchecked(mesh, property, content).unwrap();
    }
    for one in [part, mesh] {
        model.set_parent(one, Some(workspace)).unwrap();
    }
    model
}

fn drawn(feed: &mut ImageFeed, model: &DataModel) -> Models {
    feed.follow(model);
    let blocks = blocks(model);
    feed.want(&blocks, &lighting(model));
    feed.want_models(&blocks);
    feed.poll(0.0);
    let mut told = Models::default();
    // With no budget at all.
    feed.deliver_within(&mut told, &mut || false);
    told
}

#[test]
fn an_image_a_script_draws_on_is_given_whole_and_then_by_what_changed() {
    let model = showing("placewright://made/drawn/1");
    let canvas = Rc::new(Canvas::new([512, 512], vec![255; 512 * 512 * 4]).unwrap());
    let made = Made::of(&model);
    let name = made.keep_canvas(Rc::clone(&canvas), model.root());
    assert_eq!(&*name, "placewright://made/drawn/1");
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    let kinds = [None, Some(MapKind::Over)].map(|kind| (name.to_string(), kind));

    let first = drawn(&mut feed, &model);
    for kind in &kinds {
        assert!(first.patched[kind] > 512 * 512 * 4, "{kind:?}");
    }
    assert_eq!(feed.size_of(&name), Some([512, 512]));
    assert!(drawn(&mut feed, &model).patched.is_empty());

    let area = Area {
        at: [100, 40],
        size: [8, 8],
    };
    canvas.change(&[area], |_| {});
    let next = drawn(&mut feed, &model);
    for kind in &kinds {
        assert!((1..2000).contains(&next.patched[kind]), "{kind:?}");
    }

    made.remove(&name);
    let gone = drawn(&mut feed, &model);
    assert!(gone.patched.is_empty() && gone.forgotten.is_empty());
    let mut told = Models::default();
    feed.deliver(&mut told);
    assert_eq!(told.forgotten, [name.to_string()]);
    assert_eq!(feed.size_of(&name), None);
}

#[test]
fn an_image_the_sky_shows_is_given_whole_each_time() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let place = model.create_service("Lighting").unwrap();
    let canvas = Rc::new(Canvas::new([8, 8], vec![255; 256]).unwrap());
    let name = Made::of(&model).keep_canvas(Rc::clone(&canvas), model.root());
    let sky = model.create("Sky").unwrap();
    let content = Value::Content(Some(name.clone()));
    model
        .set_unchecked(sky, "SkyboxUpContent", content)
        .unwrap();
    model.set_parent(sky, Some(place)).unwrap();
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    for _ in 0..2 {
        let told = drawn(&mut feed, &model);
        assert_eq!(told.images, [name.to_string()]);
        assert!(told.patched.is_empty());
        canvas.change(&[canvas.area()], |_| {});
    }
}

#[test]
fn an_image_the_game_made_is_read_from_its_tree() {
    let bytes = image::encode_png(2, 2, &[200; 16]).unwrap();
    let name = {
        let model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        Made::of(&model).add(bytes.clone())
    };
    let model = showing(&name);
    let made = Made::of(&model);
    made.add(bytes);
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    drawn(&mut feed, &model);
    let mut told = Models::default();
    feed.deliver(&mut told);
    assert_eq!(told.images, [name.to_string()]);
    assert!(told.maps[&(name.to_string(), MapKind::Over)]);
    assert_eq!(feed.size_of(&name), Some([2, 2]));
}

#[test]
fn the_picture_a_video_shows_is_given_each_time_it_is_another() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let frame = model.create("VideoFrame").unwrap();
    let mut feed = ImageFeed::new(placewright_assets::built_in("test", Side::Client).unwrap());
    let shown = Pictures::of(&model);
    let name = placewright_core::video::name_of(frame).to_string();
    let key = (name.clone(), None);
    assert!(drawn(&mut feed, &model).patched.is_empty());
    for _ in 0..2 {
        shown.put(frame, [4, 2], vec![255; 32]);
        // Itself, and copies of 2 by 1 and of one pixel.
        assert_eq!(drawn(&mut feed, &model).patched[&key], (8 + 2 + 1) * 4);
        assert!(drawn(&mut feed, &model).patched.is_empty());
    }
    shown.put(frame, [2, 2], vec![255; 16]);
    assert_eq!(drawn(&mut feed, &model).patched[&key], (4 + 1) * 4);
    shown.remove(frame);
    assert_eq!(drawn(&mut feed, &model).forgotten, [name]);
}
