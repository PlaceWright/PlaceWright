//! What a player gets on joining, and a character on spawning.
//!
//! When a player joins and when a character spawns is the server's business; this
//! module is told the player and does the rest by listening to it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use placewright_core::{players, DataModel, Error, InstanceId, Listener, Signal, Value};

use crate::defaults::{self, is_default, ANIMATE};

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
pub const PLAYER_SETTINGS: [(&str, &str); 13] = [
    ("CameraMaxZoomDistance", "CameraMaxZoomDistance"),
    ("CameraMinZoomDistance", "CameraMinZoomDistance"),
    ("CameraMode", "CameraMode"),
    ("DevCameraOcclusionMode", "DevCameraOcclusionMode"),
    ("DevComputerCameraMovementMode", "DevComputerCameraMode"),
    ("DevComputerMovementMode", "DevComputerMovementMode"),
    ("EnableMouseLockOption", "DevEnableMouseLock"),
    ("DevTouchCameraMovementMode", "DevTouchCameraMode"),
    ("DevTouchMovementMode", "DevTouchMovementMode"),
    ("AutoJumpEnabled", "AutoJumpEnabled"),
    ("NameDisplayDistance", "NameDisplayDistance"),
    ("HealthDisplayDistance", "HealthDisplayDistance"),
    ("LoadCharacterAppearance", "CanLoadCharacterAppearance"),
];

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
        let copy = model.clone_tree(child)?;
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

fn character_scripts_of(
    model: &mut DataModel,
    character: InstanceId,
    which: Which,
) -> Result<usize, Error> {
    if which == Which::Defaults && model.attached::<Given>(character)?.0.replace(true) {
        return Ok(0);
    }
    match starter_container(model, "StarterCharacterScripts") {
        Some(from) => copy_children(model, from, character, which),
        None => Ok(0),
    }
}

/// Whether a client has put its default scripts into a character. It does so once, so that
/// one a script did away with stays away.
#[derive(Default)]
struct Given(Cell<bool>);

/// The default animation script in `StarterCharacterScripts`, if the place has it.
pub fn default_animate(model: &DataModel) -> Option<InstanceId> {
    let from = starter_container(model, "StarterCharacterScripts")?;
    let found = model.find_first_child(from, ANIMATE.name).ok()??;
    is_default(model, found).then_some(found)
}

/// Puts a client's own copy of the default animation script into a character whose copy the
/// server speaks of before the client has given it one. `None` if the client had, and a
/// script did away with it.
pub fn put_animate(model: &mut DataModel, character: InstanceId, name: &str) -> Option<InstanceId> {
    if name != ANIMATE.name || model.attached::<Given>(character).ok()?.0.replace(true) {
        return None;
    }
    let made = match default_animate(model) {
        Some(own) => model.clone_tree(own),
        // The server speaks of it as the client joins, before the client has any.
        None => defaults::make(model, ANIMATE),
    };
    let made = made.ok()?;
    model.set_parent(made, Some(character)).ok()?;
    Some(made)
}

fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    model.read(player).instance("Character")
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

/// As [`attach`], for the client of `player`, whose tree is a copy of a game server's. The server gave the player its settings and its copies of the place's own
/// starter scripts, and they arrive with the rest of the tree. The
/// [default scripts](crate::defaults) are the one thing it does not send, so here
/// they alone are copied: into the player's `PlayerScripts`, and into its character
/// and every later one.
///
/// So are those of a character into the character of every other player, where the client's
/// scripts find them. They run in none of those: a client runs the scripts of its own
/// player's character alone.
pub fn attach_defaults(model: &Rc<RefCell<DataModel>>, player: InstanceId) -> Result<(), Error> {
    attach_scripts(model, player, Which::Defaults)?;
    let others = players::all(&model.borrow());
    for other in others.into_iter().filter(|other| *other != player) {
        attach_character(model, other, Which::Defaults)?;
    }
    let weak = Rc::downgrade(model);
    let joined: Listener = Rc::new(move |args: &[Value]| {
        let (Some(model), Some(Value::Instance(Some(other)))) = (weak.upgrade(), args.first())
        else {
            return;
        };
        let is_other = *other != player && model.borrow().is_a(*other, "Player") == Ok(true);
        if is_other {
            // One that is already gone has no character.
            let _ = attach_character(&model, *other, Which::Defaults);
        }
    });
    let mut tree = model.borrow_mut();
    let service = tree.create_service("Players")?;
    tree.connect(service, Signal::ChildAdded, joined)?;
    Ok(())
}

fn attach_scripts(
    model: &Rc<RefCell<DataModel>>,
    player: InstanceId,
    which: Which,
) -> Result<(), Error> {
    player_scripts_of(&mut model.borrow_mut(), player, which)?;
    attach_character(model, player, which)
}

/// Copies what a character has into the player's, now and whenever it has another.
fn attach_character(
    model: &Rc<RefCell<DataModel>>,
    player: InstanceId,
    which: Which,
) -> Result<(), Error> {
    let mut tree = model.borrow_mut();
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
