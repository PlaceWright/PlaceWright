//! Seats, tools, teams and pushes together with who simulates what, and with a player
//! who has to go.

use placewright_replication::close;

use super::*;

fn pair() -> Pair {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    pair
}

fn on_server(pair: &mut Pair, source: &str) -> Vec<String> {
    pair.server_output.borrow_mut().clear();
    pair.server.run_source("server", source);
    pair.server_printed()
}

fn on_client(pair: &mut Pair, source: &str) -> Vec<String> {
    pair.output.borrow_mut().clear();
    pair.client.runtime.run_source("client", source);
    pair.printed()
}

fn height(pair: &Pair, path: &str) -> [f32; 2] {
    let of = |model: &DataModel| {
        let part = find(model, path).unwrap();
        model.read(part).cframe("CFrame").unwrap().position[1]
    };
    [
        of(&pair.server.runtime().model().borrow()),
        of(&pair.client.runtime.model().borrow()),
    ]
}

/// A loose seat 60 studs away, further than what a player is given for being near, with
/// the player in it.
const SIT: &str = r#"
    local cart = Instance.new("VehicleSeat")
    cart.Name, cart.Size = "Cart", Vector3.new(4, 1, 4)
    cart.Position = Vector3.new(60, 0.6, 0)
    cart.Parent = workspace
    cart:Sit(workspace.Ada.Humanoid)
"#;

#[test]
fn who_sits_in_a_loose_seat_simulates_it() {
    let mut pair = pair();
    on_server(&mut pair, SIT);
    pair.frames(60);
    let whose = "print(workspace.Cart.Occupant.Parent, workspace.Cart:GetNetworkOwner())";
    assert_eq!(on_server(&mut pair, whose), ["Ada Ada"]);
    on_client(
        &mut pair,
        "workspace.Cart.AssemblyLinearVelocity = Vector3.new(0, 40, 0)",
    );
    pair.frames(12);
    let [cart, _] = height(&pair, "Workspace.Cart");
    let [root, shown] = height(&pair, "Workspace.Ada.HumanoidRootPart");
    assert!(cart > 2.0, "{cart}");
    // Who sits in it goes with it on both sides.
    assert!(root - cart > 1.0 && root - cart < 4.0, "{root} {cart}");
    assert!(shown > 3.0, "{shown}");
    pair.frames(120);
    on_server(&mut pair, "workspace.Ada.Humanoid.Sit = false");
    pair.frames(60);
    let there = r#"
        local ada = workspace.Ada
        print(workspace.Cart.Occupant, ada.Humanoid.Sit, ada.HumanoidRootPart.Position.X > 50)
    "#;
    assert_eq!(on_server(&mut pair, there), ["nil false true"]);
    assert_eq!(on_client(&mut pair, there), ["nil false true"]);
}

/// A display faster than the steps shows a vehicle part of the way through one, with
/// its driver in it, and the simulation goes on from where it was.
#[test]
fn a_vehicle_and_who_drives_it_are_drawn_between_steps() {
    let mut pair = pair();
    on_server(&mut pair, SIT);
    pair.frames(60);
    on_client(
        &mut pair,
        "workspace.Cart.AssemblyLinearVelocity = Vector3.new(0, 60, 0)",
    );
    pair.client.frame(1, 1.0 / 60.0).unwrap();
    let mut shown = |steps: u32, into_next: f64| {
        pair.client.set_into_next(into_next);
        pair.client.frame(steps, 0.004).unwrap();
        let [_, cart] = height(&pair, "Workspace.Cart");
        let [_, root] = height(&pair, "Workspace.Ada.HumanoidRootPart");
        [cart, root]
    };
    let start = shown(0, 1.0);
    let half = shown(1, 0.5);
    let most = shown(0, 0.75);
    let whole = shown(0, 1.0);
    for of in [0, 1] {
        let step = whole[of] - start[of];
        assert!((0.8..1.05).contains(&step), "{step}");
        assert!((half[of] - start[of] - step * 0.5).abs() < 0.01);
        assert!((most[of] - start[of] - step * 0.75).abs() < 0.01);
    }
    // Being shown elsewhere has taken nothing from its way.
    let next = shown(1, 1.0);
    assert!((0.8..1.05).contains(&(next[0] - whole[0])));
}

