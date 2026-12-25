//! What scripts ask of the interface, and what they settle of it, beyond where things
//! are: a property with its style, a layout's own order, and how a canvas moves.

use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Reader, Value};

use crate::sheets::made_by;
use crate::Gui;

/// A property as a style and the tree have it, by the name scripts know it by.
pub(crate) fn property_of(
    read: Reader<'_>,
    class: &str,
    model: &DataModel,
    name: &str,
) -> Option<Value> {
    let classes = model.class_db();
    match classes
        .link(class, name)
        .and_then(|link| Some((link, link.view(name)?)))
    {
        Some((link, view)) => read.value(&link.stored).map(|value| (view.get)(&value)),
        None => match classes.spread(class, name) {
            Some(spread) => read.value(spread.over.first()?),
            None => read.value(name),
        },
    }
}

impl Gui {
    /// What a property of a component that is there only in the style of an object is:
    /// `GetStyled` with a selector such as `::UICorner`. Fails with why there is none.
    pub fn styled_part(
        &self,
        model: &DataModel,
        id: InstanceId,
        selector: &str,
        property: &str,
    ) -> Result<Option<Value>, String> {
        let dress = self.tree.find(id).map(|index| &self.tree.get(index).dress);
        let bare = dress.is_none_or(|dress| dress.made.is_empty() && dress.own.values.is_empty());
        let Some(dress) = dress.filter(|_| !bare) else {
            return Err(format!(
                "Instance has no active styles, cannot resolve selector '{selector}'"
            ));
        };
        let made = made_by(dress, selector)?;
        let class = made.own.class.clone().unwrap_or_default();
        let read = model.read_styled(id, &made.own);
        Ok(property_of(read, &class, model, property))
    }

    /// The objects whose style says something else of them since the last call, with the
    /// stored names of the properties it does so of. A name is empty where it is the
    /// components of the style that differ.
    pub fn take_restyled(&mut self) -> Vec<(InstanceId, BTreeSet<Rc<str>>)> {
        std::mem::take(&mut self.tree.restyled)
    }

    /// The order a script puts the objects of a layout in, for one whose `SortOrder` is
    /// `Custom`. Those it leaves out come after the rest.
    pub fn set_order(&mut self, layout: InstanceId, order: Vec<InstanceId>) {
        let known = &mut self.tree.orders;
        if known.get(&layout) == Some(&order) {
            return;
        }
        known.insert(layout, order);
        let owner = self.tree.find(layout).and_then(|at| self.tree.owner(at));
        if let Some(owner) = owner {
            self.tree.disturb(owner);
        }
    }

    /// How fast a scrolling frame's canvas goes on by itself, in pixels a second.
    pub fn scroll_velocity(&self, frame: InstanceId) -> [f32; 2] {
        self.tree
            .find(frame)
            .map_or([0.0; 2], |_| self.input.canvas_speed(frame))
    }

    /// Leaves a scrolling frame's canvas where it has come to.
    pub fn rest_scroll(&mut self, frame: InstanceId) {
        self.input.rest_canvas(frame);
    }
}
