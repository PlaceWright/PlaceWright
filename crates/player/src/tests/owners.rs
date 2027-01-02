//! Loose parts the client of a player near them simulates.

use placewright_testkit::tree::near;

use super::*;

/// The pair, with a block on the floor beside the player and one far away.
fn pair() -> Pair {
    let mut pair = Pair::new();
    pair.enter();
    pair.server.run_source(
        "make",
        r#"
        local function block(name, at)
            local part = Instance.new("Part")
            part.Name = name
            part.Size = Vector3.new(4, 4, 4)
            part.Position = at
            part.Parent = workspace
            return part
        end
        block("Near", Vector3.new(12, 10, 0))
        block("Far", Vector3.new(300, 10, 0))
        "#,
    );
    pair.frames(20);
    pair
}

fn position(model: &DataModel, name: &str) -> [f32; 3] {
    let part = find(model, &format!("Workspace.{name}")).expect("the part is there");
    model.read(part).cframe("CFrame").unwrap().position
}

/// Where a part is on the server and on the client.
fn both(pair: &Pair, name: &str) -> ([f32; 3], [f32; 3]) {
    let server = position(&pair.server.runtime().model().borrow(), name);
    let client = position(&pair.client.runtime.model().borrow(), name);
    (server, client)
}

#[test]
fn a_part_near_a_player_is_that_players_and_both_sides_agree_where_it_lands() {
    let mut pair = pair();
    let owners = "print(workspace.Near:GetNetworkOwner(), workspace.Near:GetNetworkOwnershipAuto(),
        workspace.Far:GetNetworkOwner(), game.Players.Ada.Character.Head:GetNetworkOwner())";
    assert_eq!(pair.on_server(owners), ["Ada true nil Ada"]);
    // The client is ahead of the server while it falls.
    pair.frames(10);
    pair.frames(150);
    let (server, client) = both(&pair, "Near");
    assert!(near(server, client, 0.01), "{server:?} {client:?}");
    assert!((server[1] - 2.0).abs() < 0.1, "{server:?}");
    let (server, client) = both(&pair, "Far");
    assert!(near(server, client, 0.01) && server[1] < 2.1);

    // What the client's own scripts do to it reaches the server, as it simulates it.
    pair.client.runtime.run_source(
        "push",
        "workspace.Near.AssemblyLinearVelocity = Vector3.new(0, 30, 0)",
    );
    pair.frames(6);
    let (server, _) = both(&pair, "Near");
    assert!(server[1] > 3.0, "{server:?}");
    // One that is not its own stays where the server has it.
    pair.client.runtime.run_source(
        "push far",
        "workspace.Far.AssemblyLinearVelocity = Vector3.new(0, 30, 0)",
    );
    pair.frames(6);
    let (server, client) = both(&pair, "Far");
    assert!(server[1] < 2.1 && client[1] < 2.1);
}

#[test]
fn what_a_client_simulates_touches_what_it_flies_through_and_not_what_a_script_lifts_it_past() {
    let mut pair = pair();
    pair.on_server(
        r#"
        -- One part alone, and one with another welded to it.
        local rider = Instance.new("Part")
        rider.Name, rider.Size = "Rider", Vector3.new(1, 1, 1)
        rider.CFrame = workspace.Near.CFrame * CFrame.new(0, 2.5, 0)
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = workspace.Near, rider, rider
        rider.Parent = workspace
        local ball = Instance.new("Part")
        ball.Name, ball.Size = "Ball", Vector3.new(1, 1, 1)
        ball.Position = Vector3.new(-12, 1, 0)
        ball.Parent = workspace
        _G.touched = {}
        for name, height in { Low = 40, High = 200 } do
            local ring = Instance.new("Part")
            ring.Anchored, ring.CanCollide = true, false
            ring.Size = Vector3.new(60, 0.2, 60)
            ring.Position = Vector3.new(0, height, 0)
            ring.Parent = workspace
            ring.Touched:Connect(function(part) _G.touched[part.Name .. name] = true end)
        end
        "#,
    );
    pair.frames(60);
    let told = r#"
        local names = {}
        for name in _G.touched do table.insert(names, name) end
        table.sort(names)
        _G.touched = {}
        print(table.concat(names, " "))"#;
    assert_eq!(
        pair.on_server("print(workspace.Near:GetNetworkOwner(), workspace.Ball:GetNetworkOwner())"),
        ["Ada Ada"]
    );
    pair.on_server("workspace.Near.CFrame += Vector3.new(0, 100, 0)");
    pair.frames(2);
    assert_eq!(pair.on_server(told), [""]);
    // 15 studs a step, through the first and not as far as the second.
    pair.client.runtime.run_source(
        "throw",
        "workspace.Ball.AssemblyLinearVelocity = Vector3.new(0, 900, 0)",
    );
    pair.frames(8);
    assert_eq!(pair.on_server(told), ["BallLow"]);
}

