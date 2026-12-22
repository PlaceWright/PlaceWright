//! The interface of `StarterGui`, copied into a player's `PlayerGui` with each
//! character it gets.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{DataModel, Error, InstanceId, Listener, Signal, Value};

/// What was copied, and for which character.
#[derive(Default)]
struct Copied {
    character: Option<InstanceId>,
    /// Each child of `StarterGui` with its copy.
    copies: Vec<(InstanceId, InstanceId)>,
}

/// Whether an instance stays in its `PlayerGui` when its player spawns again: an
/// interface whose `ResetOnSpawn` is off.
pub fn outlives_spawn(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, "LayerCollector").unwrap_or(false)
        && model.get(id, "ResetOnSpawn") == Ok(Value::Bool(false))
}

impl Copied {
    /// Copies the interface for a character not seen before: the last one's copies go,
    /// except those that outlive a spawn.
    fn renew(&mut self, model: &mut DataModel, player: InstanceId) -> Result<(), Error> {
        let character = match model.get(player, "Character")? {
            Value::Instance(Some(character)) => character,
            _ => return Ok(()),
        };
        if self.character.replace(character) == Some(character) {
            return Ok(());
        }
        let Some(to) = model.find_first_child_of_class(player, "PlayerGui")? else {
            return Ok(());
        };
        for (from, copy) in std::mem::take(&mut self.copies) {
            if !model.contains(copy) || model.is_destroyed(copy)? {
                continue;
            }
            if outlives_spawn(model, copy) {
                self.copies.push((from, copy));
            } else {
                model.destroy(copy)?;
            }
        }
        let Some(starter) = model.service("StarterGui") else {
            return Ok(());
        };
        for child in model.children(starter)? {
            if self.copies.iter().any(|(from, _)| *from == child) {
                continue;
            }
            let copy = model.clone_tree(child)?;
            model.set_parent(copy, Some(to))?;
            self.copies.push((child, copy));
        }
        Ok(())
    }
}

/// Gives the player its interface, now if it has a character and again with every later
/// one, for as long as the player lasts. The client does it, over its own tree: what a
/// player's interface shows is its own business, and the server never hears of it.
pub fn attach_interface(model: &Rc<RefCell<DataModel>>, player: InstanceId) -> Result<(), Error> {
    let copied = Rc::new(RefCell::new(Copied::default()));
    let mut tree = model.borrow_mut();
    copied.borrow_mut().renew(&mut tree, player)?;
    let weak = Rc::downgrade(model);
    let new_character: Listener = Rc::new(move |_: &[Value]| {
        if let Some(model) = weak.upgrade() {
            // A player that is gone has nothing to be copied into.
            let _ = copied.borrow_mut().renew(&mut model.borrow_mut(), player);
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
