//! The editor's own tools. Each is put in the lists through [`Adding`] and works by what
//! [`State`] has for anyone: nothing here has a way in of its own.

mod actions;
mod arrange;
mod assets;
mod build;
mod explorer;
mod fields;
mod output;
mod owner;
mod play;
mod preferences;
mod properties;
mod select;

use std::rc::Rc;

use crate::registry::{Adding, Panel, Side};

/// Puts all of them in the lists.
pub fn add(to: &mut Adding<'_>) -> Result<(), String> {
    actions::add(to)?;
    arrange::add(to)?;
    select::add(to)?;
    build::add(to)?;
    actions::tools(to)?;
    fields::add(to)?;
    preferences::add(to)?;
    play::add(to)?;
    to.panel(Panel {
        id: "explorer".to_owned(),
        name: "Explorer".to_owned(),
        side: Side::Left,
        size: 270.0,
        draw: Rc::new(explorer::show),
    })?;
    to.panel(Panel {
        id: "properties".to_owned(),
        name: "Properties".to_owned(),
        side: Side::Right,
        size: 310.0,
        draw: Rc::new(properties::show),
    })?;
    to.panel(Panel {
        id: "output".to_owned(),
        name: "Output".to_owned(),
        side: Side::Below,
        size: 130.0,
        draw: Rc::new(output::show),
    })?;
    assets::add(to)
}
