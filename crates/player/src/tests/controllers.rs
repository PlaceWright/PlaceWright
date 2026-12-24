//! A player's character moved by a `ControllerManager` on its own client, and what its
//! server makes of it.

use super::*;

/// Made by the server, so that it knows how fast the character may go.
const MADE: &str = r#"
    local walker = workspace.Ada
    local root, humanoid = walker.HumanoidRootPart, walker.Humanoid
    local cm = Instance.new("ControllerManager")
    cm.BaseMoveSpeed = 60
    local ground = Instance.new("GroundController")
    ground.GroundOffset = humanoid.HipHeight
    ground.Parent = cm
    local floor = Instance.new("ControllerPartSensor")
    floor.Name, floor.SearchDistance = "Floor", humanoid.HipHeight + 0.5
    floor.Parent = root
    cm.RootPart, cm.GroundSensor, cm.ActiveController = root, floor, ground
    cm.FacingDirection = Vector3.new(0, 0, -1)
    cm.Parent = walker
    humanoid.EvaluateStateMachine = false
"#;

#[test]
fn a_character_with_a_manager_goes_on_the_server_as_on_its_client() {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    pair.server.run_source("server", MADE);
    pair.frames(30);
    pair.client.runtime.run_source(
        "client",
        r#"
        local cm = workspace.Ada.ControllerManager
        cm.MovingDirection, cm.FacingDirection = Vector3.xAxis, Vector3.xAxis
        workspace.Ada.Humanoid:ChangeState(Enum.HumanoidStateType.Climbing)
        "#,
    );
    pair.frames(90);
    let say = r#"
        local walker = workspace.Ada
        local root = walker.HumanoidRootPart
        print(root.Position.X > 60, root.CFrame.LookVector.X > 0.99, root.CFrame.UpVector.Y > 0.99,
            walker.ControllerManager.GroundController.Active,
            walker.Humanoid:GetState().Name)
    "#;
    pair.output.borrow_mut().clear();
    pair.client.runtime.run_source("client", say);
    assert_eq!(pair.printed(), ["true true true true Climbing"]);
    // It is the client's to move, and the states a script gives it stay there.
    pair.server_output.borrow_mut().clear();
    pair.server.run_source("server", say);
    assert_eq!(pair.server_printed(), ["true true true false Running"]);
}
