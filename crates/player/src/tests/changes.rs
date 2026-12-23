//! What a server script does to the tree at run time, as the client's scripts hear of it,
//! and what a client does to its own, which stays there.

use super::*;

fn pair() -> Pair {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(1);
    pair
}

/// Runs `source` on the server and gives what the client printed of it.
fn heard(pair: &mut Pair, source: &str) -> Vec<String> {
    pair.output.borrow_mut().clear();
    pair.server.run_source("server", source);
    pair.frames(2);
    pair.printed()
}

#[test]
fn what_a_server_script_makes_changes_moves_and_destroys_reaches_the_client() {
    let mut pair = pair();
    pair.client.runtime.run_source(
        "client",
        r#"
        workspace.DescendantAdded:Connect(function(i) print("added", i:GetFullName()) end)
        workspace.DescendantRemoving:Connect(function(i) print("removing", i.Name) end)
        "#,
    );
    let made = heard(
        &mut pair,
        r#"
        local model = Instance.new("Model")
        model.Name = "Box"
        model:SetAttribute("Colour", Color3.new(1, 0, 0))
        model:SetAttribute("Size", 3)
        for class, value in {
            BoolValue = true, IntValue = 7, NumberValue = 1.5, StringValue = "text",
            Vector3Value = Vector3.new(1, 2, 3), Color3Value = Color3.new(0, 1, 0),
            CFrameValue = CFrame.new(4, 5, 6), ObjectValue = model,
            BrickColorValue = BrickColor.new("Bright red"),
        } do
            local object = Instance.new(class)
            object.Value = value
            object.Parent = model
        end
        model.Parent = workspace
        "#,
    );
    assert_eq!(made.len(), 10, "{made:?}");
    pair.output.borrow_mut().clear();
    pair.client.runtime.run_source(
        "read",
        r#"
        local box = workspace.Box
        print(box:GetAttribute("Colour"), box:GetAttribute("Size"))
        for _, name in { "Bool", "Int", "Number", "String", "Vector3", "Color3", "Object", "BrickColor" } do
            print(name, box[name .. "Value"].Value)
        end
        print(box.CFrameValue.Value.Position)
        box.AttributeChanged:Connect(function(name) print(name, box:GetAttribute(name)) end)
        box.IntValue.Changed:Connect(function(value) print("Int", value) end)
        box.Changed:Connect(function(name) print("Changed", name) end)
        box.AncestryChanged:Connect(function(_, parent) print("under", parent) end)
        "#,
    );
    assert_eq!(
        pair.printed(),
        [
            "1, 0, 0 3",
            "Bool true",
            "Int 7",
            "Number 1.5",
            "String text",
            "Vector3 1, 2, 3",
            "Color3 0, 1, 0",
            "Object Box",
            "BrickColor Bright red",
            "4, 5, 6",
        ]
    );
    let changed = heard(
        &mut pair,
        r#"
        local box = workspace.Box
        box:SetAttribute("Size", nil)
        box:SetAttribute("Colour", "blue")
        box.IntValue.Value = 8
        box.Name = "Crate"
        "#,
    );
    let mut sorted = changed.clone();
    sorted.sort();
    assert_eq!(sorted, ["Changed Name", "Colour blue", "Int 8", "Size nil"]);

    let moved = heard(
        &mut pair,
        "workspace.Crate.Parent = game:GetService('ReplicatedStorage')",
    );
    let last = moved.last().unwrap();
    assert!(
        moved.contains(&"under ReplicatedStorage".to_owned()),
        "{last}"
    );
    // Into what clients are never told of: gone.
    heard(
        &mut pair,
        "game:GetService('ReplicatedStorage').Crate.Parent = game:GetService('ServerStorage')",
    );
    pair.client.runtime.run_source(
        "gone",
        "print(game:GetService('ReplicatedStorage'):FindFirstChild('Crate'), game:FindFirstChild('ServerStorage'))",
    );
    assert_eq!(pair.printed().last().unwrap(), "nil nil");
    // And back, whole.
    heard(
        &mut pair,
        "game:GetService('ServerStorage').Crate.Parent = workspace",
    );
    pair.client.runtime.run_source(
        "back",
        "print(workspace.Crate.IntValue.Value, workspace.Crate:GetAttribute('Colour'), workspace.Crate.ObjectValue.Value)",
    );
    assert_eq!(pair.printed().last().unwrap(), "8 blue Crate");
    let destroyed = heard(&mut pair, "workspace.Crate:Destroy()");
    assert!(destroyed.contains(&"removing Crate".to_owned()));
}

