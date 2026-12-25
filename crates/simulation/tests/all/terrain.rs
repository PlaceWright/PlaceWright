//! A script's ray cast through the simulation finds the terrain of
//! `fixtures/places/04-terrain` and names the material it hits, as Studio's does.
use placewright_testkit::places::{self, TERRAIN};
use placewright_testkit::world::World;

#[test]
fn a_script_ray_down_names_the_terrain_and_its_material() {
    let world = World::over(places::load(TERRAIN));
    placewright_simulation::attach(&world.runtime, |_, _| true);
    world.runtime.step(1.0 / 60.0);
    world.runtime.step(1.0 / 60.0);
    // Studio finds brick, ice and grass at these points, the ground at 8, 16.8 and 10.
    // Ice is rough, by a noise of our own, so its ground is within a stud of Studio's.
    world.run(
        r#"
        for _, case in { { Vector3.new(-32.3, 100, 42.3), 8, 0.01 }, { Vector3.new(-65.3, 100, -34.7), 16.8, 1 }, { Vector3.new(300, 100, 300), 10, 0.01 } } do
            local hit = workspace:Raycast(case[1], Vector3.new(0, -200, 0))
            print(hit.Instance == workspace.Terrain, hit.Material.Name, math.abs(hit.Position.Y - case[2]) < case[3])
        end
        "#,
    );
    let printed = world.printed();
    assert_eq!(
        printed,
        ["true Brick true", "true Ice true", "true Grass true"]
    );
}

#[test]
fn a_script_ray_down_stops_at_the_water_of_the_pond() {
    let world = World::over(places::load(TERRAIN));
    placewright_simulation::attach(&world.runtime, |_, _| true);
    world.runtime.step(1.0 / 60.0);
    // `IgnoreWater` is false unless set: Studio finds the pond's water at 4 here.
    world.run(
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
    let printed = world.printed();
    assert_eq!(printed.len(), 4, "{printed:?}");
    assert_eq!(printed[0], "true Water 4");
    assert!(
        printed[1].ends_with(" true") && !printed[1].starts_with("Water"),
        "{printed:?}"
    );
    assert_eq!(printed[2..], ["true", "false"]);
}
