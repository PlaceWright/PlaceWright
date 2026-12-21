//! The simulation one side of a game runs inside each step: physics, and the
//! characters that side moves. A game server and a client each have their own.
//! [`pace`] turns real time into the steps they run.

pub mod pace;

use std::cell::RefCell;
use std::rc::Rc;

use placewright_character::Characters;
use placewright_core::humanoid::HumanoidState;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;
use placewright_script::{RaycastHit, Runtime};

/// The states each character this side moves entered, in order, since they were
/// last taken.
pub type Entered = Rc<RefCell<Vec<(InstanceId, HumanoidState)>>>;

/// Gives a runtime its own physics world, a controller for the characters `mine`
/// says are this side's to move, and a ray cast through that world.
pub fn attach(runtime: &Runtime, mine: impl Fn(&DataModel, InstanceId) -> bool + 'static) {
    attach_with(runtime, Physics::new(), mine, None);
}

/// As [`attach`], for a client: the unanchored parts are the server's to move and
/// are held where it puts them, and the states its own character enters are kept
/// for it to tell the server.
pub fn attach_client(
    runtime: &Runtime,
    mine: impl Fn(&DataModel, InstanceId) -> bool + 'static,
) -> Entered {
    let mut physics = Physics::new();
    physics.follow_unanchored();
    let entered = Entered::default();
    attach_with(runtime, physics, mine, Some(Rc::clone(&entered)));
    entered
}

fn attach_with(
    runtime: &Runtime,
    physics: Physics,
    mine: impl Fn(&DataModel, InstanceId) -> bool + 'static,
    entered: Option<Entered>,
) {
    // Physics runs inside each step, where the runtime says the simulation goes.
    let physics = Rc::new(RefCell::new(physics));
    let mut characters = Characters::new();
    characters.move_only(mine);
    let world = Rc::clone(&physics);
    runtime.set_simulation(move |model, dt| {
        characters.step(&mut model.borrow_mut(), &mut world.borrow_mut(), dt);
        let states = characters.take_entered();
        if let Some(entered) = &entered {
            entered.borrow_mut().extend(states);
        }
    });
    // A script's ray is cast through the same world.
    runtime.set_raycast(move |query| {
        let physics = physics.borrow();
        let hit = physics.cast_ray_with(
            query.origin,
            query.direction,
            query.skip,
            query.ignore_water,
        )?;
        Some(RaycastHit {
            instance: hit.part,
            position: hit.point,
            normal: hit.normal,
            distance: hit.distance,
            material: hit.material,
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
