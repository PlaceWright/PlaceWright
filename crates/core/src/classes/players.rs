//! Finding players in the tree, and the handle of what a character holds or wears.

use crate::{DataModel, InstanceId};

/// Each `Player` in `Players`, in the order they came.
pub fn all(model: &DataModel) -> Vec<InstanceId> {
    let players = model.service("Players");
    let mut all = players
        .and_then(|players| model.children(players).ok())
        .unwrap_or_default();
    all.retain(|id| model.is_a(*id, "Player") == Ok(true));
    all
}

/// `Players.LocalPlayer`, if the tree has one.
pub fn local_player(model: &DataModel) -> Option<InstanceId> {
    model
        .read(model.service("Players")?)
        .instance("LocalPlayer")
}

/// The `Player` whose `Character` is that instance, if any.
pub fn player_of(model: &DataModel, character: InstanceId) -> Option<InstanceId> {
    all(model)
        .into_iter()
        .find(|player| model.read(*player).instance("Character") == Some(character))
}

/// The name of the part a `Tool` or an `Accessory` is held by.
pub const HANDLE: &str = "Handle";

/// The part a `Tool` or an `Accessory` is held by: its first child called [`HANDLE`], if
/// that is a part.
pub fn handle_of(model: &DataModel, held: InstanceId) -> Option<InstanceId> {
    let handle = model.find_first_child(held, HANDLE).ok()??;
    (model.is_a(handle, "BasePart") == Ok(true)).then_some(handle)
}
