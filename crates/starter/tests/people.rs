//! The default scripts that show tools and names, and the tracks of sitting, climbing
//! and holding.

mod support;

use placewright_script::{InputEvent, Key, MouseButton};
use placewright_starter::defaults::Wanted;
use support::{place, World};

const TOOLS: &str = r#"
for _, name in { "Sword", "Torch" } do
    local tool = Instance.new("Tool")
    tool.Name = name
    local handle = Instance.new("Part")
    handle.Name, handle.Size = "Handle", Vector3.new(1, 1, 4)
    handle.Parent = tool
    tool.Parent = game.Players.LocalPlayer.Backpack
    tool.Activated:Connect(function() print("used", tool) end)
    tool.Deactivated:Connect(function() print("done", tool) end)
end
"#;

fn press(world: &World, key: Key) {
    world.key(key, true);
    world.frames(2);
    world.key(key, false);
    world.frames(2);
}

#[test]
fn the_number_keys_the_mouse_and_backspace_work_the_tools() {
    let world = World::new();
    world.frames(30);
    world.eval(TOOLS);
    world.frames(2);
    let held = || {
        let found =
            world.eval("print(game.Players.LocalPlayer.Character:FindFirstChildOfClass('Tool'))");
        found[0].clone()
    };
    let slots = world.eval(
        r#"
        local gui = game.Players.LocalPlayer.PlayerGui.DefaultTools
        for _, slot in gui:GetChildren() do print(slot.Text, slot.Visible) end
        "#,
    );
    assert_eq!(slots, ["Sword true", "Torch true"]);
    press(&world, Key::One);
    assert_eq!(held(), "Sword");
    world.frames(20);
    assert_eq!(world.playing(), ["idle", "toolnone"]);
    press(&world, Key::Two);
    assert_eq!(held(), "Torch");
    world.clear_output();
    world.push(InputEvent::MouseButtonDown(MouseButton::Left));
    world.frames(1);
    world.push(InputEvent::MouseButtonUp(MouseButton::Left));
    world.frames(1);
    assert_eq!(world.printed(), ["used Torch", "done Torch"]);
    press(&world, Key::Two);
    assert_eq!(held(), "nil");
    press(&world, Key::One);
    press(&world, Key::Backspace);
    assert_eq!(held(), "nil");
    assert_eq!(
        world.eval("print(workspace.Sword.Handle.Position.Y > 0)"),
        ["true"]
    );
}

#[test]
fn it_shows_that_it_sits_and_climbs() {
    let world = World::new();
    world.frames(30);
    world.eval("game.Players.LocalPlayer.Character.Humanoid.Sit = true");
    world.frames(30);
    assert_eq!(world.playing(), ["idle", "sit"]);
    world.key(Key::Space, true);
    world.frames(3);
    world.key(Key::Space, false);
    world.frames(60);
    assert_eq!(world.playing(), ["idle"]);

    world.eval(
        r#"
        local truss = Instance.new("TrussPart")
        truss.Anchored, truss.Size, truss.Position = true, Vector3.new(2, 40, 2), Vector3.new(0, 20, -8)
        truss.Parent = workspace
        "#,
    );
    world.key(Key::W, true);
    world.frames(60);
    assert_eq!(world.playing(), ["climb", "idle"]);
}

#[test]
fn a_name_is_shown_over_another_character_within_its_distance() {
    let world = World::over(place(), Wanted::ALL);
    world.frames(5);
    world.eval(
        r#"
        local npc = Instance.new("Model")
        npc.Name = "Guard"
        for _, name in { "HumanoidRootPart", "Head" } do
            local part = Instance.new("Part")
            part.Name, part.Anchored = name, true
            part.Position = Vector3.new(0, if name == "Head" then 6 else 4, -20)
            part.Parent = npc
        end
        local humanoid = Instance.new("Humanoid")
        humanoid.RequiresNeck = false
        humanoid.Parent = npc
        npc.Parent = workspace
        "#,
    );
    let shown = || {
        world.frames(10);
        world.eval(
            r#"
            local sign = game.Players.LocalPlayer.PlayerGui:FindFirstChild("DefaultName")
            print(sign and sign.Enabled and sign.Label.Visible and sign.Label.Text, sign and sign.Health.Visible)
            "#,
        )
    };
    assert_eq!(shown(), ["Guard false"]);
    world.eval("workspace.Guard.Humanoid.DisplayName = 'Watchman'");
    world.eval("workspace.Guard.Humanoid.Health = 40");
    assert_eq!(shown(), ["Watchman true"]);
    // The viewer's own distance counts, unless the one looked at says its own does.
    world.eval("game.Players.LocalPlayer.Character.Humanoid.NameDisplayDistance = 5");
    assert_eq!(shown(), ["false true"]);
    world.eval(
        "workspace.Guard.Humanoid.DisplayDistanceType = Enum.HumanoidDisplayDistanceType.Subject",
    );
    assert_eq!(shown(), ["Watchman true"]);
    world.eval(
        "workspace.Guard.Humanoid.DisplayDistanceType = Enum.HumanoidDisplayDistanceType.None",
    );
    assert_eq!(shown(), ["false true"]);
}
