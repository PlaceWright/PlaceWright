//! Attachments, constraints and welds as a script sees them: where they are, what they
//! measure and what can be set while the game runs.

use crate::support::World;

const TWO: &str = "local a, b = Instance.new('Part'), Instance.new('Part')
    a.Anchored = true b.Anchored = true
    a.CFrame = CFrame.new(0, 10, 0) b.CFrame = CFrame.new(3, 14, 0)
    a.Parent = workspace b.Parent = workspace
    local a0, a1 = Instance.new('Attachment', a), Instance.new('Attachment', b)
    local function join(class)
        local it = Instance.new(class)
        it.Attachment0 = a0 it.Attachment1 = a1 it.Parent = workspace
        return it
    end
    ";

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    World::real().prints(&format!("{TWO}{source}"), expected);
}

#[test]
fn an_attachment_is_where_its_part_carries_it() {
    prints(
        "a0.Position = Vector3.new(1, 0, 0)
        a.CFrame = CFrame.new(0, 10, 0) * CFrame.Angles(0, math.rad(90), 0)
        local at = a0.WorldPosition
        print(math.round(at.X), math.round(at.Y), math.round(at.Z))
        local nested = Instance.new('Attachment', a0) nested.Position = Vector3.new(0, 2, 0)
        print(math.round(nested.WorldPosition.Y), math.round(nested.WorldCFrame.Y))",
        &["0 10 -1", "12 12"],
    );
}

#[test]
fn what_hangs_from_a_bone_goes_by_its_transform() {
    prints(
        "local high = Instance.new('Bone', a) high.CFrame = CFrame.new(0, 1, 0)
        high.Transform = CFrame.new(0, 0, 5) a.CFrame = CFrame.new(10, 0, 0)
        local low = Instance.new('Bone', high) low.CFrame = CFrame.new(0, 1, 0)
        low.Transform = CFrame.new(0, 0, 7)
        local tip = Instance.new('Attachment', low) tip.CFrame = CFrame.new(0, 1, 0)
        print(low.WorldPosition, low.TransformedWorldCFrame.Position)
        print(tip.WorldPosition, low.TransformedCFrame.Position)",
        &["10, 2, 5 10, 2, 12", "10, 3, 12 0, 1, 7"],
    );
}

#[test]
fn an_attachment_can_be_put_somewhere_in_the_world() {
    prints(
        "a0.WorldPosition = Vector3.new(5, 10, 0) print(a0.Position)
        a0.WorldCFrame = CFrame.new(0, 11, 0) print(a0.CFrame.Position)
        a0.Axis = Vector3.new(0, 1, 0) print(a0.Axis, a0.WorldAxis)",
        &["5, 0, 0", "0, 1, 0", "0, 1, 0 0, 1, 0"],
    );
}

