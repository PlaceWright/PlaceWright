//! Characters that are no player's, which the client of a player near them simulates.

use super::*;

/// The pair, with a character that is no player's, called Bot, beside the player.
fn pair() -> Pair {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.server.run_source(
        "make",
        r#"
        local bot = Instance.new("Model")
        bot.Name = "Bot"
        local root = Instance.new("Part")
        root.Name = "HumanoidRootPart"
        root.Size = Vector3.new(2, 2, 1)
        root.Position = Vector3.new(10, 4, 0)
        root.Parent = bot
        local head = Instance.new("Part")
        head.Name = "Head"
        head.Size = Vector3.new(1, 1, 1)
        head.Position = Vector3.new(10, 5.5, 0)
        head.Parent = bot
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = root, head, head
        local humanoid = Instance.new("Humanoid")
        humanoid.HipHeight = 2
        humanoid.Parent = bot
        bot.PrimaryPart = root
        bot.Parent = workspace
        humanoid.StateChanged:Connect(function(_, new)
            if new == Enum.HumanoidStateType.Jumping then print("jumped") end
        end)
        humanoid.MoveToFinished:Connect(function(there) print("there", there) end)
        "#,
    );
    pair.frames(60);
    pair
}

fn root(model: &DataModel) -> [f32; 3] {
    let part = find(model, "Workspace.Bot.HumanoidRootPart").expect("the root part is there");
    model.read(part).cframe("CFrame").unwrap().position
}

/// Where the root part is on the server and on the client.
fn both(pair: &Pair) -> ([f32; 3], [f32; 3]) {
    let server = root(&pair.server.runtime().model().borrow());
    let client = root(&pair.client.runtime.model().borrow());
    (server, client)
}

fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    (0..3).all(|axis| (a[axis] - b[axis]).abs() <= by)
}

fn on_server(pair: &mut Pair, source: &str) -> Vec<String> {
    pair.server_output.borrow_mut().clear();
    pair.server.run_source("server", source);
    pair.server_printed()
}

/// Whether the client's own simulation moves it.
const OWNER: &str = "print(workspace.Bot.HumanoidRootPart:GetNetworkOwner())";

#[test]
fn an_npc_near_a_player_is_that_players_and_walks_where_the_server_says() {
    let mut pair = pair();
    assert_eq!(on_server(&mut pair, OWNER), ["Ada"]);
    let (server, client) = both(&pair);
    assert!(near(server, [10.0, 3.0, 0.0], 0.1), "{server:?}");
    assert!(near(server, client, 0.05), "{server:?} {client:?}");

    // What the client's scripts do to its body it does.
    pair.client.runtime.run_source(
        "push",
        "workspace.Bot.HumanoidRootPart.AssemblyLinearVelocity = Vector3.new(0, 30, 0)",
    );
    pair.frames(8);
    assert!(both(&pair).0[1] > 4.0);
    pair.frames(90);

    pair.server_output.borrow_mut().clear();
    pair.server.run_source(
        "walk",
        "workspace.Bot.Humanoid:MoveTo(Vector3.new(10, 0, 20))",
    );
    pair.frames(30);
    let (server, client) = both(&pair);
    assert!(server[2] > 3.0 && server[2] < 15.0, "{server:?}");
    // The client is ahead of the server.
    assert!(client[2] >= server[2], "{server:?} {client:?}");
    assert_eq!(
        on_server(
            &mut pair,
            "print(workspace.Bot.Humanoid.MoveDirection.Z > 0.9,
                workspace.Bot.Humanoid:GetState() == Enum.HumanoidStateType.Running)"
        ),
        ["true true"]
    );
    pair.frames(90);
    assert_eq!(pair.server_printed(), ["true true", "there true"]);
    let (server, client) = both(&pair);
    assert!((server[2] - 20.0).abs() < 1.5, "{server:?}");
    assert!(near(server, client, 0.05), "{server:?} {client:?}");

    pair.server_output.borrow_mut().clear();
    pair.server
        .run_source("jump", "workspace.Bot.Humanoid.Jump = true");
    pair.frames(15);
    assert!(both(&pair).0[1] > 4.0, "{:?}", both(&pair));
    pair.frames(90);
    assert_eq!(pair.server_printed(), ["jumped"]);
}

