//! Tools: from the starter pack to the hand, used, dropped and picked up.

mod support;

use support::{baseplate, World};

const PACK: &str = r#"
local function tool(name)
    local tool = Instance.new("Tool")
    tool.Name = name
    local handle = Instance.new("Part")
    handle.Name, handle.Size = "Handle", Vector3.new(1, 1, 4)
    handle.Parent = tool
    tool.GripPos = Vector3.new(0, 0, 1)
    return tool
end
tool("Sword").Parent = game:GetService("StarterPack")
tool("Torch").Parent = game:GetService("StarterPack")
"#;

const WATCH: &str = r#"
local player = game.Players.LocalPlayer
for _, tool in player.Backpack:GetChildren() do
    for _, name in { "Equipped", "Unequipped", "Activated", "Deactivated" } do
        tool[name]:Connect(function() print(tool, name) end)
    end
end
"#;

fn armed() -> World {
    let world = World::over(baseplate());
    world.run(PACK);
    world.join();
    world.steps(30);
    world.run(WATCH);
    world
}

#[test]
fn a_tool_is_held_in_the_right_hand_used_and_put_away() {
    let world = armed();
    world.run(
        r#"
        local player = game.Players.LocalPlayer
        local character = player.Character
        local sword, torch = player.Backpack.Sword, player.Backpack.Torch
        sword:Activate()
        character.Humanoid:EquipTool(sword)
        print(sword.Parent, character.RightHand.RightGrip.Part1.Parent)
        sword:Activate()
        sword:Deactivate()
        character.Humanoid:EquipTool(torch)
        print(sword.Parent, torch.Parent)
        "#,
    );
    world.steps(3);
    world.run(
        r#"
        local character = game.Players.LocalPlayer.Character
        local gap = (character.Torch.Handle.Position - character.RightHand.Position).Magnitude
        print(gap > 0.5 and gap < 2)
        character.Humanoid:UnequipTools()
        print(character.RightHand:FindFirstChild("RightGrip"), #game.Players.LocalPlayer.Backpack:GetChildren())
        "#,
    );
    world.steps(2);
    let mut printed = world.printed();
    printed.retain(|line| line.contains(' ') && line.starts_with(['S', 'T']));
    assert_eq!(
        printed,
        [
            "Sword Equipped",
            "Sword Activated",
            "Sword Deactivated",
            "Sword Unequipped",
            "Torch Equipped",
            "Torch Unequipped",
        ]
    );
    let printed = world.printed();
    for line in ["Player Sword", "Backpack Player", "true", "nil 2"] {
        assert!(printed.iter().any(|l| l == line), "{line}: {printed:?}");
    }
}

#[test]
fn parenting_a_tool_to_the_character_equips_it_and_a_new_life_gives_new_ones() {
    let world = armed();
    world.run(
        r#"
        local player = game.Players.LocalPlayer
        player.Backpack.Sword.Parent = player.Character
        print(player.Character.RightHand:FindFirstChild("RightGrip") ~= nil)
        local keep = Instance.new("Tool")
        keep.Name = "Keepsake"
        keep.Parent = player.StarterGear
        player.Character.Humanoid.Health = 0
        "#,
    );
    world.steps(3);
    world.run("print(#game.Players.LocalPlayer.Backpack:GetChildren())");
    world.steps(200);
    world.run(
        r#"
        local names = {}
        for _, tool in game.Players.LocalPlayer.Backpack:GetChildren() do
            table.insert(names, tool.Name)
        end
        print(table.concat(names, " "))
        "#,
    );
    assert_eq!(
        world.printed(),
        [
            "true",
            "Sword Equipped",
            "Sword Unequipped",
            "2",
            "Sword Torch Keepsake"
        ]
    );
}

#[test]
fn a_dropped_tool_is_picked_up_by_who_touches_it() {
    let world = armed();
    world.run(
        r#"
        local player = game.Players.LocalPlayer
        player.Character.Humanoid:EquipTool(player.Backpack.Sword)
        "#,
    );
    world.steps(2);
    world.run("game.Players.LocalPlayer.Character.Sword.Parent = workspace");
    world.steps(90);
    world.run("print(game.Players.LocalPlayer.Character:FindFirstChild('Sword'), workspace:FindFirstChild('Sword'))");
    world
        .run("game.Players.LocalPlayer.Character.Humanoid:MoveTo(workspace.Sword.Handle.Position)");
    world.steps(90);
    world.run("print(game.Players.LocalPlayer.Character:FindFirstChild('Sword'))");
    let mut printed = world.printed();
    printed.retain(|line| !line.contains("quipped"));
    assert_eq!(printed, ["nil Sword", "Sword"]);
}