#[test]
fn a_seated_player_and_one_with_a_tool_can_be_kicked() {
    let armed = r#"
        local tool = Instance.new("Tool")
        tool.Name, tool.RequiresHandle = "Torch", false
        tool.Parent = game.Players.Ada.Backpack
        workspace.Ada.Humanoid:EquipTool(tool)
    "#;
    for before in [SIT, armed] {
        let mut pair = pair();
        on_server(&mut pair, before);
        pair.frames(30);
        let kick = r#"
            game.Players.PlayerRemoving:Connect(function(player)
                print("left", player, player.Character ~= nil)
            end)
            game.Players.Ada:Kick("Enough")
        "#;
        on_server(&mut pair, kick);
        pair.server.pump_steps(1);
        assert_eq!(pair.server_printed(), ["left Ada true"]);
        let why = (0..5).find_map(|_| pair.client.receive().err()).unwrap();
        assert!(why.contains("Enough"), "{why}");
        pair.server.pump_steps(30);
        let after = r#"
            local cart = workspace:FindFirstChild("Cart")
            print(#game.Players:GetPlayers(), workspace:FindFirstChild("Ada"), cart and cart.Occupant,
                cart and cart:GetNetworkOwner())
        "#;
        assert_eq!(on_server(&mut pair, after), ["0 nil nil nil"]);
    }
}

#[test]
fn a_players_team_reaches_the_client() {
    let mut pair = pair();
    on_server(
        &mut pair,
        r#"
        local red = Instance.new("Team")
        red.Name, red.TeamColor = "Red", BrickColor.new("Bright red")
        red.Parent = game:GetService("Teams")
        game.Players.Ada.Team = red
        "#,
    );
    pair.frames(3);
    let team = r#"
        local ada = game.Players.Ada
        print(ada.Team, ada.TeamColor, ada.Neutral, #game:GetService("Teams").Red:GetPlayers())
    "#;
    assert_eq!(on_client(&mut pair, team), ["Red Bright red false 1"]);
}

/// A place says how many it takes, and the one too many is told so.
#[test]
fn a_full_server_lets_nobody_else_in() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let door = Door {
        max_players: Some(1),
        ..door()
    };
    let (output, sink) = recording();
    let mut server =
        GameServer::start(place(), Box::new(listener), door, stores(), sink, || 0.0).unwrap();
    server.run_source("most", "print(game.Players.MaxPlayers)");
    assert_eq!(output.borrow()[0].1, "1");
    let mut join = |id: u64, name: &str| {
        let connection = network.connect("game").unwrap();
        let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
        let user = User {
            name: name.to_owned(),
            user_id: id as i64,
            ..user()
        };
        client.join(&ticket(&user)).unwrap();
        server.pump_steps(1);
        let came = client.receive();
        (client, came)
    };
    let (ada, came) = join(42, "Ada");
    assert!(came.is_ok() && ada.local_player().is_some());
    let (bob, came) = join(43, "Bob");
    assert_eq!(came, Err("the server is full".to_owned()));
    assert!(bob.local_player().is_none());
    assert_eq!(close::FULL, 12);
    // Ada comes again from elsewhere, in the place of herself.
    let (again, came) = join(42, "Ada");
    assert!(came.is_ok() && again.local_player().is_some());
}

/// Parts beside the player and far away that are listened to on both sides.
const DROP: &str = r#"
    for name, x in { Near = 12, Far = 200 } do
        local pad = Instance.new("Part")
        pad.Name, pad.Anchored = name .. "Pad", true
        pad.Size, pad.Position = Vector3.new(6, 1, 6), Vector3.new(x, 0.5, 0)
        pad.Parent = workspace
        local block = Instance.new("Part")
        block.Name, block.Size = name, Vector3.new(2, 2, 2)
        block.Position = Vector3.new(x, 14, 0)
        block.Parent = workspace
    end
"#;

#[test]
fn both_sides_are_told_what_a_part_touches_whichever_moves_it() {
    let mut pair = pair();
    on_server(&mut pair, DROP);
    pair.frames(3);
    let listen = r#"
        for _, name in { "Near", "Far" } do
            workspace[name .. "Pad"].Touched:Connect(function(other)
                if other.Name == name then print("touched", name) end
            end)
        end
    "#;
    on_server(&mut pair, listen);
    on_client(&mut pair, listen);
    pair.frames(120);
    for printed in [pair.server_printed(), pair.printed()] {
        for line in ["touched Near", "touched Far"] {
            assert!(printed.iter().any(|told| told == line), "{printed:?}");
        }
    }
}

