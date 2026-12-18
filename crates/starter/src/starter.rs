//! What a player gets on joining, and a character on spawning.
//!
//! When a player joins and when a character spawns is the server's business; this
//! module is told the player and does the rest by listening to it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::{DataModel, Error, InstanceId, Listener, Signal, Value};

use crate::defaults::is_default;

/// Which children of a starter container are copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    /// Every child.
    All,
    /// The default scripts alone.
    Defaults,
}

/// The properties a joining player takes from `StarterPlayer`: the name there, and
/// the name on the `Player`.
pub const PLAYER_SETTINGS: [(&str, &str); 7] = [
    ("CameraMaxZoomDistance", "CameraMaxZoomDistance"),
    ("CameraMinZoomDistance", "CameraMinZoomDistance"),
    ("CameraMode", "CameraMode"),
    ("DevCameraOcclusionMode", "DevCameraOcclusionMode"),
    ("DevComputerCameraMovementMode", "DevComputerCameraMode"),
    ("DevComputerMovementMode", "DevComputerMovementMode"),
    ("EnableMouseLockOption", "DevEnableMouseLock"),
];

/// Copies an instance and everything under it. The copy has no parent. A reference
/// from inside the subtree to an instance inside it points at that instance's copy.
fn clone_tree(model: &mut DataModel, source: InstanceId) -> Result<InstanceId, Error> {
    let mut originals = vec![source];
    originals.extend(model.descendants(source)?);
    let mut copies = BTreeMap::new();
    for &original in &originals {
        let class = model.class_name(original)?;
        let copy = model.create_unchecked(&class)?;
        let name = model.name(original)?;
        model.set(copy, "Name", Value::String(name))?;
        copies.insert(original, copy);
    }
    for &original in &originals {
        let properties: Vec<(String, Value)> = model
            .properties(original)?
            .map(|(name, value)| (name.to_owned(), value.clone()))
            .collect();
        for (name, value) in properties {
            let value = match value {
                Value::Instance(Some(target)) => {
                    Value::Instance(Some(copies.get(&target).copied().unwrap_or(target)))
                }
                other => other,
            };
            model.set_unchecked(copies[&original], &name, value)?;
        }
    }
    for original in originals.iter().skip(1) {
        let parent = model.parent(*original)?.and_then(|p| copies.get(&p));
        model.set_parent(copies[original], parent.copied())?;
    }
    Ok(copies[&source])
}

/// The child of `StarterPlayer` whose class is exactly `class`.
fn starter_container(model: &DataModel, class: &str) -> Option<InstanceId> {
    let starter_player = model.service("StarterPlayer")?;
    let children = model.children(starter_player).ok()?;
    children
        .into_iter()
        .find(|&child| model.class_name(child).is_ok_and(|name| &*name == class))
}

/// Copies each child of `from` into `to`, in order. A child is left out if `to`
/// already holds one of its name and class, so copying twice adds nothing.
fn copy_children(
    model: &mut DataModel,
    from: InstanceId,
    to: InstanceId,
    which: Which,
) -> Result<usize, Error> {
    let mut copied = 0;
    for child in model.children(from)? {
        if which == Which::Defaults && !is_default(model, child) {
            continue;
        }
        let name = model.name(child)?;
        let class = model.class_name(child)?;
        let present = model.children(to)?.into_iter().any(|other| {
            model.name(other).is_ok_and(|n| n == name)
                && model.class_name(other).is_ok_and(|c| c == class)
        });
        if present {
            continue;
        }
        let copy = clone_tree(model, child)?;
        model.set_parent(copy, Some(to))?;
        copied += 1;
    }
    Ok(copied)
}

/// Gives the player the camera and control settings of `StarterPlayer`; see
/// [`PLAYER_SETTINGS`]. A place with no `StarterPlayer` gives the class defaults.
pub fn copy_player_settings(model: &mut DataModel, player: InstanceId) -> Result<(), Error> {
    let starter_player = model.create_service("StarterPlayer")?;
    for (from, to) in PLAYER_SETTINGS {
        match model.get(starter_player, from) {
            Ok(Value::Nil) | Err(_) => {}
            Ok(value) => model.set(player, to, value)?,
        }
    }
    Ok(())
}

