//! What a step does for the world a `ViewportFrame` shows.

mod support;

use support::{playing, run};

const FRAME: &str = r#"
local screen = Instance.new("ScreenGui")
local frame = Instance.new("ViewportFrame")
frame.Name = "View"
frame.Parent = screen
screen.Parent = game:GetService("StarterGui")
local function rig(parent)
    local model = Instance.new("Model")
    local root = part({ Name = "Root", Anchored = true, Position = Vector3.new(0, 50, 0), Parent = model })
    local arm = part({ Name = "Arm", Parent = model })
    model.PrimaryPart = root
    local joint = Instance.new("Motor6D")
    joint.Part0, joint.Part1 = root, arm
    joint.C0 = CFrame.new(0, 4, 0)
    joint.Parent = root
    model.Parent = parent
    return model, arm
end
"#;

#[test]
fn an_animation_plays_on_a_rig_in_a_world_model() {
    let world = playing();
    let source = r#"
        local world = Instance.new("WorldModel")
        world.Parent = frame
        local model, arm = rig(world)
        local _, loose = rig(frame)
        local controller = Instance.new("AnimationController")
        controller.Parent = model
        local animator = Instance.new("Animator")
        animator.Parent = controller

        local sequence = Instance.new("KeyframeSequence")
        sequence.Loop = true
        for _, at in { 0, 1 } do
            local keyframe = Instance.new("Keyframe")
            keyframe.Time = at
            local base, moved = Instance.new("Pose"), Instance.new("Pose")
            base.Name, moved.Name = "Root", "Arm"
            moved.CFrame = CFrame.new(0, 0, 3)
            moved.Parent = base
            base.Parent = keyframe
            keyframe.Parent = sequence
        end
        local animation = Instance.new("Animation")
        animation.AnimationId =
            game:GetService("KeyframeSequenceProvider"):RegisterKeyframeSequence(sequence)
        local track = animator:LoadAnimation(animation)
        track:Play(0)
        task.wait(0.5)
        near("the arm", arm.Position, Vector3.new(0, 54, 3), 0.01)
        -- Nothing falls there, and joints hold only in a WorldModel.
        near("the root", model.PrimaryPart.Position, Vector3.new(0, 50, 0), 0.001)
        near("one in none", loose.Position, Vector3.zero, 0.001)
        print("done")
    "#;
    run(&world, &format!("{FRAME}{source}"), 60);
    assert_eq!(world.printed(), ["done"]);
}

#[test]
fn a_viewport_keeps_where_its_camera_is_for_the_other_side() {
    let world = playing();
    run(
        &world,
        &format!(
            "{FRAME}
            local camera = Instance.new('Camera')
            camera.CFrame = CFrame.new(1, 2, 3)
            camera.FieldOfView = 30
            frame.CurrentCamera = camera"
        ),
        0,
    );
    placewright_simulation::step(&world.runtime, &|_| true);
    let model = world.runtime.model().borrow();
    let frame = model.instances_of("ViewportFrame").next().unwrap();
    let kept = model.read(frame);
    assert_eq!(
        kept.cframe("CameraCFrame").unwrap().position,
        [1.0, 2.0, 3.0]
    );
    let angle = kept.number("CameraFieldOfView", 0.0).to_degrees();
    assert!((angle - 30.0).abs() < 1e-3);
}
