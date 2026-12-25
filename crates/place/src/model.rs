//! A model of the game's own, by its asset id: a model file read, and written as a pack
//! holds it, with every instance it has.

use std::rc::Rc;

use placewright_classdata::attributes;
use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_replication::snapshot;
use placewright_rig::{find_animation, graph};

use crate::{load_model, make_unions, Error, Report, Unions};

/// What holds a model's instances in the tree it is read into and in a pack: a folder in
/// this service.
const HOLDER: &str = "ReplicatedStorage";

/// A model file, read. What it holds at its top is in [`ModelFile::holder`], in a tree of
/// its own.
pub struct ModelFile {
    pub model: DataModel,
    /// The folder that holds what the file does.
    pub holder: InstanceId,
    pub report: Report,
}

/// What a model file that is used as something else has of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StandsFor {
    /// The image its decal, shirt, trousers or T-shirt shows.
    Image(Rc<str>),
    /// The animation its `Animation` plays.
    Animation(Rc<str>),
}

impl ModelFile {
    /// Reads a model file, binary or XML.
    pub fn open(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<ModelFile, Error> {
        let (mut model, holder, report) = load_model(bytes, classes)?;
        let service = model.create_service(HOLDER)?;
        model.set_parent(holder, Some(service))?;
        model.take_pending();
        Ok(ModelFile {
            model,
            holder,
            report,
        })
    }

    /// The instances at the file's top, in its order.
    pub fn top(&self) -> Vec<InstanceId> {
        self.model.children(self.holder).unwrap_or_default()
    }

    /// Whether the file is an animation, saved by itself: one at its top, and not one that
    /// lies somewhere in a model.
    pub fn is_animation(&self) -> bool {
        find_animation(&self.model, self.holder).is_some_and(|found| self.top().contains(&found))
    }

    /// Whether there is an animation anywhere in it.
    pub fn has_animation(&self) -> bool {
        find_animation(&self.model, self.holder).is_some()
    }

    /// The image or the animation the file names in place of being one: a decal's asset is
    /// a model file with a `Decal` in it, and the image is another asset.
    pub fn stands_for(&self, image: bool) -> Option<StandsFor> {
        const IMAGES: [(&str, &str); 4] = [
            ("Decal", "TextureContent"),
            ("Shirt", "ShirtTemplateContent"),
            ("Pants", "PantsTemplateContent"),
            ("ShirtGraphic", "TextureContent"),
        ];
        let all = self.model.descendants(self.holder).unwrap_or_default();
        all.into_iter().find_map(|id| {
            let of = self.model.read(id);
            if !image {
                let clip = of.is("Animation").then(|| of.content("AnimationContent"));
                return clip.flatten().map(StandsFor::Animation);
            }
            let (_, property) = IMAGES.iter().find(|(class, _)| of.is(class))?;
            of.content(property).map(StandsFor::Image)
        })
    }

    /// The ids of the animations that the graphs in it play.
    pub fn clips(&self) -> Vec<Rc<str>> {
        let named = graph::clips_named(&self.model, self.model.root(), &attributes).into_iter();
        named.map(|(_, id)| id).collect()
    }

    /// Makes its unions into meshes, as [`make_unions`] does a place's.
    pub fn make_unions(&mut self, asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> Unions {
        make_unions(&mut self.model, asset)
    }

    /// The model as a pack holds it: the frames of its tree, as a baked place's are.
    /// `placewright_simulation::models` reads it.
    pub fn write(&mut self) -> Result<Vec<u8>, String> {
        let encode_other = Some(placewright_classdata::wire::encode_other as _);
        snapshot::write_whole(&mut self.model, encode_other).map_err(|why| why.to_string())
    }
}