#[test]
fn a_script_gives_an_npc_to_a_player_and_takes_it_back() {
    let mut pair = pair();
    let took = "workspace.Bot.HumanoidRootPart:SetNetworkOwner(nil)
        workspace.Bot.Humanoid:MoveTo(Vector3.new(10, 0, 20))";
    on_server(&mut pair, took);
    pair.frames(30);
    assert_eq!(on_server(&mut pair, OWNER), ["nil"]);
    let (server, client) = both(&pair);
    // The server walks it, and the client sees it a moment later.
    assert!(server[2] > 3.0, "{server:?}");
    assert!(client[2] < server[2], "{server:?} {client:?}");
    pair.client.runtime.run_source(
        "push",
        "workspace.Bot.HumanoidRootPart.AssemblyLinearVelocity = Vector3.new(0, 60, 0)",
    );
    pair.frames(8);
    assert!(both(&pair).0[1] < 3.5);
    pair.frames(120);
    let (server, client) = both(&pair);
    assert!(near(server, client, 0.01), "{server:?} {client:?}");

    // Far from the player it is the server's, unless a script says otherwise.
    let gave = "workspace.Bot.HumanoidRootPart.CFrame = CFrame.new(150, 3, 0)
        workspace.Bot.HumanoidRootPart:SetNetworkOwner(game.Players.Ada)";
    on_server(&mut pair, gave);
    pair.frames(60);
    assert_eq!(on_server(&mut pair, OWNER), ["Ada"]);
    let (server, client) = both(&pair);
    assert!(near(server, [150.0, 3.0, 0.0], 0.1), "{server:?}");
    assert!(near(server, client, 0.05), "{server:?} {client:?}");
    on_server(
        &mut pair,
        "workspace.Bot.HumanoidRootPart:SetNetworkOwnershipAuto()",
    );
    pair.frames(30);
    assert_eq!(on_server(&mut pair, OWNER), ["nil"]);
}

#[test]
fn an_npcs_owner_can_put_it_nowhere_it_could_not_go_nor_move_it_dead() {
    let mut pair = pair();
    pair.client.runtime.run_source(
        "teleport",
        "workspace.Bot.HumanoidRootPart.CFrame = CFrame.new(3000, 3, 0)",
    );
    pair.frames(30);
    let (server, client) = both(&pair);
    assert!(near(server, [10.0, 3.0, 0.0], 0.5), "{server:?}");
    assert!(near(client, server, 0.5), "{client:?}");

    on_server(&mut pair, "workspace.Bot.Humanoid.Health = 0");
    pair.frames(30);
    assert_eq!(on_server(&mut pair, OWNER), ["nil"]);
    let before = both(&pair).0;
    pair.client.runtime.run_source(
        "move",
        "workspace.Bot.HumanoidRootPart.Position += Vector3.new(5, 0, 0)",
    );
    pair.frames(10);
    assert!(near(both(&pair).0, before, 0.5));
}

#[test]
fn what_carries_an_npc_goes_with_it_to_one_owner() {
    let mut pair = pair();
    on_server(
        &mut pair,
        r#"
        local seat = Instance.new("VehicleSeat")
        seat.Name = "Cart"
        seat.Size = Vector3.new(4, 1, 4)
        seat.Position = Vector3.new(14, 0.5, 6)
        seat.Parent = workspace
        task.wait()
        seat:Sit(workspace.Bot.Humanoid)
        "#,
    );
    pair.frames(60);
    let owners = "print(workspace.Cart.Occupant, workspace.Cart:GetNetworkOwner(),
        workspace.Bot.HumanoidRootPart:GetNetworkOwner())";
    assert_eq!(on_server(&mut pair, owners), ["Humanoid Ada Ada"]);
    // The client moves the seat, and whoever sits in it goes along on both sides.
    pair.client.runtime.run_source(
        "push",
        "workspace.Cart.AssemblyLinearVelocity = Vector3.new(0, 30, 0)",
    );
    pair.frames(10);
    let (server, client) = both(&pair);
    assert!(server[1] > 4.0 && client[1] > 4.0, "{server:?} {client:?}");
    pair.frames(120);
    on_server(&mut pair, "workspace.Bot.Humanoid.Sit = false");
    pair.frames(60);
    let (server, client) = both(&pair);
    assert!(near(server, client, 0.05), "{server:?} {client:?}");
    let left = "print(workspace.Cart.Occupant)";
    assert_eq!(on_server(&mut pair, left), ["nil"]);
}
