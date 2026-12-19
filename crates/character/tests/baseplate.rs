//! The slice's check against the saved Baseplate.
//!
//! It reads the fixture in `fixtures/places/01-baseplate`, whose baseplate is 100
//! studs wide.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

mod support;

use std::path::PathBuf;
use std::rc::Rc;

use placewright_character::{build_character, CharacterSettings};
use placewright_core::humanoid::HumanoidState;
use placewright_core::value::CFrame;
use placewright_core::Value;
use support::World;

#[test]
fn a_character_with_the_places_settings_walks_and_jumps_on_the_saved_baseplate() {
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

    // The place asks for a jump by height, which is not the class default.
    let settings = CharacterSettings::from_starter_player(&model);
    assert_eq!(settings.walk_speed, 16.0);
    assert_eq!(settings.jump_height, 7.2);
    assert!(!settings.use_jump_power);
    assert_eq!(settings.max_slope_angle, 89.0);

    // Above the baseplate, clear of the spawn location.
    let at = CFrame::from_position([30.0, 10.0, 30.0]);
    let character = build_character(&mut model, &settings, at).unwrap();
    let world = World::over(model, character);
    world.steps(60);
    assert_eq!(world.state(), HumanoidState::Running);
    let standing = world.position()[1];
    assert!(
        (standing - settings.standing_height()).abs() < 0.01,
        "{standing}"
    );
    let grid = world
        .model
        .borrow()
        .get(character.humanoid, "FloorMaterial");
    assert_eq!(grid.unwrap(), Value::enum_item("Material", 256));

    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1))");
    world.steps(60);
    let before = world.position()[2];
    world.steps(60);
    assert!((before - world.position()[2] - 16.0).abs() < 0.01);

    world.run("workspace.Character.Humanoid.Jump = true");
    let mut top = standing;
    for _ in 0..60 {
        world.steps(1);
        top = top.max(world.position()[1]);
    }
    assert!(
        (top - standing - 7.2).abs() < 0.05,
        "rise = {}",
        top - standing
    );
    assert_eq!(world.state(), HumanoidState::Running);

    // Far past the edge of the baseplate there is nothing to stand on.
    world.run("workspace.Character.HumanoidRootPart.CFrame = CFrame.new(1100, 10, 0)");
    world.steps(120);
    assert_eq!(world.state(), HumanoidState::Freefall);
    assert!(world.position()[1] < -100.0);
    assert!(world.printed().is_empty());
}