#[test]
fn a_server_script_moves_pushes_and_takes_back_what_a_client_simulates() {
    let mut pair = pair();
    pair.frames(120);
    pair.on_server("workspace.Near.Position = Vector3.new(-12, 20, 0)");
    pair.frames(3);
    let (server, client) = both(&pair, "Near");
    assert!(near(server, [-12.0, 20.0, 0.0], 1.0), "{server:?}");
    assert!(near(client, [-12.0, 20.0, 0.0], 1.0), "{client:?}");
    pair.frames(150);
    pair.on_server("workspace.Near.AssemblyLinearVelocity = Vector3.new(0, 40, 0)");
    pair.frames(10);
    let (server, client) = both(&pair, "Near");
    assert!(server[1] > 4.0 && client[1] > 4.0, "{server:?} {client:?}");

    pair.frames(120);
    let took = "workspace.Near:SetNetworkOwner(nil)
        print(workspace.Near:GetNetworkOwner(), workspace.Near:GetNetworkOwnershipAuto())";
    assert_eq!(pair.on_server(took), ["nil false"]);
    pair.frames(30);
    assert_eq!(
        pair.on_server("print(workspace.Near:GetNetworkOwner())"),
        ["nil"]
    );
    pair.client.runtime.run_source(
        "push",
        "workspace.Near.AssemblyLinearVelocity = Vector3.new(0, 30, 0)",
    );
    pair.frames(6);
    assert!(both(&pair, "Near").0[1] < 2.1);

    // One far away is a player's if a script says so, until it says otherwise.
    let give = "workspace.Far:SetNetworkOwner(game.Players.Ada)";
    pair.on_server(give);
    pair.frames(30);
    let far = "print(workspace.Far:GetNetworkOwner()) workspace.Far:SetNetworkOwnershipAuto()";
    assert_eq!(pair.on_server(far), ["Ada"]);
    pair.frames(30);
    assert_eq!(
        pair.on_server("print(workspace.Far:GetNetworkOwner())"),
        ["nil"]
    );
}

#[test]
fn a_welded_and_a_constrained_mechanism_goes_whole() {
    let mut pair = pair();
    pair.on_server(r#"
        local function part(name, at, parent)
            local part = Instance.new("Part")
            part.Name = name
            part.Size = Vector3.new(2, 2, 2)
            part.Position = at
            return part
        end
        local a, b, c = part("A", Vector3.new(0, 12, 14)), part("B", Vector3.new(2, 12, 14)), part("C", Vector3.new(6, 12, 14))
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = a, b, a
        local one, two = Instance.new("Attachment", b), Instance.new("Attachment", c)
        local rope = Instance.new("RopeConstraint")
        rope.Attachment0, rope.Attachment1, rope.Length, rope.Parent = one, two, 5, b
        a.Parent, b.Parent, c.Parent = workspace, workspace, workspace
        "#,
    );
    pair.frames(200);
    let owners = "for _, n in { 'A', 'B', 'C' } do print(workspace[n]:GetNetworkOwner()) end";
    assert_eq!(pair.on_server(owners), ["Ada", "Ada", "Ada"]);
    for name in ["A", "B", "C"] {
        let (server, client) = both(&pair, name);
        assert!(near(server, client, 0.05), "{name} {server:?} {client:?}");
        assert!((server[1] - 1.0).abs() < 0.2, "{name} {server:?}");
    }
    let (a, _) = both(&pair, "A");
    let (b, _) = both(&pair, "B");
    let apart = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
    assert!((apart - 2.0).abs() < 0.05, "{apart}");
}

#[test]
fn what_cannot_be_owned_says_why() {
    let mut pair = pair();
    pair.on_server(
        r#"
        local held = Instance.new("Part")
        held.Name = "Held"
        held.Position = Vector3.new(0, 1, 20)
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = held, workspace.Baseplate, held
        held.Parent = workspace
        "#,
    );
    pair.frames(20);
    let source = r#"
        print(workspace.Near:CanSetNetworkOwnership())
        print(workspace.Baseplate:CanSetNetworkOwnership())
        print(workspace.Held:CanSetNetworkOwnership())
        print(Instance.new("Part"):CanSetNetworkOwnership())
        print(pcall(function() workspace.Baseplate:SetNetworkOwner(nil) end))
    "#;
    let anchored = "Network Ownership API cannot be called on Anchored parts or parts welded to Anchored parts.";
    assert_eq!(
        pair.on_server(source),
        [
            "true".to_owned(),
            format!("false {anchored}"),
            format!("false {anchored}"),
            "false Can only call Network Ownership API on a part that is descendent of Workspace"
                .to_owned(),
            format!("false server:6: {anchored}"),
        ]
    );
    pair.client.runtime.run_source(
        "client",
        "print(pcall(function() workspace.Near:SetNetworkOwner(nil) end))",
    );
    let refused = "false client:1: Network Ownership API can only be called from the Server.";
    assert_eq!(pair.printed(), [refused]);
}

