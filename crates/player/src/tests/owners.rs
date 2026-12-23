//! Loose parts the client of a player near them simulates.

use super::*;

/// The pair, with a block on the floor beside the player and one far away.
fn pair() -> Pair {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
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

fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    (0..3).all(|axis| (a[axis] - b[axis]).abs() <= by)
}

/// Where a part is on the server and on the client.
fn both(pair: &Pair, name: &str) -> ([f32; 3], [f32; 3]) {
    let server = position(&pair.server.runtime().model().borrow(), name);
    let client = position(&pair.client.runtime.model().borrow(), name);
    (server, client)
}

fn on_server(pair: &mut Pair, source: &str) -> Vec<String> {
    pair.server_output.borrow_mut().clear();
    pair.server.run_source("server", source);
    pair.server_printed()
}

#[test]
fn a_part_near_a_player_is_that_players_and_both_sides_agree_where_it_lands() {
    let mut pair = pair();
    let owners = "print(workspace.Near:GetNetworkOwner(), workspace.Near:GetNetworkOwnershipAuto(),
        workspace.Far:GetNetworkOwner(), game.Players.Ada.Character.Head:GetNetworkOwner())";
    assert_eq!(on_server(&mut pair, owners), ["Ada true nil Ada"]);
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
fn a_server_script_moves_pushes_and_takes_back_what_a_client_simulates() {
    let mut pair = pair();
    pair.frames(120);
    on_server(
        &mut pair,
        "workspace.Near.Position = Vector3.new(-12, 20, 0)",
    );
    pair.frames(3);
    let (server, client) = both(&pair, "Near");
    assert!(near(server, [-12.0, 20.0, 0.0], 1.0), "{server:?}");
    assert!(near(client, [-12.0, 20.0, 0.0], 1.0), "{client:?}");
    pair.frames(150);
    on_server(
        &mut pair,
        "workspace.Near.AssemblyLinearVelocity = Vector3.new(0, 40, 0)",
    );
    pair.frames(10);
    let (server, client) = both(&pair, "Near");
    assert!(server[1] > 4.0 && client[1] > 4.0, "{server:?} {client:?}");

    pair.frames(120);
    let took = "workspace.Near:SetNetworkOwner(nil)
        print(workspace.Near:GetNetworkOwner(), workspace.Near:GetNetworkOwnershipAuto())";
    assert_eq!(on_server(&mut pair, took), ["nil false"]);
    pair.frames(30);
    assert_eq!(
        on_server(&mut pair, "print(workspace.Near:GetNetworkOwner())"),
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
    on_server(&mut pair, give);
    pair.frames(30);
    let far = "print(workspace.Far:GetNetworkOwner()) workspace.Far:SetNetworkOwnershipAuto()";
    assert_eq!(on_server(&mut pair, far), ["Ada"]);
    pair.frames(30);
    assert_eq!(
        on_server(&mut pair, "print(workspace.Far:GetNetworkOwner())"),
        ["nil"]
    );
}

#[test]
fn a_welded_and_a_constrained_mechanism_goes_whole() {
    let mut pair = pair();
    on_server(
        &mut pair,
        r#"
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
    assert_eq!(on_server(&mut pair, owners), ["Ada", "Ada", "Ada"]);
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
    on_server(
        &mut pair,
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
        on_server(&mut pair, source),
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
    let refused = "false client:1: Network Ownership API can only be called from the Server";
    assert_eq!(pair.printed(), [refused]);
}

#[test]
fn a_part_that_falls_out_of_the_world_and_one_whose_owner_leaves_are_the_servers() {
    let mut pair = pair();
    on_server(&mut pair, "workspace.Near.Position = Vector3.new(0, -490, 0) workspace.Near:SetNetworkOwner(game.Players.Ada)");
    pair.frames(60);
    assert!(find(&pair.server.runtime().model().borrow(), "Workspace.Near").is_none());
    assert!(find(&pair.client.runtime.model().borrow(), "Workspace.Near").is_none());

    on_server(&mut pair, "workspace.Far.Position = Vector3.new(0, 30, 20)");
    pair.frames(20);
    let owner = "print(workspace.Far:GetNetworkOwner())";
    assert_eq!(on_server(&mut pair, owner), ["Ada"]);
    drop(pair.client);
    pair.server.pump_steps(150);
    let model = pair.server.runtime().model().borrow();
    assert!((position(&model, "Far")[1] - 2.0).abs() < 0.1);
}
