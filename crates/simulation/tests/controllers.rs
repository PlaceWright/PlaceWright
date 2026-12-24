//! `ControllerManager`, its controllers and the sensors they read.

mod support;

use placewright_core::Value;
use support::{passes, playing, run};

/// A part that stands on nothing but the forces of a manager. `make` gives the manager,
/// its root part and its floor sensor.
const MAKE: &str = r#"
local function make(at, height)
    local root = part({ Size = Vector3.new(2, 2, 1), Position = at, Name = "Mover" })
    local cm = Instance.new("ControllerManager")
    cm.BaseMoveSpeed = 16
    cm.RootPart = root
    local floor = Instance.new("ControllerPartSensor")
    floor.SearchDistance = (height or 2) + 0.5
    floor.Parent = root
    cm.GroundSensor = floor
    local ground = Instance.new("GroundController")
    ground.GroundOffset = height or 2
    ground.Parent = cm
    cm.ActiveController = ground
    cm.FacingDirection = Vector3.new(0, 0, -1)
    cm.Parent = root
    return cm, root, floor, ground
end
"#;

fn drives(source: &str, steps: usize) {
    passes(&format!("{MAKE}{source}"), steps);
}

#[test]
fn a_ground_controller_holds_its_root_part_over_the_floor_and_walks_it() {
    drives(
        r#"
        local cm, root, floor, ground = make(Vector3.new(0, 3.2, 0))
        check("not yet", ground.Active, false)
        task.wait(1)
        check("active", ground.Active, true)
        near("height", root.Position.Y, 3, 0.05)
        near("stays", root.Position.X, 0, 0.05)
        cm.MovingDirection = Vector3.new(0.5, 0, 0)
        cm.FacingDirection = Vector3.new(1, 0, 0)
        task.wait(1)
        near("half speed", root.AssemblyLinearVelocity, Vector3.new(8, 0, 0), 0.2)
        near("faces", root.CFrame.LookVector, Vector3.new(1, 0, 0), 0.05)
        near("still up", root.CFrame.UpVector, Vector3.yAxis, 0.02)
        cm.MovingDirection = Vector3.zero
        task.wait(0.5)
        near("stopped", root.AssemblyLinearVelocity, Vector3.zero, 0.1)
        ground.MoveSpeedFactor = 2
        cm.MovingDirection = Vector3.new(0, 0, 1)
        task.wait(1)
        near("factor", root.AssemblyLinearVelocity, Vector3.new(0, 0, 32), 0.5)
        print("done")
        "#,
        260,
    );
}

#[test]
fn acceleration_time_and_friction_say_how_soon_it_goes() {
    drives(
        r#"
        local cm, root, _, ground = make(Vector3.new(0, 3, 0))
        ground.AccelerationTime = 1
        ground.DecelerationTime = 0.5
        task.wait(0.5)
        cm.MovingDirection = Vector3.xAxis
        task.wait(0.5)
        near("half way", root.AssemblyLinearVelocity.X, 8, 1)
        task.wait(1)
        near("there", root.AssemblyLinearVelocity.X, 16, 0.2)
        cm.MovingDirection = Vector3.zero
        task.wait(0.25)
        near("slowing", root.AssemblyLinearVelocity.X, 8, 1.2)
        -- With next to no friction it hardly starts.
        ground.AccelerationTime = 0
        ground.DecelerationTime = 0
        task.wait(1)
        ground.Friction = 0
        ground.FrictionWeight = 100
        cm.MovingDirection = Vector3.xAxis
        task.wait(0.5)
        assert(root.AssemblyLinearVelocity.X < 1, `slips: {root.AssemblyLinearVelocity.X}`)
        print("done")
        "#,
        300,
    );
}

#[test]
fn without_a_floor_or_a_controller_nothing_holds_it() {
    drives(
        r#"
        local cm, root, _, ground = make(Vector3.new(0, 30, 0))
        task.wait(0.3)
        check("none near", ground.Active, false)
        assert(root.AssemblyLinearVelocity.Y < -40, "it falls")
        task.wait(1.5)
        check("caught", ground.Active, true)
        near("height", root.Position.Y, 3, 0.05)
        cm.ActiveController = nil
        task.wait(1)
        check("off", ground.Active, false)
        assert(root.Position.Y < 1.1, `it lies: {root.Position}`)
        cm.ActiveController = ground
        task.wait(1)
        near("up again", root.Position.Y, 3, 0.05)
        near("upright again", root.CFrame.UpVector, Vector3.yAxis, 0.02)
        root.Anchored = true
        task.wait(0.1)
        check("anchored", ground.Active, true)
        cm.Parent = nil
        root.Anchored = false
        task.wait(1)
        check("out of the world", ground.Active, false)
        assert(root.Position.Y < 1.1, "it lies again")
        print("done")
        "#,
        420,
    );
}

