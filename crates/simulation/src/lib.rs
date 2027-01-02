//! The simulation one side of a game runs inside each step: physics, and the
//! characters that side moves. A game server and a client each have their own.
//! [`pace`] turns real time into the steps they run, and [`tracks`] carries what plays
//! on a character between the two. [`animations`] brings each the game's own, and [`models`]
//! brings a server the models it asks for by asset id. [`details`] brings each what the
//! pack says of the game's assets.

pub mod animations;
pub mod details;
mod meshes;
pub mod models;
pub mod pace;
pub mod sounds;
pub mod tracks;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use placewright_character::Characters;
use placewright_chat as chat;
use placewright_core::humanoid::HumanoidState;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_interact as interact;
use placewright_physics::{Answers, Physics};
use placewright_script::{OpenStep, Runtime};

pub use meshes::{cut_mesh, MeshFeed};
use pace::Pace;

/// The states each character this side moves entered, in order, since they were
/// last taken.
pub type Entered = Rc<RefCell<Vec<(InstanceId, HumanoidState)>>>;

/// Has a runtime keep the chat of its game, and gives it its own physics world, a controller for the characters `mine`
/// says are this side's to move, and a ray cast through that world. Returns the world,
/// in which a game server leaves parts to its clients, and which its host gives the
/// [`MeshFeed`].
pub fn attach(runtime: &Runtime, mine: impl Fn(&DataModel, InstanceId) -> bool + 'static) -> World {
    chat::serve(&mut runtime.model().borrow_mut());
    attach_with(runtime, Physics::new(), mine, None, Rc::default())
}

/// The physics world a side's simulation runs, for what its host does between steps.
pub type World = Rc<RefCell<Physics>>;

/// As [`attach`], for a client: the unanchored parts are the server's to move until it
/// gives the client some, and are held where it puts them, but for those the client's own
/// scripts made, which are its own, and the states its own character enters are kept
/// for it to tell the server. Returns the states, and the world, which the client
/// may build the terrain's body in itself, between steps. Nothing moves while `held` is
/// set.
pub fn attach_client(
    runtime: &Runtime,
    mine: impl Fn(&DataModel, InstanceId) -> bool + 'static,
    held: Rc<Cell<bool>>,
) -> (Entered, World) {
    let mut physics = Physics::new();
    physics.follow_unanchored();
    physics.simulate_local(|model, id| !model.is_held_by_host(id));
    let entered = Entered::default();
    let world = attach_with(runtime, physics, mine, Some(Rc::clone(&entered)), held);
    (entered, world)
}

fn attach_with(
    runtime: &Runtime,
    physics: Physics,
    mine: impl Fn(&DataModel, InstanceId) -> bool + 'static,
    entered: Option<Entered>,
    held: Rc<Cell<bool>>,
) -> World {
    // Physics runs inside each step, where the runtime says the simulation goes.
    let physics = Rc::new(RefCell::new(physics));
    let mut characters = Characters::new();
    characters.move_only(mine);
    let world = Rc::clone(&physics);
    runtime.set_simulation(move |model, dt| {
        if held.get() {
            return;
        }
        characters.step(&mut model.borrow_mut(), &mut world.borrow_mut(), dt);
        let (hangs, heard) = (world.borrow().hangs(), world.borrow().is_heard());
        if hangs || heard {
            // What is welded to a limb goes where its joints have put it by now, and
            // limbs touch from there.
            let model = &mut model.borrow_mut();
            placewright_rig::assemble(model);
            world.borrow().place_hanging(model);
        }
        world.borrow_mut().touch(&mut model.borrow_mut());
        let states = characters.take_entered();
        if let Some(entered) = &entered {
            entered.borrow_mut().extend(states);
        }
    });
    // What a script asks of parts is asked of the same world.
    let answers: Rc<Answers> = Rc::new(Answers(Rc::clone(&physics)));
    interact::set_world(&runtime.model().borrow(), Rc::clone(&answers) as _);
    runtime.set_world(answers);
    physics
}

/// Runs one simulation step of a side's game, after what players said to each
/// other and did to the things they reach for, and what every host does after one: sets
/// off each `Explosion` that has entered `Workspace` and that `own` says is this side's
/// (see [`Runtime::set_off_explosions`]).
pub fn step(runtime: &Runtime, own: &dyn Fn(InstanceId) -> bool) {
    let mut step = open(runtime, 1);
    runtime.simulate(&mut step);
    close(runtime, step, own);
}

/// Begins the `steps` that one frame owes, as [`step`] does one. `Heartbeat` and what waits
/// are told of them all at once, as Roblox tells them once a frame however long it was: work
/// a script gives each `Heartbeat` is then not done over and over by a frame that is behind,
/// which would keep it behind. What sets forces is told of each: see
/// [`Runtime::simulate`]. The caller runs [`Runtime::simulate`] once for each, and
/// [`close`].
pub fn open(runtime: &Runtime, steps: u32) -> OpenStep {
    let seconds = Pace::step_length() * f64::from(steps);
    interact::step(runtime.model(), seconds as f32);
    chat::step(runtime.model(), seconds as f32);
    runtime.open_step(seconds, steps)
}

/// Ends what [`open`] began.
pub fn close(runtime: &Runtime, step: OpenStep, own: &dyn Fn(InstanceId) -> bool) {
    runtime.close_step(step);
    keep_viewport_cameras(&mut runtime.model().borrow_mut());
    runtime.set_off_explosions(own);
}

/// Keeps where each `ViewportFrame`'s `CurrentCamera` is with the frame itself, as Roblox
/// does: the camera may be in no tree that another side has.
fn keep_viewport_cameras(model: &mut DataModel) {
    let frames: Vec<InstanceId> = model.instances_of("ViewportFrame").collect();
    for frame in frames {
        let of = model.read(frame);
        let Some(camera) = of.instance_of("CurrentCamera", "Camera") else {
            continue;
        };
        let seen = model.read(camera);
        let (Some(place), angle) = (seen.cframe("CFrame"), seen.number("FieldOfView", 70.0)) else {
            continue;
        };
        let angle = angle.to_radians();
        // Neither fails while the frame is there.
        if of.cframe("CameraCFrame") != Some(place) {
            let _ = model.set(frame, "CameraCFrame", Value::CFrame(place));
        }
        if model.read(frame).number("CameraFieldOfView", 0.0) != angle {
            let _ = model.set(frame, "CameraFieldOfView", Value::Number(angle.into()));
        }
    }
}
