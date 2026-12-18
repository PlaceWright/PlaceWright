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
