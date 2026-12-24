//! A character whose `Humanoid` leaves its states and its forces to a script and a
//! `ControllerManager`.

mod support;

use placewright_character::{build_character, CharacterSettings};
use placewright_core::value::CFrame;
use placewright_core::Value;
use support::{playing, run};

/// The character and what drives it: a manager that is given what the `Humanoid` is
/// asked for before each step, and `jump`.
const DRIVE: &str = r#"
local walker = workspace.Walker
local root = walker.HumanoidRootPart
local humanoid = walker.Humanoid
local standing = root.Position.Y
local cm = Instance.new("ControllerManager")
local ground = Instance.new("GroundController", cm)
ground.GroundOffset = humanoid.HipHeight
local air = Instance.new("AirController", cm)
cm.RootPart = root
local floor = Instance.new("ControllerPartSensor", root)
floor.SearchDistance = ground.GroundOffset + 0.5
cm.GroundSensor = floor
cm.ActiveController = ground
cm.FacingDirection = root.CFrame.LookVector
cm.Parent = walker
game:GetService("RunService").Stepped:Connect(function()
    local way = humanoid.MoveDirection
    cm.MovingDirection = way
    if way.Magnitude > 0 then cm.FacingDirection = way end
    if cm.ActiveController == air and root.AssemblyLinearVelocity.Y <= 0 and floor.SensedPart then
        cm.ActiveController = ground
        humanoid:ChangeState(Enum.HumanoidStateType.Running)
    end
end)
local function jump()
    root:ApplyImpulse(Vector3.new(0, root.AssemblyMass * 50, 0))
    humanoid:ChangeState(Enum.HumanoidStateType.Jumping)
    cm.ActiveController = air
end
"#;

fn passes(source: &str, steps: usize) {
    let world = playing();
    {
        let mut model = world.model.borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        let at = CFrame::from_position([0.0, 4.0, 0.0]);
        let character = build_character(&mut model, &CharacterSettings::default(), at).unwrap();
        model
            .set(character.model, "Name", Value::string("Walker"))
            .unwrap();
        model.set_parent(character.model, Some(workspace)).unwrap();
    }
    world.steps(60);
    run(&world, &format!("{DRIVE}{source}"), steps);
    assert_eq!(world.printed(), ["done"]);
}

#[test]
fn it_stands_walks_and_jumps_by_its_manager() {
    passes(
        r#"
        humanoid.EvaluateStateMachine = false
        local told = 0
        humanoid.Running:Connect(function(speed) told = speed end)
        task.wait(1)
        check("active", ground.Active, true)
        near("as high as it stood", root.Position.Y, standing, 0.05)
        near("upright", root.CFrame.UpVector, Vector3.yAxis, 0.02)
        humanoid:Move(Vector3.new(1, 0, 0))
        task.wait(1)
        near("walks", root.AssemblyLinearVelocity, Vector3.new(16, 0, 0), 0.3)
        near("tells its speed", told, 16, 0.5)
        near("faces", root.CFrame.LookVector, Vector3.xAxis, 0.05)
        humanoid:Move(Vector3.zero)
        task.wait(0.5)
        jump()
        task.wait(0.15)
        check("in the air", { air.Active, ground.Active }, { true, false })
        check("as the script said", humanoid:GetState(), Enum.HumanoidStateType.Jumping)
        assert(root.Position.Y > standing + 3, "rises")
        task.wait(1)
        check("landed", humanoid:GetState(), Enum.HumanoidStateType.Running)
        near("where it stood", root.Position.Y, standing, 0.05)
        print("done")
        "#,
        250,
    );
}

#[test]
fn a_wall_stops_it_and_a_blow_leaves_it_standing() {
    passes(
        r#"
        humanoid.EvaluateStateMachine = false
        part({ Size = Vector3.new(1, 20, 20), Position = Vector3.new(6, 10, 0), Anchored = true })
        humanoid:Move(Vector3.new(1, 0, 0))
        task.wait(1.5)
        assert(root.Position.X > 3 and root.Position.X < 5.5, `stopped at {root.Position.X}`)
        humanoid:Move(Vector3.zero)
        root.AssemblyAngularVelocity = Vector3.new(0, 0, 20)
        task.wait(1)
        near("upright", root.CFrame.UpVector, Vector3.yAxis, 0.02)
        print("done")
        "#,
        170,
    );
}

#[test]
fn a_humanoid_that_minds_its_own_states_is_left_to_itself() {
    passes(
        r#"
        cm.BaseMoveSpeed = 60
        humanoid:Move(Vector3.new(1, 0, 0))
        task.wait(1)
        check("not at work", ground.Active, false)
        near("its own speed", root.AssemblyLinearVelocity.X, 16, 0.1)
        humanoid.EvaluateStateMachine = false
        task.wait(1)
        near("the manager's", root.AssemblyLinearVelocity.X, 60, 1)
        humanoid.EvaluateStateMachine = true
        humanoid:Move(Vector3.zero)
        task.wait(1)
        near("its own again", root.AssemblyLinearVelocity, Vector3.zero, 0.05)
        near("upright", root.CFrame.UpVector, Vector3.yAxis, 0.001)
        near("standing", root.Position.Y, standing, 0.05)
        check("running", humanoid:GetState(), Enum.HumanoidStateType.Running)
        print("done")
        "#,
        200,
    );
}

#[test]
fn it_stays_in_the_state_it_is_told() {
    passes(
        r#"
        humanoid.EvaluateStateMachine = false
        cm.ActiveController = nil
        local floor = humanoid.FloorMaterial
        root.CFrame += Vector3.new(0, 60, 0)
        task.wait(0.5)
        check("not falling", humanoid:GetState(), Enum.HumanoidStateType.Running)
        check("asks for no floor", humanoid.FloorMaterial, floor)
        humanoid.Sit = true
        task.wait(0.1)
        check("not seated", humanoid:GetState(), Enum.HumanoidStateType.Running)
        local heard = {}
        humanoid.StateChanged:Connect(function(_, new) table.insert(heard, new.Name) end)
        humanoid:ChangeState(Enum.HumanoidStateType.Climbing)
        task.wait(0.2)
        check("one change", heard, { "Climbing" })
        print("done")
        "#,
        80,
    );
}
