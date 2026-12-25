//! What stands in for the models a client of a streaming place does not have, so that they
//! show from afar: their largest parts, each as its bare shape in its colour. A model asks
//! for it with its `LevelOfDetail`, a player's character with `Workspace.EnableSLIMAvatars`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::streaming::DistantPart;
use placewright_core::{DataModel, InstanceId};

use crate::messages::message::{ToClient, MAX_DISTANT};
use crate::messages::wire::NetId;
use crate::server_end::server::Replicator;
use crate::server_end::view::ClientView;

/// How often the models are looked at, in seconds. **Proposed.**
const EVERY: f64 = 1.0;

/// The most models a client is told of in one turn. **Proposed.**
const TOLD_PER_TURN: usize = 4;

/// The parts that stand for a model, each with its name.
type Parts = Rc<Vec<(NetId, DistantPart)>>;

/// What stands for each model, as last looked at.
#[derive(Debug, Default)]
pub(crate) struct Distant {
    looked: Option<f64>,
    models: HashMap<NetId, Parts>,
}

/// What a client was told stands for each model.
pub(crate) type Told = HashMap<NetId, Parts>;

/// The models that show from afar, the outer of two before the inner.
fn models(model: &DataModel) -> Vec<InstanceId> {
    let Some(workspace) = model.service("Workspace") else {
        return Vec::new();
    };
    let shows = |id: &InstanceId| {
        let level = model.read(*id).item_name("LevelOfDetail");
        matches!(level.as_deref(), Some("StreamingMesh" | "SLIM"))
    };
    let mut found: Vec<InstanceId> = model.instances_of("Model").filter(shows).collect();
    if model.read(workspace).flag("EnableSLIMAvatars", false) {
        let players = model.instances_of("Player");
        found.extend(players.filter_map(|player| model.read(player).instance("Character")));
    }
    let depth = |id: InstanceId| {
        let up = |id: &InstanceId| model.parent(*id).ok().flatten();
        std::iter::successors(Some(id), up).count()
    };
    found.retain(|id| model.is_descendant_of(*id, workspace) == Ok(true));
    found.sort_by_key(|id| (depth(*id), *id));
    found.dedup();
    found
}

fn part_of(model: &DataModel, id: InstanceId) -> Option<DistantPart> {
    let read = model.read(id);
    let is_part = read.is("BasePart") && !read.is("Terrain");
    if !is_part || read.number_or_infinite("Transparency", 0.0) >= 1.0 {
        return None;
    }
    let shape = PartShape::of(model, id);
    Some(DistantPart {
        cframe: read.cframe("CFrame")?,
        size: shape.extent(read.vector("Size")?),
        shape,
        color: read.color("Color", [1.0; 3]),
    })
}

impl Replicator {
    /// Looks at the models that show from afar, now and then.
    pub(super) fn look_at_distant(&mut self, model: &DataModel, now: f64) {
        let looked = self.distant.looked;
        if looked.is_some_and(|looked| now - looked < EVERY) {
            return;
        }
        self.distant.looked = Some(now);
        let mut before = std::mem::take(&mut self.distant.models);
        let mut seen = HashSet::new();
        for id in models(model) {
            let under = model.descendants(id).unwrap_or_default();
            let mut parts: Vec<(InstanceId, DistantPart)> = under
                .into_iter()
                .filter(|part| seen.insert(*part))
                .filter_map(|part| Some((part, part_of(model, part)?)))
                .collect();
            let volume = |part: &DistantPart| part.size.iter().product::<f32>();
            parts.sort_by(|a, b| volume(&b.1).total_cmp(&volume(&a.1)).then(a.0.cmp(&b.0)));
            parts.truncate(MAX_DISTANT);
            let name = self.name(id);
            let parts: Vec<(NetId, DistantPart)> = parts
                .into_iter()
                .map(|(id, part)| (self.name(id), part))
                .collect();
            let parts = match before.remove(&name) {
                Some(kept) if *kept == parts => kept,
                _ => Rc::new(parts),
            };
            if !parts.is_empty() {
                self.distant.models.insert(name, parts);
            }
        }
    }

    /// Tells a client what stands for the models whose stand-ins changed.
    pub(super) fn distant_for(&self, view: &mut ClientView, messages: &mut Vec<ToClient>) {
        let models = &self.distant.models;
        let told = &mut view.distant;
        let gone: Vec<NetId> = (told.keys().copied())
            .filter(|name| !models.contains_key(name))
            .collect();
        for model in gone {
            told.remove(&model);
            let parts = Vec::new();
            messages.push(ToClient::Distant { model, parts });
        }
        let mut new: Vec<NetId> = models
            .iter()
            .filter(|(name, parts)| !told.get(name).is_some_and(|told| Rc::ptr_eq(told, parts)))
            .map(|(name, _)| *name)
            .collect();
        // One never told of comes before one that only changed.
        new.sort_unstable_by_key(|name| (told.contains_key(name), name.0));
        for model in new.into_iter().take(TOLD_PER_TURN) {
            let parts = Rc::clone(&models[&model]);
            told.insert(model, Rc::clone(&parts));
            let parts = parts.to_vec();
            messages.push(ToClient::Distant { model, parts });
        }
    }
}
