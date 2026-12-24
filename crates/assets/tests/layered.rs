//! A renderer is fed the meshes that layered clothing is fitted as.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::made::Made;
use placewright_core::{DataModel, Value};
use placewright_render::{Frame, Image, ModelMesh, Presented, RenderError, Renderer};
use placewright_scene::blocks;
use placewright_scene::images::ImageFeed;
use placewright_testkit::clothes::{body, dress, files, wardrobe};

/// Which meshes a renderer holds, and how often it was given each.
#[derive(Default)]
struct Held(HashMap<String, usize>);

impl Renderer for Held {
    fn resize(&mut self, _: u32, _: u32) {}
    fn set_image(&mut self, _: &str, _: &Image) {}
    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        if mesh.is_some() {
            *self.0.entry(name.to_owned()).or_default() += 1;
        } else {
            self.0.remove(name);
        }
    }
    fn render(&mut self, _: &Frame) -> Presented {
        Presented::Yes
    }
    fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
        Err(RenderError::Capture("not drawn".into()))
    }
    fn description(&self) -> String {
        "held".into()
    }
}

impl Held {
    fn fitted(&self) -> Vec<&String> {
        let names = self.0.keys();
        names.filter(|name| name.starts_with("fit:")).collect()
    }
}

/// Runs frames until all has come. Gives the mesh the garment is then drawn as.
fn settle(model: &DataModel, feed: &mut ImageFeed, held: &mut Held) -> Rc<str> {
    let mut quiet = 0;
    for turn in 0..2000 {
        let blocks = blocks(model);
        feed.follow(model);
        feed.want_models(&blocks);
        assert_eq!(feed.poll(f64::from(turn)), Vec::<String>::new());
        feed.deliver(held);
        quiet = if feed.pending() == 0 { quiet + 1 } else { 0 };
        if quiet == 3 {
            return blocks[2].model.as_ref().unwrap().mesh.clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the meshes never came");
}

#[test]
fn a_garment_is_fetched_fitted_and_given_and_the_one_before_let_go() {
    for elsewhere in [false, true] {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let body = body(&mut model, workspace, 1.5);
        let (_, layer) = dress(&mut model, body, 1);
        let (mut feed, mut held) = (ImageFeed::new(wardrobe()), Held::default());
        if elsewhere {
            let run = |work: Box<dyn FnOnce() + Send>| {
                std::thread::spawn(work);
            };
            feed.set_runner(Box::new(run), 2);
        }
        let first = settle(&model, &mut feed, &mut held);
        assert_eq!(held.fitted(), [&first.to_string()]);
        model.set(layer, "Puffiness", Value::Number(0.5)).unwrap();
        let second = settle(&model, &mut feed, &mut held);
        assert_ne!(first, second);
        assert_eq!(held.fitted(), [&second.to_string()]);

        // A cage the running game makes, which a script then changes.
        let made = Made::of(&model);
        let outer = |files: Vec<(&str, Vec<u8>)>, name: &str| {
            let mut files = files.into_iter();
            files.find(|(of, _)| *of == name).unwrap().1
        };
        let cage = made.add(outer(files(), "outer"));
        let content = Value::Content(Some(cage.clone()));
        model
            .set_unchecked(layer, "CageMeshContent", content)
            .unwrap();
        let third = settle(&model, &mut feed, &mut held);
        assert_eq!(held.0[&*third], 1);
        made.put(&cage, outer(files(), "cloth").into(), true);
        assert_eq!(settle(&model, &mut feed, &mut held), third);
        assert_eq!(held.0[&*third], 2, "it was not fitted again");

        model.destroy(body).unwrap();
        blocks(&model);
        feed.follow(&model);
        feed.deliver(&mut held);
        assert!(held.fitted().is_empty());
    }
}