#[test]
fn a_part_that_falls_out_of_the_world_and_one_whose_owner_leaves_are_the_servers() {
    let mut pair = pair();
    pair.on_server("workspace.Near.Position = Vector3.new(0, -490, 0) workspace.Near:SetNetworkOwner(game.Players.Ada)");
    pair.frames(60);
    assert!(find(&pair.server.runtime().model().borrow(), "Workspace.Near").is_none());
    assert!(find(&pair.client.runtime.model().borrow(), "Workspace.Near").is_none());

    pair.on_server("workspace.Far.Position = Vector3.new(0, 30, 20)");
    pair.frames(20);
    let owner = "print(workspace.Far:GetNetworkOwner())";
    assert_eq!(pair.on_server(owner), ["Ada"]);
    drop(pair.client);
    pair.server.pump_steps(150);
    let model = pair.server.runtime().model().borrow();
    assert!((position(&model, "Far")[1] - 2.0).abs() < 0.1);
}

/// A client is told where the root part of a welded body is, and has the others where the
/// joints do, whatever kind they are: as it tumbles, once a script has set it at another
/// offset, and at rest.
#[test]
fn a_welded_body_the_server_moves_stays_whole_on_a_client() {
    let mut pair = pair();
    pair.on_server(
        r#"
        for index, kind in { "Weld", "WeldConstraint", "RigidConstraint" } do
            local one, two = Instance.new("Part"), Instance.new("Part")
            one.Name, two.Name = kind .. "One", kind .. "Two"
            one.Size, two.Size = Vector3.new(3, 1, 2), Vector3.new(1, 2, 1)
            one.CFrame = CFrame.new(index * 15 - 30, 40, -60) * CFrame.Angles(0.4, 0.3, 0.7)
            local offset = CFrame.new(1.5, 1.2, 0.3) * CFrame.Angles(0.2, 0.5, 0)
            two.CFrame = one.CFrame * offset
            local joint = Instance.new(kind)
            joint.Name = kind
            if kind == "RigidConstraint" then
                local a, b = Instance.new("Attachment"), Instance.new("Attachment")
                a.CFrame, a.Parent, b.Parent = offset, one, two
                joint.Attachment0, joint.Attachment1 = a, b
            else
                if kind == "Weld" then joint.C0 = offset end
                joint.Part0, joint.Part1 = one, two
            end
            one.Parent, two.Parent, joint.Parent = workspace, workspace, workspace
            one:SetNetworkOwner(nil)
            one.AssemblyAngularVelocity = Vector3.new(6, 4, 5)
        end
        "#,
    );
    let apart = |model: &DataModel, kind: &str| {
        let place = |name: &str| {
            let part = find(model, &format!("Workspace.{kind}{name}")).unwrap();
            model.read(part).cframe("CFrame").unwrap()
        };
        place("One").inverse().times(&place("Two"))
    };
    for round in 0..12 {
        pair.frames(20);
        if round == 3 {
            pair.on_server("workspace.Weld.C0 *= CFrame.new(0, 1, 0)");
            pair.frames(20);
        }
        if round == 6 {
            pair.on_server(
                r#"for _, kind in { "Weld", "WeldConstraint", "RigidConstraint" } do
                    workspace[kind .. "One"].CFrame += Vector3.new(0, 30, 25)
                end"#,
            );
            pair.frames(2);
        }
        for kind in ["Weld", "WeldConstraint", "RigidConstraint"] {
            let server = apart(&pair.server.runtime().model().borrow(), kind);
            let client = apart(&pair.client.runtime.model().borrow(), kind);
            let off = (0..3).map(|i| (server.position[i] - client.position[i]).abs());
            let turned = (0..9)
                .map(|i| (server.rotation[i / 3][i % 3] - client.rotation[i / 3][i % 3]).abs());
            let most = off.chain(turned).fold(0.0, f32::max);
            assert!(most < 0.02, "{kind}, round {round}: {server:?}, {client:?}");
            if round == 11 {
                for part in ["One", "Two"] {
                    let (server, client) = both(&pair, &format!("{kind}{part}"));
                    assert!(near(server, client, 0.01), "{server:?}, {client:?}");
                }
            }
        }
    }
}