/// The player's `PlayerScripts`, made if it has none.
pub fn player_scripts(model: &mut DataModel, player: InstanceId) -> Result<InstanceId, Error> {
    if let Some(found) = model.find_first_child_of_class(player, "PlayerScripts")? {
        return Ok(found);
    }
    let made = model.create_unchecked("PlayerScripts")?;
    model.set(made, "Name", Value::string("PlayerScripts"))?;
    model.set_parent(made, Some(player))?;
    Ok(made)
}

/// Copies the children of `StarterPlayerScripts` into the player's `PlayerScripts`.
/// Returns how many were copied.
pub fn copy_player_scripts(model: &mut DataModel, player: InstanceId) -> Result<usize, Error> {
    player_scripts_of(model, player, Which::All)
}

fn player_scripts_of(
    model: &mut DataModel,
    player: InstanceId,
    which: Which,
) -> Result<usize, Error> {
    let to = player_scripts(model, player)?;
    match starter_container(model, "StarterPlayerScripts") {
        Some(from) => copy_children(model, from, to, which),
        None => Ok(0),
    }
}

/// Copies the children of `StarterCharacterScripts` into a character. Returns how
/// many were copied.
pub fn copy_character_scripts(
    model: &mut DataModel,
    character: InstanceId,
) -> Result<usize, Error> {
    character_scripts_of(model, character, Which::All)
}

fn character_scripts_of(
    model: &mut DataModel,
    character: InstanceId,
    which: Which,
) -> Result<usize, Error> {
    match starter_container(model, "StarterCharacterScripts") {
        Some(from) => copy_children(model, from, character, which),
        None => Ok(0),
    }
}

fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    match model.get(player, "Character") {
        Ok(Value::Instance(character)) => character,
        _ => None,
    }
}

/// Does everything a joining player needs from the starter containers, now and for
/// as long as the player lasts:
///
/// 1. the player takes the settings of `StarterPlayer`;
/// 2. the scripts of `StarterPlayerScripts` are copied into its `PlayerScripts`;
/// 3. the scripts of `StarterCharacterScripts` are copied into its character, if it
///    has one, and into every later one: whenever the player's `CharacterAdded`
///    fires or its `Character` property changes.
///
/// Whoever decides the tree calls it once for each player, after the player is in the
/// tree and before its client scripts start: a game server, or a host with one tree
/// for everything. The listeners run when the host delivers the tree's events, as
/// every listener does.
pub fn attach(model: &Rc<RefCell<DataModel>>, player: InstanceId) -> Result<(), Error> {
    copy_player_settings(&mut model.borrow_mut(), player)?;
    attach_scripts(model, player, Which::All)
}

/// As [`attach`], for a tree that is a copy of a game server's, which a client
/// holds. The server gave the player its settings and its copies of the place's own
/// starter scripts, and they arrive with the rest of the tree. The
/// [default scripts](crate::defaults) are the one thing it does not send, so here
/// they alone are copied: into the player's `PlayerScripts`, and into its character
/// and every later one.
pub fn attach_defaults(model: &Rc<RefCell<DataModel>>, player: InstanceId) -> Result<(), Error> {
    attach_scripts(model, player, Which::Defaults)
}

fn attach_scripts(
    model: &Rc<RefCell<DataModel>>,
    player: InstanceId,
    which: Which,
) -> Result<(), Error> {
    let mut tree = model.borrow_mut();
    player_scripts_of(&mut tree, player, which)?;
    if let Some(character) = character_of(&tree, player) {
        character_scripts_of(&mut tree, character, which)?;
    }

    let weak = Rc::downgrade(model);
    let new_character: Listener = Rc::new(move |_: &[Value]| {
        let Some(model) = weak.upgrade() else {
            return;
        };
        let mut tree = model.borrow_mut();
        if let Some(character) = character_of(&tree, player) {
            // A character that is already gone has nothing to copy into.
            let _ = character_scripts_of(&mut tree, character, which);
        }
    });
    for signal in [
        Signal::named("CharacterAdded"),
        Signal::property_changed("Character"),
    ] {
        tree.connect(player, signal, new_character.clone())?;
    }
    Ok(())
}