#[test]
fn it_climbs_a_slope_and_is_carried_by_what_it_stands_on() {
    drives(
        r#"
        part({ Size = Vector3.new(40, 2, 20), Anchored = true,
            CFrame = CFrame.new(20, 5, 0) * CFrame.Angles(0, 0, math.rad(20)) })
        local cm, root = make(Vector3.new(2, 4, 0))
        task.wait(0.5)
        local before = root.Position
        task.wait(0.5)
        near("does not slide", root.Position, before, 0.05)
        cm.MovingDirection = Vector3.xAxis
        task.wait(1)
        near("over the ground", root.AssemblyLinearVelocity.X, 16, 0.5)
        near("and up", root.AssemblyLinearVelocity.Y, 16 * math.tan(math.rad(20)), 0.5)

        local belt = part({ Size = Vector3.new(40, 1, 10), Position = Vector3.new(0, 1, 60), Anchored = true })
        belt.AssemblyLinearVelocity = Vector3.new(5, 0, 0)
        local _, rider = make(Vector3.new(0, 4.5, 60))
        task.wait(1)
        near("carried", rider.AssemblyLinearVelocity.X, 5, 0.1)
        print("done")
        "#,
        250,
    );
}

#[test]
fn it_presses_on_a_loose_floor() {
    drives(
        r#"
        -- A seesaw: a light plank over a bar goes down where the manager stands.
        local plank = part({ Size = Vector3.new(12, 0.5, 4), Position = Vector3.new(0, 3.75, 0) })
        part({ Size = Vector3.new(1, 3.5, 4), Position = Vector3.new(0, 1.75, 0), Anchored = true })
        task.wait(0.3)
        near("level", plank.CFrame.RightVector.Y, 0, 0.05)
        make(Vector3.new(4, 7, 0))
        task.wait(1)
        assert(plank.CFrame.RightVector.Y < -0.1, `tips: {plank.CFrame.RightVector}`)
        print("done")
        "#,
        120,
    );
}

#[test]
fn an_air_controller_steers_a_fall_and_keeps_its_momentum() {
    drives(
        r#"
        workspace.Gravity = 0
        local cm, root = make(Vector3.new(0, 100, 0))
        local air = Instance.new("AirController")
        air.MoveMaxForce = root.AssemblyMass * 20
        air.Parent = cm
        cm.ActiveController = air
        cm.MovingDirection = Vector3.new(1, 0, 0)
        task.wait(0.5)
        check("active", air.Active, true)
        near("as its force has it", root.AssemblyLinearVelocity.X, 10, 1)
        task.wait(0.5)
        near("no faster than its speed", root.AssemblyLinearVelocity.X, 16, 0.1)
        cm.MovingDirection = Vector3.zero
        task.wait(0.5)
        near("goes on", root.AssemblyLinearVelocity.X, 16, 0.1)
        air.MaintainLinearMomentum = false
        task.wait(1)
        near("stops", root.AssemblyLinearVelocity.X, 0, 0.1)

        cm.FacingDirection = Vector3.zero
        root.AssemblyAngularVelocity = Vector3.new(0, 3, 0)
        task.wait(0.3)
        near("spins on", root.AssemblyAngularVelocity.Y, 3, 0.2)
        air.MaintainAngularMomentum = false
        task.wait(0.3)
        near("no longer", root.AssemblyAngularVelocity.Y, 0, 0.05)

        -- Knocked over, it rights itself; with no torque it does not.
        root.CFrame = CFrame.new(0, 100, 0) * CFrame.Angles(1, 0, 0)
        air.BalanceMaxTorque = 0
        task.wait(0.3)
        assert(root.CFrame.UpVector.Y < 0.7, "nothing rights it")
        air.BalanceRigidityEnabled = true
        task.wait(0.3)
        near("rigid", root.CFrame.UpVector, Vector3.yAxis, 0.02)
        root.CFrame = CFrame.new(0, 100, 0) * CFrame.Angles(1, 0, 0)
        air.BalanceRigidityEnabled = false
        air.BalanceMaxTorque = 10000
        task.wait(0.5)
        near("righted", root.CFrame.UpVector, Vector3.yAxis, 0.02)
        print("done")
        "#,
        360,
    );
}

