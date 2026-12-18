//! The simulation one side of a game runs inside each step: physics, and the
//! characters that side moves. A game server and a client each have their own.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_character::Characters;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;
use placewright_script::{RaycastHit, Runtime};

/// Gives a runtime its own physics world, a controller for the characters `mine`
/// says are this side's to move, and a ray cast through that world.
pub fn attach(runtime: &Runtime, mine: impl Fn(&DataModel, InstanceId) -> bool + 'static) {
    // Physics runs inside each step, where the runtime says the simulation goes.
    let physics = Rc::new(RefCell::new(Physics::new()));
    let mut characters = Characters::new();
    characters.move_only(mine);
    let world = Rc::clone(&physics);
    runtime.set_simulation(move |model, dt| {
        characters.step(&mut model.borrow_mut(), &mut world.borrow_mut(), dt);
    });
    // A script's ray is cast through the same world.
    runtime.set_raycast(move |query| {
        let physics = physics.borrow();
        let hit = physics.cast_ray(query.origin, query.direction, query.skip)?;
        Some(RaycastHit {
            instance: hit.part,
            position: hit.point,
            normal: hit.normal,
            distance: hit.distance,
        })
    });
}

/// The `Player` whose `Character` is that instance, if any.
pub fn player_of(model: &DataModel, character: InstanceId) -> Option<InstanceId> {
    let players = model.service("Players")?;
    let all = model.children(players).ok()?;
    all.into_iter().find(|player| {
        model.class_name(*player).ok().as_deref() == Some("Player")
            && model.get(*player, "Character") == Ok(Value::Instance(Some(character)))
    })
}

/// `Players.LocalPlayer`, if the tree has one.
pub fn local_player(model: &DataModel) -> Option<InstanceId> {
    match model.get(model.service("Players")?, "LocalPlayer") {
        Ok(Value::Instance(player)) => player,
        _ => None,
    }
}