#[test]
fn an_attachment_knows_its_constraints() {
    prints(
        "local rope = join('RopeConstraint') join('RodConstraint')
        print(#a0:GetConstraints(), #a1:GetConstraints())
        rope:Destroy() print(#a0:GetConstraints())",
        &["2 2", "1"],
    );
}

#[test]
fn constraints_measure_what_is_between_their_attachments() {
    prints(
        "print(join('RopeConstraint').CurrentDistance, join('RodConstraint').CurrentDistance)
        print(join('SpringConstraint').CurrentLength)
        print(join('PrismaticConstraint').CurrentPosition)
        local hinge = join('HingeConstraint')
        b.CFrame = CFrame.new(3, 14, 0) * CFrame.Angles(math.rad(30), 0, 0)
        print(math.round(hinge.CurrentAngle), hinge.Active)
        hinge.Enabled = false print(hinge.Active)",
        &["5 5", "5", "3", "30 true", "false"],
    );
    World::real().refuses(&[(
        "(function() Instance.new('HingeConstraint').CurrentAngle = 3 end)()",
        "Unable to assign property CurrentAngle. Property is read only",
    )]);
}

#[test]
fn everything_about_a_constraint_can_be_set() {
    prints(
        "local hinge = join('HingeConstraint')
        hinge.ActuatorType = Enum.ActuatorType.Servo hinge.AngularSpeed = 2
        hinge.ServoMaxTorque = 1e6 hinge.TargetAngle = 45 hinge.LimitsEnabled = true
        hinge.Color = BrickColor.new('Bright red') hinge.Visible = true
        print(hinge.ActuatorType, hinge.TargetAngle, hinge.Color, hinge.Visible)
        local ball = join('BallSocketConstraint') ball.MaxFrictionTorque = 12
        print(ball.MaxFrictionTorque)
        local align = join('AlignPosition') align.Mode = Enum.PositionAlignmentMode.OneAttachment
        align.Position = Vector3.new(1, 2, 3) print(align.Position)
        local move = join('LinearVelocity') move.VectorVelocity = Vector3.new(0, 5, 0)
        move.RelativeTo = Enum.ActuatorRelativeTo.World print(move.VectorVelocity)",
        &[
            "Enum.ActuatorType.Servo 45 Bright red true",
            "12",
            "1, 2, 3",
            "0, 5, 0",
        ],
    );
}

#[test]
fn a_weld_is_made_and_let_go_by_a_script() {
    prints(
        "local weld = Instance.new('WeldConstraint') weld.Part0 = a weld.Part1 = b
        weld.Parent = a
        print(weld.Enabled, weld.Active, weld.Part0 == a, weld.Part1 == b)
        weld.Enabled = false print(weld.Active)",
        &["true true true true", "false"],
    );
}

const DRAG: &str = "local part = Instance.new('Part', workspace)
    part.CFrame = CFrame.new(1, 2, 3) * CFrame.Angles(0, math.rad(90), 0)
    local drag = Instance.new('DragDetector', part)
    local function near(a, b) return (a - b).Magnitude < 1e-4 end ";

#[test]
fn an_axis_in_the_world_turns_the_detector() {
    let printed = World::real().printed(&format!(
        "{DRAG}
        for _, axis in {{Vector3.xAxis, Vector3.zAxis, Vector3.new(1, 1, 0).Unit}} do
            drag.WorldAxis = axis
            print(near(drag.WorldAxis, axis),
                near(part.CFrame:VectorToWorldSpace(drag.Axis), axis))
        end
        drag.WorldAxis = Vector3.yAxis
        drag.WorldSecondaryAxis = Vector3.xAxis
        print(near(drag.WorldAxis, Vector3.yAxis), near(drag.WorldSecondaryAxis, Vector3.xAxis))
        local other = Instance.new('Part', workspace)
        other.CFrame = CFrame.new(4, 5, 6)
        drag.ReferenceInstance = other
        print(drag:GetReferenceFrame() == other.CFrame)"
    ));
    assert_eq!(
        printed,
        ["true true", "true true", "true true", "true true", "true"]
    );
}

#[test]
fn what_is_no_function_is_refused_and_a_connection_ends_with_its_detector() {
    let world = World::real();
    world.run(&format!("{DRAG} _G.drag = drag"));
    world.refuses(&[
        (
            "_G.drag:AddConstraintFunction()",
            "Argument 1 missing or nil",
        ),
        (
            "_G.drag:AddConstraintFunction(1)",
            "Argument 2 missing or nil",
        ),
        (
            "_G.drag:AddConstraintFunction(1, 2)",
            "Unable to cast double to Function",
        ),
        (
            "_G.drag:SetDragStyleFunction()",
            "Argument 1 missing or nil",
        ),
        (
            "_G.drag:SetPermissionPolicyFunction('a')",
            "Unable to cast string to Function",
        ),
    ]);
    let printed = world.printed(
        "local held = _G.drag:AddConstraintFunction(1, function() end)
        print(held.Connected)
        held:Disconnect()
        print(held.Connected)
        held = _G.drag:AddConstraintFunction(1, function() end)
        _G.drag:SetDragStyleFunction(nil)
        _G.drag:Destroy()
        print(held.Connected)",
    );
    assert_eq!(printed, ["true", "false", "false"]);
}