#[test]
fn up_direction_and_facing_direction_are_directions() {
    drives(
        r#"
        workspace.Gravity = 0
        local cm, root = make(Vector3.new(0, 100, 0))
        cm.UpDirection = Vector3.new(4, 0, 0)
        cm.FacingDirection = Vector3.new(0, 0, 9)
        near("up", cm.UpDirection, Vector3.xAxis)
        near("facing", cm.FacingDirection, Vector3.zAxis)
        cm.UpDirection = Vector3.zero
        near("no direction", cm.UpDirection, Vector3.xAxis)
        cm.UpDirection = Vector3.new(0 / 0, 1, 0)
        near("not a number", cm.UpDirection, Vector3.xAxis)
        local air = Instance.new("AirController", cm)
        cm.ActiveController = air
        task.wait(1)
        near("stands on its side", root.CFrame.UpVector, Vector3.xAxis, 0.02)
        near("and looks there", root.CFrame.LookVector, Vector3.zAxis, 0.02)
        print("done")
        "#,
        80,
    );
}

#[test]
fn a_climb_controller_goes_up_what_its_sensor_finds() {
    drives(
        r#"
        local truss = Instance.new("TrussPart")
        truss.Size = Vector3.new(2, 40, 2)
        truss.Anchored = true
        truss.Position = Vector3.new(0, 20, -3)
        truss.Parent = workspace
        local cm, root = make(Vector3.new(0, 3, -1.2))
        local ladder = Instance.new("ControllerPartSensor")
        ladder.SensorMode = Enum.SensorMode.Ladder
        ladder.SearchDistance = 1.5
        ladder.Parent = root
        cm.ClimbSensor = ladder
        check("finds it", ladder.SensedPart, truss)
        near("its face", ladder.HitNormal, Vector3.zAxis)
        local climb = Instance.new("ClimbController", cm)
        cm.ActiveController = climb
        task.wait(0.5)
        near("holds on", root.AssemblyLinearVelocity, Vector3.zero, 0.05)
        local at = root.Position.Y
        cm.MovingDirection = Vector3.new(0, 0, -1)
        task.wait(1)
        near("up", root.AssemblyLinearVelocity.Y, 16, 0.3)
        assert(root.Position.Y > at + 12, "has climbed")
        cm.MovingDirection = Vector3.new(0, 0, 1)
        task.wait(0.3)
        near("down", root.AssemblyLinearVelocity.Y, -16, 0.3)
        -- With nothing to hold, it falls.
        cm.MovingDirection = Vector3.zero
        truss:Destroy()
        task.wait(0.1)
        assert(root.AssemblyLinearVelocity.Y < -30, "falls")
        print("done")
        "#,
        170,
    );
}

#[test]
fn a_swim_controller_goes_every_way_and_lies_along_it() {
    drives(
        r#"
        local cm, root = make(Vector3.new(0, 50, 0))
        local swim = Instance.new("SwimController", cm)
        cm.ActiveController = swim
        task.wait(0.5)
        near("does not sink", root.AssemblyLinearVelocity, Vector3.zero, 0.05)
        cm.MovingDirection = Vector3.new(0, 1, 0)
        task.wait(0.5)
        near("up", root.AssemblyLinearVelocity, Vector3.new(0, 16, 0), 0.1)
        cm.MovingDirection = Vector3.new(0, 0, -1)
        cm.FacingDirection = Vector3.new(0, 0, -1)
        task.wait(1)
        near("ahead", root.AssemblyLinearVelocity, Vector3.new(0, 0, -16), 0.1)
        near("head first", root.CFrame.UpVector, Vector3.new(0, 0, -1), 0.05)
        near("belly down", root.CFrame.LookVector, Vector3.new(0, -1, 0), 0.05)
        print("done")
        "#,
        140,
    );
}

