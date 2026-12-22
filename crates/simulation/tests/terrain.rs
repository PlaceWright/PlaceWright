//! A script's ray cast through the simulation finds the terrain of
//! `fixtures/places/04-terrain` and names the material it hits, as Studio's does.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use placewright_script::{Outcome, OutputLevel, Runtime};

#[test]
fn a_script_ray_down_names_the_terrain_and_its_material() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/04-terrain/Terrain.rbxlx");
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&bytes, &classes).unwrap();
    let output = Rc::new(RefCell::new(Vec::new()));
    let sink = {
        let output = Rc::clone(&output);
        move |level: OutputLevel, text: &str| output.borrow_mut().push((level, text.to_owned()))
    };
    let runtime = Runtime::new(Rc::new(RefCell::new(model)), sink).unwrap();
    placewright_simulation::attach(&runtime, |_, _| true);
    runtime.step(1.0 / 60.0);
    runtime.step(1.0 / 60.0);
    // Studio finds brick, ice and grass at these points, the ground at 8, 16.8 and 10.
    // Ice is rough, by a noise of our own, so its ground is within a stud of Studio's.
    let outcome = runtime.run_source(
        "test",
        r#"
        for _, case in { { Vector3.new(-32.3, 100, 42.3), 8, 0.01 }, { Vector3.new(-65.3, 100, -34.7), 16.8, 1 }, { Vector3.new(300, 100, 300), 10, 0.01 } } do
            local hit = workspace:Raycast(case[1], Vector3.new(0, -200, 0))
            print(hit.Instance == workspace.Terrain, hit.Material.Name, math.abs(hit.Position.Y - case[2]) < case[3])
        end
        "#,
    );
    let output = output.borrow();
    assert_ne!(outcome, Outcome::Failed, "{output:?}");
    let printed: Vec<&str> = output.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(
        printed,
        ["true Brick true", "true Ice true", "true Grass true"]
    );
}

#[test]
fn a_script_ray_down_stops_at_the_water_of_the_pond() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/04-terrain/Terrain.rbxlx");
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&bytes, &classes).unwrap();
    let output = Rc::new(RefCell::new(Vec::new()));
    let sink = {
        let output = Rc::clone(&output);
        move |level: OutputLevel, text: &str| output.borrow_mut().push((level, text.to_owned()))
    };
    let runtime = Runtime::new(Rc::new(RefCell::new(model)), sink).unwrap();
    placewright_simulation::attach(&runtime, |_, _| true);
    runtime.step(1.0 / 60.0);
    // `IgnoreWater` is false unless set: Studio finds the pond's water at 4 here.
    let outcome = runtime.run_source(
        "test",
        r#"
        local hit = workspace:Raycast(Vector3.new(55.7, 100, -12.7), Vector3.new(0, -200, 0))
        print(hit.Instance == workspace.Terrain, hit.Material.Name, math.floor(hit.Position.Y + 0.5))
        local params = RaycastParams.new()
        params.IgnoreWater = true
        local under = workspace:Raycast(Vector3.new(55.7, 100, -12.7), Vector3.new(0, -200, 0), params)
        print(under.Material.Name, under.Position.Y < 4)
        local humanoid = Instance.new("Humanoid")
        print(humanoid:GetStateEnabled(Enum.HumanoidStateType.Swimming))
        humanoid:SetStateEnabled(Enum.HumanoidStateType.Swimming, false)
        print(humanoid:GetStateEnabled(Enum.HumanoidStateType.Swimming))
        "#,
    );
    let output = output.borrow();
    assert_ne!(outcome, Outcome::Failed, "{output:?}");
    let printed: Vec<&str> = output.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(printed.len(), 4, "{printed:?}");
    assert_eq!(printed[0], "true Water 4");
    assert!(
        printed[1].ends_with(" true") && !printed[1].starts_with("Water"),
        "{printed:?}"
    );
    assert_eq!(printed[2..], ["true", "false"]);
}