#[test]
fn a_client_hears_of_a_push_on_a_body_the_server_moves_once_it_matters() {
    let mut pair = pair();
    pair.on_server(
        r#"
        local part = Instance.new("Part")
        part.Name, part.Position = "Hover", Vector3.new(0, 40, -60)
        local at = Instance.new("Attachment")
        at.Parent = part
        local force = Instance.new("VectorForce")
        force.Name, force.Attachment0, force.Parent = "Force", at, part
        part.Parent = workspace
        part:SetNetworkOwner(nil)
        _G.push, _G.steps = 1000, 0
        _G.pushing = game:GetService("RunService").Stepped:Connect(function()
            _G.steps += 1
            force.Force = Vector3.new(0, _G.push + (_G.steps % 7) / 100, 0)
        end)
        "#,
    );
    pair.frames(20);
    pair.on_client(
        r#"
        _G.heard = 0
        workspace.Hover.Force:GetPropertyChangedSignal("Force"):Connect(function()
            _G.heard += 1
        end)"#,
    );
    let told = |pair: &mut Pair, frames: usize| {
        pair.frames(frames);
        pair.on_client("print(_G.heard, workspace.Hover.Force.Force.Y) _G.heard = 0")
    };
    // One that only trembles is not told of.
    let still = told(&mut pair, 60);
    assert!(still[0].starts_with("0 1000"), "{still:?}");
    // One that changes is, at once.
    pair.on_server("_G.push = 1500");
    let changed = told(&mut pair, 10);
    assert!(changed[0].starts_with("1 1500"), "{changed:?}");
    // Once it is let be the client has exactly what the server has.
    pair.on_server(
        "_G.pushing:Disconnect()
        workspace.Hover.Force.Force = Vector3.new(0, 1500.5, 0)",
    );
    assert_eq!(told(&mut pair, 40), ["1 1500.5"]);
    // And so it has as the body becomes its own.
    pair.on_server(
        "workspace.Hover.Force.Force = Vector3.new(0, 1500.75, 0)
        workspace.Hover:SetNetworkOwner(game.Players.Ada)",
    );
    assert_eq!(told(&mut pair, 8), ["1 1500.75"]);
}

/// Roblox has a part go on as fast as its client said when it is let go of.
#[test]
fn an_anchor_takes_the_speed_a_client_gave_a_part_and_leaves_what_the_server_gave() {
    let mut pair = pair();
    pair.on_server(
        r#"
        local function block(name, at)
            local part = workspace.Near:Clone()
            part.Name, part.Position, part.Parent = name, at, workspace
            return part
        end
        block("Alone", Vector3.new(-12, 10, 0))
        block("Welded", Vector3.new(0, 10, 14))
        block("Scripted", Vector3.new(0, 10, -14))
        local post = Instance.new("Part")
        post.Name, post.Anchored = "Post", true
        post.Size, post.Position = Vector3.new(8, 8, 8), Vector3.new(0, 300, 14)
        post.Parent = workspace
        "#,
    );
    pair.frames(150);
    let each = |what: &str| {
        format!(
            "for _, name in {{'Alone', 'Welded', 'Scripted'}} do
                local part = workspace[name] {what}
            end"
        )
    };
    let owners = each("print(part:GetNetworkOwner())");
    assert_eq!(pair.on_server(&owners), ["Ada"; 3]);
    let throw = each(
        "part.AssemblyLinearVelocity = Vector3.new(0, 300, 0)
         part.AssemblyAngularVelocity = Vector3.new(0, 20, 0)",
    );
    pair.client.runtime.run_source("throw", &throw);
    pair.frames(8);
    let fast =
        each("print(part.AssemblyLinearVelocity.Y > 200, part.AssemblyAngularVelocity.Y > 5)");
    assert_eq!(pair.on_server(&fast), ["true true"; 3]);

    // Held by its own anchor, by a weld to what is anchored, and with a script's speed.
    pair.on_server(
        r#"
        workspace.Alone.Anchored = true
        local weld = Instance.new("WeldConstraint")
        weld.Name, weld.Part0, weld.Part1 = "Hold", workspace.Post, workspace.Welded
        weld.Parent = workspace
        workspace.Scripted.Anchored = true
        workspace.Scripted.AssemblyLinearVelocity = Vector3.new(0, 50, 0)
        "#,
    );
    // Before the owners are next decided, and after.
    let speeds = each("print(part.AssemblyLinearVelocity.Y, part.AssemblyAngularVelocity.Y)");
    for frames in [1, 40] {
        pair.frames(frames);
        assert_eq!(pair.on_server(&speeds), ["0 0", "0 0", "50 0"], "{frames}");
    }
    let let_go = each("_G[name] = part.Position.Y part.Anchored = false");
    pair.on_server(&format!("{let_go} workspace.Hold:Destroy()"));
    pair.frames(10);
    let rose = each("print(part.Position.Y > _G[name])");
    assert_eq!(pair.on_server(&rose), ["false", "false", "true"]);
}
