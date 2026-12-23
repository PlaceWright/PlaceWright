//! Reads the `Highlight`s of the tree, and which parts each one marks.

use std::collections::HashMap;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Color, Highlight, MOST_HIGHLIGHTS};

use crate::{color, number};

/// The highlights that show, with what each marks out: a part, or a model with every
/// part in it, however deep.
#[derive(Default)]
pub(crate) struct Highlights {
    list: Vec<Highlight>,
    /// Which of them marks a part or a model out.
    by_adornee: HashMap<InstanceId, usize>,
}

impl Highlights {
    /// Finds them without walking the tree, so a place with none pays nothing.
    ///
    /// Only the first [`MOST_HIGHLIGHTS`] made count, those switched off among them, as
    /// the public documentation says. One counts wherever it is in the tree. Of two that
    /// mark the same thing, the one made last shows.
    pub fn read(model: &DataModel) -> Highlights {
        let mut found = Highlights::default();
        let in_tree = |id: &InstanceId| model.is_descendant_of(*id, model.root()) == Ok(true);
        let all = model.instances_of("Highlight").filter(in_tree);
        for id in all.take(MOST_HIGHLIGHTS) {
            if model.get(id, "Enabled") == Ok(Value::Bool(false)) {
                continue;
            }
            let Some(adornee) = adornee(model, id) else {
                continue;
            };
            let at = found.list.len();
            found.list.push(Highlight {
                fill: color(model, id, "FillColor").unwrap_or(Color::new(1.0, 0.0, 0.0)),
                fill_transparency: number(model, id, "FillTransparency").unwrap_or(0.5),
                outline: color(model, id, "OutlineColor").unwrap_or(Color::WHITE),
                outline_transparency: number(model, id, "OutlineTransparency").unwrap_or(0.0),
                on_top: on_top(model, id),
                inside: None,
                blocks: Vec::new(),
            });
            found.by_adornee.insert(adornee, at);
        }
        let inside: Vec<_> = found
            .by_adornee
            .iter()
            .map(|(adornee, at)| (*at, model.parent(*adornee).ok().flatten()))
            .map(|(at, parent)| (at, found.round(model, parent)))
            .collect();
        for (at, outer) in inside {
            found.list[at].inside = outer;
        }
        found
    }

    /// The highlight of the model nearest round what is in `parent`.
    fn round(&self, model: &DataModel, parent: Option<InstanceId>) -> Option<usize> {
        let mut next = parent;
        while let Some(id) = next {
            // A part marks itself alone, not what is in it.
            if let Some(at) = self.by_adornee.get(&id).filter(|_| is_model(model, id)) {
                return Some(*at);
            }
            next = model.parent(id).ok()?;
        }
        None
    }

    /// Notes that `part` is drawn as the picture's block number `block`.
    pub fn note(&mut self, model: &DataModel, part: InstanceId, block: usize) {
        if self.list.is_empty() {
            return;
        }
        let own = self.by_adornee.get(&part).copied();
        let marks = own.or_else(|| self.round(model, model.parent(part).ok()?));
        if let Some(at) = marks {
            self.list[at].blocks.push(block);
        }
    }

    pub fn into_list(self) -> Vec<Highlight> {
        self.list
    }
}

fn is_model(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, "Model") == Ok(true)
}

/// What a highlight marks out: its `Adornee`, or what it is in where it has none, if
/// that is a part or a model. The whole `Workspace` is a model by class, and is not
/// marked out.
fn adornee(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let adornee = match model.get(id, "Adornee") {
        Ok(Value::Instance(Some(adornee))) => adornee,
        _ => model.parent(id).ok()??,
    };
    let is = |class: &str| model.is_a(adornee, class) == Ok(true);
    ((is("Model") && !is("WorldRoot")) || is("BasePart")).then_some(adornee)
}

fn on_top(model: &DataModel, id: InstanceId) -> bool {
    let Ok(Value::Enum(item)) = model.get(id, "DepthMode") else {
        return true;
    };
    let item = model.class_db().enum_item("HighlightDepthMode", item.value);
    item.is_none_or(|item| &*item.name != "Occluded")
}
