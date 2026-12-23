//! What the tree's own members do with characters and tools: scripts in tools and in a
//! player's containers, scaling a character, and members of one name on several classes.

mod support;

use placewright_core::humanoid::HumanoidState;
use placewright_core::{InstanceId, Value};
use support::World;

const SAY: &str = r#"
    print("start", script.Name)
    while task.wait() do shared[script.Name] = (shared[script.Name] or 0) + 1 end
"#;

/// A script of a class under a new tool, folder or service, by the path a chunk gives.
fn script(world: &World, class: &str, name: &str, parent: InstanceId, context: u32) {
    let mut model = world.model.borrow_mut();
    let id = model.create(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set(id, "Source", Value::string(SAY)).unwrap();
    let context = Value::enum_item("RunContext", context);
    model.set(id, "RunContext", context).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
}

fn find(world: &World, path: &str) -> InstanceId {
    let model = world.model.borrow();
    let mut parts = path.split('.');
    let service = model.service(parts.next().unwrap()).unwrap();
    parts.fold(service, |at, name| {
        let found = model.find_first_child(at, name).unwrap();
        found.unwrap_or_else(|| panic!("no {name} of {path}"))
    })
}

fn player_path(world: &World, rest: &str) -> InstanceId {
    let name = world.model.borrow().name(world.player()).unwrap();
    find(world, &format!("Players.{name}.{rest}"))
}

/// Whether the script of that name ran in the last few steps.
fn runs(world: &World, name: &str) -> bool {
    world.run(&format!("shared[{name:?}] = nil"));
    world.steps(3);
    world.clear_output();
    world.run(&format!("print(shared[{name:?}] ~= nil)"));
    world.printed() == ["true"]
}

/// A tool with a handle, in `ServerStorage`.
const TOOL: &str = r#"
    local tool = Instance.new("Tool")
    tool.Name = "Torch"
    local handle = Instance.new("Part")
    handle.Name, handle.Size = "Handle", Vector3.new(1, 1, 1)
    handle.Parent = tool
    tool.Parent = game:GetService("ServerStorage")
"#;

#[test]
fn a_tools_script_runs_while_the_tool_is_with_a_player() {
    let world = World::joined();
    world.runtime.start_scripts();
    world.steps(30);
    world.run(TOOL);
    let tool = find(&world, "ServerStorage.Torch");
    script(&world, "Script", "Lit", tool, 0);
    assert!(!runs(&world, "Lit"));
    world.run("game.ServerStorage.Torch.Parent = game.Players.LocalPlayer.Backpack");
    assert!(runs(&world, "Lit"), "in the backpack");
    world.clear_output();
    world.run(
        r#"
        local character = game.Players.LocalPlayer.Character
        character.Humanoid:EquipTool(game.Players.LocalPlayer.Backpack.Torch)
        "#,
    );
    world.steps(2);
    assert!(world.printed().is_empty(), "it is the same run");
    assert!(runs(&world, "Lit"), "in the hand");
    world.run("game.Players.LocalPlayer.Character.Torch.Parent = game.ServerStorage");
    assert!(!runs(&world, "Lit"), "put away");
    world.run("game.ServerStorage.Torch.Parent = game.Players.LocalPlayer.Character");
    assert!(runs(&world, "Lit"), "straight into the hand");
}

#[test]
fn scripts_run_in_a_players_containers_and_not_in_the_starter_ones() {
    let world = World::joined();
    world.runtime.start_scripts();
    world.runtime.start_client_scripts(world.player());
    world.steps(5);
    for class in ["StarterPack", "StarterPlayer"] {
        world.model.borrow_mut().create_service(class).unwrap();
    }
    {
        let mut model = world.model.borrow_mut();
        let scripts = model.create_unchecked("StarterCharacterScripts").unwrap();
        let starter = model.service("StarterPlayer");
        model.set_parent(scripts, starter).unwrap();
    }
    let character = find(&world, "StarterPlayer.StarterCharacterScripts");
    let places = [
        // The place, and whether a Script, a LocalScript and a Script of the client run.
        (
            "StarterPack",
            find(&world, "StarterPack"),
            [false, false, false],
        ),
        (
            "StarterGear",
            player_path(&world, "StarterGear"),
            [false, false, false],
        ),
        ("StarterCharacterScripts", character, [false, false, true]),
        (
            "PlayerGui",
            player_path(&world, "PlayerGui"),
            [false, true, true],
        ),
        (
            "Backpack",
            player_path(&world, "Backpack"),
            [true, true, true],
        ),
    ];
    for (place, parent, expected) in places {
        let kinds = [("Script", 0), ("LocalScript", 0), ("Script", 2)];
        for ((class, context), expected) in kinds.into_iter().zip(expected) {
            let name = format!("{place}{class}{context}");
            script(&world, class, &name, parent, context);
            assert_eq!(runs(&world, &name), expected, "{name}");
            let away = format!("game:FindFirstChild({name:?}, true)");
            world.run(&format!("{away}.Parent = game:GetService('ServerStorage')"));
            assert!(!runs(&world, &name), "{name} away");
        }
    }
}

const HAT: &str = r#"
    local hat = Instance.new("Accessory")
    hat.Name = "Cap"
    local handle = Instance.new("Part")
    handle.Name, handle.Size = "Handle", Vector3.new(1, 1, 2)
    local at = Instance.new("Attachment")
    at.Name, at.Position = "HatAttachment", Vector3.new(0, -0.5, 0)
    at.Parent = handle
    handle.Parent = hat
    game.Players.LocalPlayer.Character.Humanoid:AddAccessory(hat)
"#;

/// Where the hat, the head and the feet are, and how large, from the character's root.
const MEASURE: &str = r#"
    local character = game.Players.LocalPlayer.Character
    local root = character.HumanoidRootPart
    local hat = character.Cap.Handle
    local function apart(a, b) return (a.WorldPosition - b.WorldPosition).Magnitude < 0.01 end
    print(character:GetScale(), apart(hat.HatAttachment, character.Head.HatAttachment))
    print(string.format("%.2f %.2f", hat.Size.Z, (character.Head.Position - root.Position).Y))
    print(string.format("%.2f", character.Humanoid.HipHeight))
"#;

fn measured(world: &World) -> (Vec<String>, [f32; 3]) {
    world.clear_output();
    world.run(MEASURE);
    let lines = world.printed();
    let numbers: Vec<f32> = lines[1..]
        .iter()
        .flat_map(|line| line.split(' '))
        .map(|n| n.parse().unwrap())
        .collect();
    (lines, [numbers[0], numbers[1], numbers[2]])
}

#[test]
fn a_character_is_scaled_with_what_it_wears() {
    let world = World::joined();
    world.steps(30);
    world.run(HAT);
    world.steps(5);
    let (lines, before) = measured(&world);
    assert_eq!(lines[0], "1 true");
    let feet = world.position()[1];
    world.run("game.Players.LocalPlayer.Character:ScaleTo(2)");
    world.steps(60);
    let (lines, after) = measured(&world);
    assert_eq!(lines[0], "2 true");
    for (before, after) in before.into_iter().zip(after) {
        assert!((after - 2.0 * before).abs() < 0.03, "{before} {after}");
    }
    assert_eq!(world.state(), HumanoidState::Running);
    assert!(world.position()[1] > feet + 1.0, "it stands on longer legs");
    world.run("game.Players.LocalPlayer.Character:ScaleTo(1)");
    world.steps(60);
    let (lines, again) = measured(&world);
    assert_eq!((&*lines[0], again), ("1 true", before));
    assert!((world.position()[1] - feet).abs() < 0.05);
}

#[test]
fn a_seated_character_is_scaled_in_its_seat() {
    let world = World::joined();
    world.steps(30);
    world.run(HAT);
    world.run(
        r#"
        local seat = Instance.new("Seat")
        seat.Name, seat.Anchored, seat.Size = "Chair", true, Vector3.new(2, 1, 2)
        seat.CFrame = CFrame.new(0, 1.5, -20)
        seat.Parent = workspace
        seat:Sit(game.Players.LocalPlayer.Character.Humanoid)
        "#,
    );
    world.steps(5);
    assert_eq!(world.state(), HumanoidState::Seated);
    let low = world.position();
    world.run("game.Players.LocalPlayer.Character:ScaleTo(2)");
    world.steps(30);
    assert_eq!(world.state(), HumanoidState::Seated);
    let high = world.position();
    assert_eq!([high[0], high[2]], [low[0], low[2]]);
    // Its root part, 2 studs high before, is as far above the seat as it was.
    assert!((high[1] - low[1] - 1.0).abs() < 0.01, "{low:?} {high:?}");
    let (lines, _) = measured(&world);
    assert_eq!(lines[0], "2 true");
    world.clear_output();
    world.run("print(workspace.Chair.Size, workspace.Chair.Position)");
    assert_eq!(world.printed(), ["2, 1, 2 0, 1.5, -20"]);
}

#[test]
fn members_of_one_name_go_by_the_class() {
    let world = World::joined();
    world.steps(10);
    world.clear_output();
    world.run(
        r#"
        local player = game.Players.LocalPlayer
        local character, humanoid = player.Character, player.Character.Humanoid
        print(humanoid.RootPart, player:GetFullName(), humanoid:HasTag("x"), player:IsA("Player"))
        print(game.Players:GetPlayerFromCharacter(character) == player, #game.Players:GetPlayers())
        character:AddTag("Hero")
        print(#game:GetService("CollectionService"):GetTagged("Hero"), character:GetPivot() == humanoid.RootPart.CFrame)
        humanoid:MoveTo(Vector3.new(0, 0, -50))
        local before = character:GetPivot().Position
        print((character:GetPivot().Position - before).Magnitude)
        character:MoveTo(Vector3.new(30, 50, 0))
        print(character:GetPivot().X)
        print(pcall(function() return workspace.MoveTo end) == false)
        for _, class in { "IntValue", "ObjectValue" } do
            local value = Instance.new(class)
            value.Changed:Connect(function(new) print(class, new) end)
            value.Value = if class == "IntValue" then 7 else character.Head
        end
        "#,
    );
    let name = world
        .model
        .borrow()
        .name(world.player())
        .unwrap()
        .to_string();
    let mut printed = world.printed();
    let last = printed.split_off(1);
    assert_eq!(
        printed,
        [format!("HumanoidRootPart Players.{name} false true")]
    );
    assert_eq!(
        last,
        [
            "true 1",
            "1 true",
            "0",
            "30",
            "false",
            "IntValue 7",
            "ObjectValue Head"
        ]
    );
}