#[test]
fn a_push_counts_on_the_side_that_moves_the_part() {
    let mut pair = pair();
    on_server(&mut pair, DROP);
    pair.frames(150);
    let rest = [
        height(&pair, "Workspace.Near")[0],
        height(&pair, "Workspace.Far")[0],
    ];
    let push = |name: &str| {
        format!("local p = workspace.{name} p:ApplyImpulse(Vector3.new(0, 40, 0) * p.AssemblyMass)")
    };
    let risen = |pair: &mut Pair, server: bool, name: &str| {
        let source = push(name);
        if server {
            on_server(pair, &source);
        } else {
            on_client(pair, &source);
        }
        pair.frames(12);
        let up = height(pair, &format!("Workspace.{name}"))[0];
        pair.frames(120);
        up > rest[usize::from(name == "Far")] + 1.0
    };
    // The client pushes what it simulates and no more.
    assert!(risen(&mut pair, false, "Near"));
    assert!(!risen(&mut pair, false, "Far"));
    // The server pushes what is its own, and what is a player's only for being near.
    assert!(risen(&mut pair, true, "Far"));
    assert!(risen(&mut pair, true, "Near"));
    on_server(
        &mut pair,
        "workspace.Near:SetNetworkOwner(game.Players.Ada)",
    );
    pair.frames(3);
    assert!(!risen(&mut pair, true, "Near"));
    assert!(risen(&mut pair, false, "Near"));
    // And an older mover a client's own script gives it works.
    on_client(
        &mut pair,
        r#"
        local lift = Instance.new("BodyVelocity")
        lift.MaxForce, lift.Velocity = Vector3.one * 1e6, Vector3.new(0, 10, 0)
        lift.Parent = workspace.Near
        "#,
    );
    pair.frames(60);
    assert!(height(&pair, "Workspace.Near")[0] > rest[0] + 5.0);
}

#[test]
fn a_rocket_the_server_fires_flies_on_the_side_that_moves_it() {
    let mut pair = pair();
    on_server(&mut pair, DROP);
    pair.frames(120);
    let fire = |body: &str| {
        format!(
            r#"
            local engine = Instance.new("RocketPropulsion")
            engine.Target = workspace.FarPad
            engine.TargetOffset = Vector3.new(0, 60, 0)
            engine.MaxThrust, engine.ThrustP = 1e6, 50
            engine.Parent = {body}
            engine:Fire()
            "#
        )
    };
    for (body, path) in [
        ("workspace.Near", "Workspace.Near"),
        (
            "workspace.Ada.HumanoidRootPart",
            "Workspace.Ada.HumanoidRootPart",
        ),
    ] {
        let before = height(&pair, path)[0];
        on_server(&mut pair, &fire(body));
        pair.frames(60);
        let [server, client] = height(&pair, path);
        assert!(server > before + 3.0, "{path}: {before} to {server}");
        assert!(client > before + 3.0, "{path}: {before} to {client}");
    }
}

#[test]
fn a_server_script_of_a_tool_runs_from_the_backpack_and_from_the_hand() {
    let mut place = place();
    let pack = place.create_service("StarterPack").unwrap();
    let tool = place.create("Tool").unwrap();
    place
        .set(tool, "RequiresHandle", Value::Bool(false))
        .unwrap();
    let script = place.create("Script").unwrap();
    let source = r#"
        print("runs in", script.Parent.Parent.ClassName)
        script.Parent.Equipped:Connect(function()
            print("held by", script.Parent.Parent)
        end)
    "#;
    place.set(script, "Source", Value::string(source)).unwrap();
    place.set_parent(script, Some(tool)).unwrap();
    place.set_parent(tool, Some(pack)).unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    pair.server.run_source(
        "equip",
        "workspace.Ada.Humanoid:EquipTool(game.Players.Ada.Backpack.Tool)",
    );
    pair.frames(5);
    assert_eq!(pair.server_printed(), ["runs in Backpack", "held by Ada"]);
}

