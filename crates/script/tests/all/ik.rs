//! `IKControl` as scripts use it.

use crate::support::rig::World;

/// Puts a control on the left arm of the rig, with a part as its target.
const ARM: &str = r#"
    local function mark(x, y, z)
        local part = Instance.new("Part")
        part.Anchored = true
        part.CFrame = CFrame.new(x, y, z)
        part.Parent = workspace
        return part
    end
    local function near(a, b) return (a - b).Magnitude < 2e-3 end
    local function arm(target)
        local ik = Instance.new("IKControl")
        ik.Type = Enum.IKControlType.Position
        ik.ChainRoot = rig.LeftUpperArm
        ik.EndEffector = rig.LeftHand
        ik.Target = target
        ik.SmoothTime = 0
        ik.Parent = rig.Humanoid
        return ik
    end
    local target = mark(-1.2, 3.6, -1.2)
"#;

fn run(source: &str, steps: u32) -> Vec<String> {
    let world = World::new();
    world.run(&format!("{} {source}", ARM.replace('\n', " ")));
    world.steps(steps as usize);
    world.assert_no_errors();
    world.prints()
}

#[test]
fn a_control_is_as_it_is_made_and_has_no_chain_until_it_is_set_up() {
    let printed = run(
        r#"
        local ik = Instance.new("IKControl")
        print(ik.Type.Name, ik.Enabled, ik.Weight, ik.Priority, string.format("%.2f", ik.SmoothTime))
        print(ik.Target, ik.Pole, ik.ChainRoot, ik.EndEffector, ik.Offset == CFrame.identity)
        print(ik:GetChainCount(), ik:GetChainLength(), ik:GetNodeWorldCFrame(1) == CFrame.identity)
        print(ik:GetRawFinalTarget() == CFrame.identity, ik:GetSmoothedFinalTarget() == CFrame.identity)
        print(select(2, pcall(ik.GetNodeWorldCFrame, ik)))
        print(select(2, pcall(ik.GetNodeLocalCFrame, ik, "a")))
        print(select(2, pcall(ik.Solve, ik)))
        ik.Weight, ik.SmoothTime = 5, -2
        print(ik.Weight, ik.SmoothTime)
        "#,
        2,
    );
    assert_eq!(
        printed,
        [
            "Transform true 1 0 0.05",
            "nil nil nil nil true",
            "0 0 true",
            "true true",
            "Argument 1 missing or nil",
            "Unable to cast string to int",
            "The current thread cannot call 'Solve' (lacking capability RobloxScript)",
            "5 -2",
        ]
    );
}

#[test]
fn its_methods_tell_of_its_chain_and_its_aim() {
    let printed = run(
        r#"
        local ik = arm(target)
        frame()
        print(near(rig.LeftHand.Position, target.Position))
        print(ik:GetChainCount(), string.format("%.3f", ik:GetChainLength()))
        -- The joints: the shoulder, which the chest holds, and the wrist.
        print(near(ik:GetNodeWorldCFrame(1).Position, Vector3.new(-0.972, 4.038, 0)))
        print(near(ik:GetNodeLocalCFrame(1).Position, Vector3.new(-0.972, 1.447, 0)))
        print(near(ik:GetNodeLocalCFrame(3).Position, Vector3.new(0, -0.807, 0)))
        local wrist = ik:GetNodeWorldCFrame(3)
        print(near((ik:GetNodeWorldCFrame(2) * ik:GetNodeLocalCFrame(3)).Position, wrist.Position))
        for _, index in { 0, 4, -1, 0 / 0 } do
            assert(ik:GetNodeWorldCFrame(index) == CFrame.identity)
        end
        ik.Type = Enum.IKControlType.Transform
        frame()
        print(near(ik:GetRawFinalTarget().Position, ik:GetNodeWorldCFrame(3).Position))
        ik.SmoothTime = 0.5
        target.Position += Vector3.new(0, 0, 0.5)
        frame()
        print(near(ik:GetRawFinalTarget().Position, ik:GetSmoothedFinalTarget().Position))
        task.wait(3)
        print(near(ik:GetRawFinalTarget().Position, ik:GetSmoothedFinalTarget().Position))
        "#,
        240,
    );
    let wanted = [
        "true", "2 1.729", "true", "true", "true", "true", "true", "false", "true",
    ];
    assert_eq!(printed, wanted);
}

#[test]
fn it_lies_over_the_animation_and_lets_it_go_when_it_is_off() {
    let printed = run(
        r#"
        load("walk"):Play(0)
        local ik = arm(target)
        local swing = rig.RightHand.Position
        local most, moved = 0, 0
        for _ = 1, 20 do
            frame()
            most = math.max(most, (rig.LeftHand.Position - target.Position).Magnitude)
            moved = math.max(moved, (rig.RightHand.Position - swing).Magnitude)
        end
        print(most < 2e-3, moved > 0.1)
        -- Half of the way from where the animation has the hand, at every step.
        ik.Weight = 0.5
        frame()
        local _, off = nil, (rig.LeftHand.Position - target.Position).Magnitude
        frame() frame()
        print(off > 0.3, (rig.LeftHand.Position - target.Position).Magnitude > 0.3)
        ik.Enabled = false
        frame()
        print((rig.LeftHand.Position - target.Position).Magnitude > 0.8)
        "#,
        60,
    );
    assert_eq!(printed, ["true true", "true true", "true"]);
}

#[test]
fn with_no_animation_to_put_it_back_the_pose_stays() {
    let printed = run(
        r#"
        local ik = arm(target)
        frame()
        ik:Destroy()
        frame()
        print(near(rig.LeftHand.Position, target.Position))
        "#,
        10,
    );
    assert_eq!(printed, ["true"]);
}

#[test]
fn stepping_an_animator_solves_its_controls_at_once() {
    let printed = run(
        r#"
        local ik = arm(target)
        animator:StepAnimations(1 / 60)
        print(near(rig.LeftHand.Position, target.Position))
        "#,
        1,
    );
    assert_eq!(printed, ["true"]);
}

#[test]
fn a_rig_out_of_the_world_is_left_alone() {
    let printed = run(
        r#"
        local ik = arm(target)
        rig.Parent = game:GetService("ReplicatedStorage")
        local before = rig.LeftHand.Position
        frame() frame()
        print(rig.LeftHand.Position == before, rig.LeftHand.LeftWrist.Transform == CFrame.identity)
        print(ik:GetChainCount())
        "#,
        10,
    );
    assert_eq!(printed, ["true true", "2"]);
}
