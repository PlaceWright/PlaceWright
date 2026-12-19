//! The slice's check against the saved Baseplate.
//!
//! It reads the fixture in `fixtures/places/01-baseplate`, whose baseplate is 100
//! studs wide.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

use std::path::PathBuf;
use std::rc::Rc;

use placewright_physics::{BodyId, CapsuleDesc, Physics, PhysicsWorld};

#[test]
fn capsules_land_on_and_fall_past_the_saved_baseplate() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/01-baseplate/Baseplate.rbxlx");
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("SKIPPED: cannot read {}: {error}", path.display());
            return;
        }
    };
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = placewright_place::load(&bytes, &classes).unwrap();
    let workspace = model.service("Workspace").unwrap();
    let plate = model
        .find_first_child(workspace, "Baseplate")
        .unwrap()
        .unwrap();
    let spawn = model
        .find_first_child(workspace, "SpawnLocation")
        .unwrap()
        .unwrap();

    let mut physics = Physics::new();
    let (on_spawn, on_plate, past) = (BodyId::Free(1), BodyId::Free(2), BodyId::Free(3));
    let world = physics.world_mut();
    world.set_capsule(on_spawn, &CapsuleDesc::new([0.0, 20.0, 0.0], 1.0, 5.0));
    world.set_capsule(on_plate, &CapsuleDesc::new([30.0, 20.0, 30.0], 1.0, 5.0));
    world.set_capsule(past, &CapsuleDesc::new([56.0, 20.0, 0.0], 1.0, 5.0));

    for _ in 0..300 {
        physics.step(&mut model, 1.0 / 60.0);
    }
    assert_eq!(physics.world().gravity(), 196.2);
    let y = |id| physics.world().transform(id).unwrap().position[1];
    // The spawn location is one stud thick on top of the baseplate.
    assert!((y(on_spawn) - 3.5).abs() < 0.05, "y = {}", y(on_spawn));
    assert!((y(on_plate) - 2.5).abs() < 0.05, "y = {}", y(on_plate));
    assert!(y(past) < -2000.0, "y = {}", y(past));
    assert_eq!(
        physics.world().ground(on_spawn, 1.0).unwrap().body,
        BodyId::Instance(spawn)
    );
    assert_eq!(
        physics.world().ground(on_plate, 1.0).unwrap().body,
        BodyId::Instance(plate)
    );
    assert!(physics.world().ground(past, 1.0).is_none());
}
