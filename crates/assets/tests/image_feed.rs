//! A renderer is fed the images its pictures name, from the pack, exactly as drawn.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::Side;
use placewright_render::{Frame, Image, Presented, RenderError, Renderer};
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

#[test]
fn the_images_a_picture_names_come_from_the_pack_as_they_were_drawn() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create("Part").unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    decal(&mut model, part, placeholders::GRID);
    decal(&mut model, part, avatar::FACE);
    decal(&mut model, part, "rbxassetid://404");

    let loader = placewright_assets::built_in("test", Side::Client).unwrap();
    let mut feed = ImageFeed::new(loader);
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
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create("Part").unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
    decal(&mut model, part, placeholders::GRID);
    decal(&mut model, part, avatar::FACE);
    decal(&mut model, part, "rbxassetid://404");

    let loader = placewright_assets::built_in("test", Side::Client).unwrap();
    let mut feed = ImageFeed::new(loader);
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