#[test]
fn a_dead_character_whose_joints_hold_goes_limp() {
    let mut pair = pair();
    // It dies as it walks, so an animation is moving its limbs.
    on_client(
        &mut pair,
        r#"
        game:GetService("RunService"):BindToRenderStep("Walk", 1000, function()
            workspace.Ada.Humanoid:Move(Vector3.new(0, 0, -1))
        end)
        "#,
    );
    pair.frames(30);
    on_server(
        &mut pair,
        r#"
        game.Players.RespawnTime = 60
        local humanoid = workspace.Ada.Humanoid
        humanoid.BreakJointsOnDeath = false
        humanoid.Health = 0
        "#,
    );
    pair.frames(180);
    // Every part lies on the floor and is still held, but not as it was held in life:
    // some have turned far from what they hang from.
    let lies = r#"
        local off, low, held, turned = true, true, true, 0
        for _, motor in workspace.Ada:GetDescendants() do
            if motor:IsA("Motor6D") then
                off = off and not motor.Enabled
                local one, two = motor.Part0, motor.Part1
                low = low and two.Position.Y > 0 and two.Position.Y < 2.5
                local from, to = one.CFrame * motor.C0, two.CFrame * motor.C1
                held = held and (from.Position - to.Position).Magnitude < 0.3
                if from.UpVector:Dot(to.UpVector) < 0.9 then turned += 1 end
            end
        end
        print(off, low, held, turned >= 3)
    "#;
    assert_eq!(on_server(&mut pair, lies), ["true true true true"]);
    assert_eq!(on_client(&mut pair, lies), ["true true true true"]);
    // It has come to rest, on the client as on the server.
    let was = "_G.Was = workspace.Ada.Head.Position";
    on_server(&mut pair, was);
    on_client(&mut pair, was);
    pair.frames(60);
    let rests = "print((workspace.Ada.Head.Position - _G.Was).Magnitude < 0.1)";
    assert_eq!(on_server(&mut pair, rests), ["true"]);
    assert_eq!(on_client(&mut pair, rests), ["true"]);
}

/// One that is not of the engine's own rig: here an R6 one, whose joints hold on Roblox.
#[test]
fn a_dead_character_that_does_not_go_limp_falls_over_as_one() {
    let mut pair = pair();
    on_server(
        &mut pair,
        r#"
        game.Players.RespawnTime = 60
        local humanoid = workspace.Ada.Humanoid
        humanoid.RigType = Enum.HumanoidRigType.R6
        humanoid.BreakJointsOnDeath = false
        humanoid.Health = 0
        "#,
    );
    pair.frames(120);
    let lies = r#"
        local ada = workspace.Ada
        local root, head = ada.HumanoidRootPart, ada.Head
        print(head.Neck.Part0 ~= nil, math.abs(root.CFrame.UpVector.Y) < 0.3,
            root.Position.Y > 0.3 and root.Position.Y < 2.1,
            math.abs((head.Position - root.Position).Magnitude - 1.5) < 0.5)
    "#;
    assert_eq!(on_server(&mut pair, lies), ["true true true true"]);
    assert_eq!(on_client(&mut pair, lies), ["true true true true"]);
}

/// A plank half over a ledge, which a player who walks out on it tips: near the player,
/// whose own side moves it, or held back for the server to move.
#[test]
fn a_player_tips_a_plank_whichever_side_moves_it() {
    for servers in [false, true] {
        let mut pair = pair();
        on_server(
            &mut pair,
            &format!(
                r#"
                local block = Instance.new("Part")
                block.Anchored, block.Size = true, Vector3.new(10, 8, 10)
                block.Position = Vector3.new(40, 4, 0)
                block.Parent = workspace
                local plank = Instance.new("Part")
                plank.Name, plank.Size = "Plank", Vector3.new(16, 1, 4)
                plank.Position = Vector3.new(44.2, 8.5, 0)
                plank.Parent = workspace
                if {servers} then plank:SetNetworkOwner(nil) end
                "#
            ),
        );
        pair.frames(60);
        let up = "print(workspace.Plank.CFrame.UpVector.Y > 0.99)";
        assert_eq!(on_server(&mut pair, up), ["true"]);
        on_client(
            &mut pair,
            "workspace.Ada.HumanoidRootPart.CFrame = CFrame.new(51, 12.5, 0)",
        );
        pair.frames(90);
        assert_eq!(on_server(&mut pair, up), ["false"], "{servers}");
        assert_eq!(on_client(&mut pair, up), ["false"], "{servers}");
    }
}