#[test]
fn what_a_client_does_to_its_own_tree_stays_there() {
    let mut pair = pair();
    pair.client.runtime.run_source(
        "client",
        r#"
        workspace.Baseplate.Transparency = 0.5
        workspace.Baseplate:SetAttribute("Own", 1)
        Instance.new("Folder", workspace).Name = "Own"
        Instance.new("Folder", game.Players.LocalPlayer.PlayerGui).Name = "Own"
        workspace.SpawnLocation:Destroy()
        "#,
    );
    pair.frames(3);
    pair.server.run_source(
        "server",
        r#"
        print(workspace.Baseplate.Transparency, workspace.Baseplate:GetAttribute("Own"))
        print(workspace:FindFirstChild("Own"), workspace:FindFirstChild("SpawnLocation"))
        print(game.Players.Ada.PlayerGui:FindFirstChild("Own"))
        workspace.Baseplate.Transparency = 0.25
        "#,
    );
    assert_eq!(pair.server_printed(), ["0 nil", "nil SpawnLocation", "nil"]);
    // The server's next word of a property counts.
    pair.frames(2);
    pair.client
        .runtime
        .run_source("after", "print(workspace.Baseplate.Transparency)");
    assert_eq!(pair.printed(), ["0.25"]);
}

#[test]
fn each_container_is_told_to_whom_it_should_be() {
    let mut pair = pair();
    pair.server.run_source(
        "server",
        r#"
        local function put(parent, name)
            local folder = Instance.new("Folder")
            folder.Name = name
            folder.Parent = parent
        end
        for _, service in { "ReplicatedFirst", "ReplicatedStorage", "StarterGui", "Lighting",
            "ServerStorage", "ServerScriptService" } do
            put(game:GetService(service), "New")
        end
        put(game:GetService("StarterPlayer").StarterPlayerScripts, "New")
        put(game.Players.Ada.PlayerGui, "New")
        put(game.Players.Ada.PlayerScripts, "New")
        put(game.Players.Ada.Backpack, "New")
        "#,
    );
    pair.frames(2);
    let model = pair.client.runtime.model().borrow();
    for path in [
        "ReplicatedFirst.New",
        "ReplicatedStorage.New",
        "StarterGui.New",
        "Lighting.New",
        "StarterPlayer.StarterPlayerScripts.New",
        "Players.Ada.PlayerGui.New",
        "Players.Ada.PlayerScripts.New",
        "Players.Ada.Backpack.New",
    ] {
        assert!(find(&model, path).is_some(), "{path}");
    }
    assert!(model.service("ServerStorage").is_none());
    assert!(model.service("ServerScriptService").is_none());
}

#[test]
fn a_sound_a_client_plays_is_the_servers_too_only_where_the_place_says_so() {
    let play = "workspace.Tune:Play()";
    let heard = "print(workspace.Tune.Playing)";
    for (respects, expected) in [("true", "false"), ("false", "true")] {
        let mut pair = pair();
        pair.server.run_source(
            "make",
            &format!(
                "Instance.new('Sound', workspace).Name = 'Tune'
                game:GetService('SoundService').RespectFilteringEnabled = {respects}"
            ),
        );
        pair.frames(2);
        pair.client.runtime.run_source("play", play);
        pair.frames(2);
        pair.server.run_source("heard", heard);
        assert_eq!(pair.server_printed(), [expected], "{respects}");
    }
}

/// To be enabled once `CollectionService` is built.
#[test]
#[ignore = "CollectionService is not built"]
fn a_tag_the_server_adds_and_removes_reaches_the_client() {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.run_source(
        "listen",
        r#"
        local tags = game:GetService("CollectionService")
        tags:GetInstanceAddedSignal("Lava"):Connect(function(part) print("added", part) end)
        tags:GetInstanceRemovedSignal("Lava"):Connect(function(part) print("removed", part) end)
        "#,
    );
    let floor = r#"game:GetService("CollectionService"):AddTag(workspace.Baseplate, "Lava")"#;
    pair.server.run_source("add", floor);
    pair.frames(3);
    pair.client.runtime.run_source(
        "has",
        "print(workspace.Baseplate:HasTag('Lava'), #game:GetService('CollectionService'):GetTagged('Lava'))",
    );
    pair.server
        .run_source("remove", "workspace.Baseplate:RemoveTag('Lava')");
    pair.frames(3);
    assert_eq!(
        pair.printed(),
        ["added Baseplate", "true 1", "removed Baseplate"]
    );
}
