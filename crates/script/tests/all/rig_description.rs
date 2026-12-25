//! `HumanoidRigDescription` and `DigitsRigDescription` as scripts use them.

mod support;

use support::rig::World;

#[test]
fn a_description_gives_its_joints_by_name() {
    let world = World::new();
    world.run(
        r#"
        local body = Instance.new("HumanoidRigDescription")
        print(#body:GetJointNames(), #body:GetR15JointNames(), table.concat(body:GetR6JointNames(), " "))
        print(table.concat(body:GetJointNames(), " ", 1, 8))
        print(table.concat(body:GetR15JointNames(), " ", 1, 5))
        body.LeftKnee = rig.LeftLowerLeg.LeftKnee
        print(body:GetJointFromName("leftknee"), body:GetJointFromName("LeftLowerLeg"))
        print(body:GetJointFromName("RightKnee"), body:GetJointFromName("Tail"))
    "#,
    );
    world.steps(1);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "22 15 Root Neck LeftShoulder RightShoulder LeftHip RightHip",
            "Root Waist Spine Chest Neck HeadBase LeftClavicle LeftShoulder",
            "Root Waist Neck LeftShoulder LeftElbow",
            "LeftKnee LeftKnee",
            "nil nil",
        ]
    );
}

#[test]
fn a_described_rig_plays_an_r15_animation_with_joints_of_its_own_names() {
    let world = World::new();
    world.run(
        r#"
        local sequence = Instance.new("KeyframeSequence")
        local keyframe = Instance.new("Keyframe")
        local pose = Instance.new("Pose")
        pose.Name = "Head"
        pose.CFrame = CFrame.new(0, 2, 0)
        keyframe:AddPose(pose)
        sequence:AddKeyframe(keyframe)
        local animation = Instance.new("Animation")
        animation.AnimationId = game:GetService("KeyframeSequenceProvider"):RegisterKeyframeSequence(sequence)
        rig.Head.Name = "Skull"
        local neck = rig.Skull.Neck
        local track = animator:LoadAnimation(animation)
        track:Play(0)
        frame()
        local before = neck.Transform.Position.Y
        local body = Instance.new("HumanoidRigDescription")
        body.Neck = neck
        body.Parent = rig
        frame()
        print(before, neck.Transform.Position.Y > 1)
    "#,
    );
    world.steps(6);
    world.assert_no_errors();
    assert_eq!(world.prints(), ["0 true"]);
}

#[test]
fn a_hand_holds_its_fingers_as_a_script_says() {
    let world = World::new();
    world.run(
        r#"
        local hand = Instance.new("DigitsRigDescription")
        hand.Side = Enum.DigitsRigDescriptionSide.Left
        local above, bones = rig.LeftHand, {}
        for at = 1, 3 do
            local bone = Instance.new("Bone")
            bone.Name = "LeftHandIndex" .. at
            bone.CFrame = CFrame.new(-0.2, 0, 0)
            bone.Parent = above
            hand["Index" .. at] = bone
            above, bones[at] = bone, bone
        end
        hand.Parent = rig
        print(hand:GetFingerControl(2), hand:GetFingerTip(2))
        hand:SetFingerControl(2, Vector3.new(0.5, 7, 0))
        print(hand:GetFingerControl(2), hand:GetFingerControl(3))
        print(bones[1].Transform ~= CFrame.identity, bones[3].Transform ~= CFrame.identity)
        hand:SetFingerTip(2, bones[1].WorldPosition + Vector3.new(-9, 0, 0))
        local control = hand:GetFingerControl(2)
        print(control.X > 0.99, math.abs(control.Y) < 0.01)
        print(pcall(hand.SetFingerControl, hand, 6, Vector3.zero))
    "#,
    );
    world.steps(1);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "1, 0, 0 0, 0, 0",
            "0.5, 1, 0 1, 0, 0",
            "true true",
            "true true",
            "false fingerIndex must be from 1 (Thumb) to 5 (Pinky)",
        ]
    );
}
