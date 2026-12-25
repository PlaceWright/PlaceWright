//! Copying, clearing and looking up and down the tree, `Debris`, and what `RunService`
//! says of the side a script runs on.

mod support;

use placewright_script::User;
use support::World;

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    assert_eq!(World::real().printed(source), expected);
}

#[test]
fn clone_copies_everything_and_points_inside_itself() {
    prints(
        "local gui = Instance.new('Frame') gui.Name = 'Gui' gui.Parent = workspace
        gui.BackgroundColor3 = Color3.new(1, 0, 0)
        local label = Instance.new('TextLabel', gui) label.Text = 'hello'
        local inner = Instance.new('ObjectValue', gui) inner.Name = 'Inner' inner.Value = label
        local outer = Instance.new('ObjectValue', gui) outer.Name = 'Outer' outer.Value = workspace
        gui:SetAttribute('Level', 3)
        local copy = gui:Clone()
        print(copy, copy.Parent, copy ~= gui, copy.BackgroundColor3, #copy:GetChildren())
        print(copy.TextLabel.Text, copy.TextLabel ~= label)
        print(copy.Inner.Value == copy.TextLabel, copy.Outer.Value == workspace)
        copy:SetAttribute('Level', 4) print(gui:GetAttribute('Level'), copy:GetAttribute('Level'))",
        &["Gui nil true 1, 0, 0 3", "hello true", "true true", "3 4"],
    );
}

#[test]
fn clone_leaves_out_what_is_not_archivable() {
    prints(
        "local box = Instance.new('Folder')
        local a, b = Instance.new('Part', box), Instance.new('Part', box)
        a.Archivable = false
        print(#box:Clone():GetChildren(), a:Clone())",
        &["1 nil"],
    );
    World::real().refuses(&[
        ("workspace:Clone()", "Workspace cannot be cloned"),
        ("game:Clone()", "DataModel cannot be cloned"),
    ]);
}

#[test]
fn clear_all_children_destroys_them() {
    prints(
        "local box = Instance.new('Folder', workspace)
        local part = Instance.new('Part', box) Instance.new('Fire', part)
        part.Destroying:Connect(function() print('gone') end)
        box:ClearAllChildren()
        print(#box:GetChildren(), #part:GetChildren(), pcall(function() part.Parent = box end))",
        &[
            "0 0 false test:5: The Parent property of Part is locked, current parent: NULL, new parent Folder",
            "gone",
        ],
    );
}

#[test]
fn looking_up_and_down() {
    prints(
        "local car = Instance.new('Model', workspace) car.Name = 'Car'
        local seat = Instance.new('Folder', car) seat.Name = 'Seat'
        local deep = Instance.new('WedgePart', seat)
        local part = Instance.new('Part', car)
        print(deep:FindFirstAncestor('Car'), deep:FindFirstAncestor('WedgePart'))
        print(deep:FindFirstAncestorOfClass('Model'), deep:FindFirstAncestorOfClass('PVInstance'))
        print(deep:FindFirstAncestorWhichIsA('PVInstance'), deep:FindFirstAncestorWhichIsA('Part'))
        print(car:FindFirstChildWhichIsA('BasePart'), car:FindFirstChildWhichIsA('BasePart', true), car:FindFirstChildWhichIsA('Fire'))
        print(car:IsAncestorOf(deep), deep:IsAncestorOf(car), car:IsAncestorOf(car))",
        &[
            "Car nil",
            "Car nil",
            "Car nil",
            "Part WedgePart nil",
            "true false false",
        ],
    );
}

#[test]
fn debris_destroys_after_a_while() {
    let world = World::real();
    world.run(
        "local debris = game:GetService('Debris')
        for name, time in { Brief = 0.5, Longer = 1 } do
            local part = Instance.new('Part', workspace) part.Name = name
            debris:AddItem(part, time)
        end
        local usual = Instance.new('Part', workspace) usual.Name = 'Usual'
        debris:AddItem(usual)",
    );
    let left = || {
        world.printed(
            "print(workspace:FindFirstChild('Brief'), workspace:FindFirstChild('Longer'), workspace:FindFirstChild('Usual'))",
        )
    };
    world.steps(29);
    assert_eq!(left(), ["Brief Longer Usual"]);
    world.steps(1);
    assert_eq!(left(), ["nil Longer Usual"]);
    world.steps(30);
    assert_eq!(left(), ["nil nil Usual"]);
    world.steps(539);
    assert_eq!(left(), ["nil nil Usual"]);
    world.steps(1);
    assert_eq!(left(), ["nil nil nil"]);
}

#[test]
fn debris_holds_a_thousand() {
    prints(
        "local debris, box = game:GetService('Debris'), Instance.new('Folder', workspace)
        for i = 1, 1003 do debris:AddItem(Instance.new('Folder', box), 100) end
        print(#box:GetChildren())",
        &["1000"],
    );
}

const SIDES: &str = "local run = game:GetService('RunService')
    print(run:IsServer(), run:IsClient(), run:IsStudio(), run:IsRunning())";

#[test]
fn run_service_knows_its_side() {
    let world = World::real();
    assert_eq!(world.printed(SIDES), ["true false false true"]);
    // One that plays a whole game by itself is both sides.
    let user = User::default();
    world.runtime.add_local_player(&user).unwrap();
    assert_eq!(world.printed(SIDES), ["true true false true"]);

    let client = World::real();
    client.runtime.follow_server();
    assert_eq!(client.printed(SIDES), ["false true false true"]);
}

#[test]
fn a_method_of_one_class_is_not_a_member_of_another() {
    World::real().refuses(&[(
        "workspace.TweenPosition",
        "TweenPosition is not a valid member of Workspace \"Workspace\"",
    )]);
}