#[test]
fn a_part_sensor_finds_floors_near_enough_and_flat_enough() {
    drives(
        r#"
        local here = part({ Size = Vector3.new(2, 2, 1), Position = Vector3.new(0, 4, 0), Anchored = true })
        local sensor = Instance.new("ControllerPartSensor")
        sensor.Parent = here
        check("too far", sensor.SensedPart, nil)
        check("the air", sensor.SensedMaterial, Enum.Material.Air)
        local told = 0
        sensor.OnSensorOutputChanged:Connect(function(...) told += 1 + #{ ... } end)
        sensor.SearchDistance = 3.5
        check("the floor", sensor.SensedPart, workspace.Floor)
        near("where", sensor.HitFrame.Position, Vector3.new(0, 0, 0), 0.05)
        near("level", sensor.HitNormal, Vector3.yAxis)
        check("what of", sensor.SensedMaterial, workspace.Floor.Material)
        check("the same again", sensor.SensedPart, workspace.Floor)
        task.wait()
        check("told once", told, 1)
        here.Position += Vector3.new(0, 1, 0)
        check("out of reach", sensor.SensedPart, nil)
        here.Position -= Vector3.new(0, 1, 0)
        -- What does not collide holds nobody.
        local ghost = part({ Size = Vector3.new(4, 0.5, 4), Position = Vector3.new(0, 1, 0), Anchored = true, CanCollide = false })
        check("through a ghost", sensor.SensedPart, workspace.Floor)
        ghost.CanCollide = true
        check("on it", sensor.SensedPart, ghost)

        sensor.UpdateType = Enum.SensorUpdateType.Manual
        check("keeps it", sensor.SensedPart, ghost)
        ghost.CanCollide = false
        sensor:Sense()
        check("does not look", sensor.SensedPart, ghost)
        sensor.SensedPart = here
        sensor.HitNormal = Vector3.xAxis
        check("written", sensor.SensedPart, here)
        near("written", sensor.HitNormal, Vector3.xAxis)
        sensor.UpdateType = Enum.SensorUpdateType.OnRead
        check("looks again", sensor.SensedPart, workspace.Floor)
        print("done")
        "#,
        20,
    );
}

#[test]
fn a_manual_sensor_drives_its_manager() {
    drives(
        r#"
        local cm, root, floor = make(Vector3.new(0, 50, 0))
        floor.UpdateType = Enum.SensorUpdateType.Manual
        floor.SensedPart = workspace.Floor
        floor.HitFrame = CFrame.new(0, 48, 0)
        floor.HitNormal = Vector3.yAxis
        task.wait(1)
        near("stands on what it is told", root.Position.Y, 51, 0.05)
        print("done")
        "#,
        80,
    );
}

#[test]
fn a_buoyancy_sensor_feels_the_water() {
    let world = playing();
    {
        let mut model = world.model.borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        let terrain = model.create_unchecked("Terrain").unwrap();
        model.set_parent(terrain, Some(workspace)).unwrap();
    }
    let source = r#"
        workspace.Terrain:FillBlock(CFrame.new(0, 16, 100), Vector3.new(40, 32, 40), Enum.Material.Water)
        local here = part({ Size = Vector3.new(2, 2, 2), Position = Vector3.new(0, 10, 100), Anchored = true })
        local sensor = Instance.new("BuoyancySensor", here)
        task.wait(0.1)
        check("deep", { sensor.FullySubmerged, sensor.TouchingSurface }, { true, true })
        here.Position = Vector3.new(0, 60, 100)
        check("dry", { sensor.FullySubmerged, sensor.TouchingSurface }, { false, false })
        here.Size = Vector3.new(2, 10, 2)
        here.Position = Vector3.new(0, 32, 100)
        check("half in", { sensor.FullySubmerged, sensor.TouchingSurface }, { false, true })
        print("done")
        "#;
    run(&world, source, 10);
    assert_eq!(world.printed(), ["done"]);
}

#[test]
fn sensors_of_the_air_tell_its_wind_and_its_push() {
    let world = playing();
    let source = r#"
        workspace.GlobalWind = Vector3.new(30, 0, 0)
        workspace.AirDensity = 0.01
        workspace.Gravity = 0
        local sail = part({ Size = Vector3.new(1, 10, 10), Position = Vector3.new(0, 50, 0) })
        local air = Instance.new("AtmosphereSensor", sail)
        near("wind", air.RelativeWindVelocity, Vector3.new(30, 0, 0), 0.1)
        assert(air.AirDensity > 0 and air.AirDensity <= 0.01, `density {air.AirDensity}`)
        local fluid = Instance.new("FluidForceSensor", sail)
        local force, torque, center = fluid:EvaluateAsync(Vector3.zero, Vector3.zero, sail.CFrame)
        assert(force.X > 1 and math.abs(force.Y) < 0.01, `pushed {force}`)
        near("no turn", torque, Vector3.zero, 0.01)
        near("through the middle", center * Vector3.new(0, 1, 1), Vector3.zero, 0.01)
        near("moving with it", (fluid:EvaluateAsync(Vector3.new(30, 0, 0), Vector3.zero, sail.CFrame)), Vector3.zero, 0.01)
        near("not yet", fluid.Force, Vector3.zero)
        print("on")
        task.wait(0.2)
        assert(fluid.Force.X > 1, `feels {fluid.Force}`)
        sail.AssemblyLinearVelocity = Vector3.new(10, 0, 0)
        near("seen from it", air.RelativeWindVelocity, Vector3.new(20, 0, 0), 0.5)
        print("done")
        "#;
    run(&world, source, 1);
    assert_eq!(world.printed(), ["on"]);
    {
        let mut model = world.model.borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        let on = Value::enum_item("FluidForces", 1);
        model.set_unchecked(workspace, "FluidForces", on).unwrap();
    }
    world.steps(20);
    world.no_errors();
    assert_eq!(world.printed(), ["on", "done"]);
}
