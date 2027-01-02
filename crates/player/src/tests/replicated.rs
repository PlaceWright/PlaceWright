//! What a client is sent: it starts empty, and has what the server has and nothing it
//! must not.

use super::*;

#[test]
fn the_client_starts_empty_and_is_filled_through_the_connection() {
    let mut pair = Pair::new();
    {
        // Before anything has crossed, the client has the root, the `Workspace` its
        // runtime makes for the `workspace` global, and its own camera.
        let model = pair.client.runtime.model().borrow();
        let services = model.children(model.root()).unwrap();
        assert_eq!(services.len(), 1);
        assert_eq!(&*model.class_name(services[0]).unwrap(), "Workspace");
        let own = model.children(services[0]).unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(&*model.class_name(own[0]).unwrap(), "Camera");
        assert_eq!(pair.client.replicated(), 0);
        assert!(model.service("Players").is_none());
    }

    let player = pair.join();
    let client = pair.client.runtime.model().borrow();
    let server = pair.server.runtime().model().borrow();

    // Two trees, each with class data of its own.
    assert!(!Rc::ptr_eq(
        pair.client.runtime.model(),
        pair.server.runtime().model()
    ));
    assert!(!Rc::ptr_eq(client.class_db(), server.class_db()));

    // The place arrived: the floor, the spawn, the player and its character.
    let workspace = client.service("Workspace").unwrap();
    let floor = client.find_first_child(workspace, "Baseplate").unwrap();
    let size = client.get(floor.unwrap(), "Size").unwrap();
    assert_eq!(size, Value::Vector3([2048.0, 16.0, 2048.0]));
    assert_eq!(client.get(player, "Name").unwrap(), Value::string("Ada"));
    assert_eq!(client.get(player, "UserId").unwrap(), Value::Int(42));
    let character = client.find_first_child(workspace, "Ada").unwrap().unwrap();
    let named = client.get(player, "Character").unwrap();
    assert_eq!(named, Value::Instance(Some(character)));
    // The pad's top is at 1, the hip height is 2.191 and the root part is 2 tall.
    assert_eq!(root_position(&client, player), Some([0.0, 4.191, 0.0]));

    // The client knows its player; the server has no local player.
    let players = client.service("Players").unwrap();
    let local = client.get(players, "LocalPlayer").unwrap();
    assert_eq!(local, Value::Instance(Some(player)));
    let players = server.service("Players").unwrap();
    assert_eq!(server.get(players, "LocalPlayer").unwrap(), Value::Nil);

    // What is the server's alone stayed there.
    assert!(server.service("ServerStorage").is_some());
    assert!(client.service("ServerStorage").is_none());
    assert!(client.service("ServerScriptService").is_none());

    // Every instance the server told of is in the client's tree, and nothing else
    // is but the root and the client's camera. The server keeps to itself its two
    // services and what is in them, and its copy of the default scripts: twelve in
    // the starter containers, eleven in the player's `PlayerScripts` and one in the
    // character. The one of these that animates holds 63 instances, in both places.
    let count = |model: &DataModel, skip: &[&str]| {
        let services = model.children(model.root()).unwrap();
        let kept = services.into_iter().filter(|service| {
            let class = model.class_name(*service).unwrap();
            !skip.contains(&&*class)
        });
        kept.map(|service| 1 + model.descendants(service).unwrap().len())
            .sum::<usize>()
    };
    let told = count(&server, &["ServerScriptService", "ServerStorage"]) - 24 - 2 * 63;
    assert_eq!(pair.client.replicated(), told);
    assert_eq!(count(&client, &[]), told + 1);
}

#[test]
fn a_fall_is_judged_by_the_server_and_the_new_character_arrives() {
    let mut pair = Pair::new();
    let player = pair.enter();
    pair.client.runtime.run_source(
        "watch",
        r#"
        local player = game.Players.LocalPlayer
        local first = player.Character
        first.Humanoid.Died:Connect(function() print("died") end)
        player.CharacterRemoving:Connect(function(old) print("removing", old == first) end)
        player.CharacterAdded:Connect(function(new)
            print("added", new ~= first, new.Parent == workspace)
        end)
        print(pcall(function() player:LoadCharacter() end))
        "#,
    );
    // A client cannot load a character.
    let refused =
        "false watch:9: LoadCharacter failed: a character can only be loaded by the game server";
    assert_eq!(pair.printed(), [refused]);
    pair.frames(5);

    // The server puts the character over the void, where it falls on the client. The
    // server hears where it is, takes its parts away, and the client's copy dies of it.
    pair.server.run_source(
        "drop",
        "game.Players:GetPlayers()[1].Character.HumanoidRootPart.CFrame = CFrame.new(0, -450, 0)",
    );
    pair.frames(60);
    assert_eq!(pair.printed()[1..], ["died"]);
    assert_eq!(
        root_position(&pair.client.runtime.model().borrow(), player),
        None
    );

    // Half a second later the server has made another, and it has arrived.
    pair.frames(40);
    let expected = ["died", "removing true", "added true true"];
    assert_eq!(pair.printed()[1..], expected);
    let server_player = pair.server_player();
    let server = pair.server.runtime().model().borrow();
    let at = root_position(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(
        (at[1] - 4.191).abs() < 0.01 && at[0] == 0.0 && at[2] == 0.0,
        "{at:?}"
    );
    assert_eq!(root_position(&server, server_player), Some(at));
}

fn local_script(model: &mut DataModel, name: &str, source: &str, parent: InstanceId) {
    let script = model.create("LocalScript").unwrap();
    model.set(script, "Name", Value::string(name)).unwrap();
    let source = Value::string(source);
    model.set_unchecked(script, "Source", source).unwrap();
    model.set_parent(script, Some(parent)).unwrap();
}

/// The slice's check: the client draws the Baseplate from what the server sent it
/// and from nothing else.
#[test]
fn the_client_draws_the_baseplate_from_replicated_data_alone() {
    let (server, client) = joined(places::load(BASEPLATE));
    assert!(client.local_player().is_some());

    let theirs = server.runtime().model().borrow();
    let ours = client.runtime.model().borrow();
    let blocks = placewright_scene::blocks(&theirs);
    // The floor, the spawn pad and the parts of the character.
    assert!(blocks.len() > 10, "{}", blocks.len());
    assert_eq!(placewright_scene::blocks(&ours), blocks);
    let lighting = placewright_scene::lighting(&theirs);
    assert!(lighting.sky.is_some());
    assert_eq!(placewright_scene::lighting(&ours), lighting);

    // The client looks through a camera of its own, not the one the place saved.
    let saved = find(&theirs, "Workspace.Camera").unwrap();
    assert!(theirs.properties(saved).unwrap().count() > 0);
    let workspace = ours.service("Workspace").unwrap();
    let cameras: Vec<InstanceId> = ours
        .children(workspace)
        .unwrap()
        .into_iter()
        .filter(|child| &*ours.class_name(*child).unwrap() == "Camera")
        .collect();
    assert_eq!(cameras.len(), 1);
    let current = ours.get(workspace, "CurrentCamera").unwrap();
    assert_eq!(current, Value::Instance(Some(cameras[0])));
    // Nothing of the saved one arrived: the client's has only its class's defaults.
    assert_eq!(ours.properties(cameras[0]).unwrap().count(), 0);
}

#[test]
fn the_default_scripts_are_on_both_sides_and_never_cross() {
    let mut place = place();
    // The place's own scripts: one for each container.
    let starter = place.create_service("StarterPlayer").unwrap();
    for (class, name) in [
        ("StarterPlayerScripts", "Own"),
        ("StarterCharacterScripts", "OwnInCharacter"),
    ] {
        let container = place.create_unchecked(class).unwrap();
        place.set(container, "Name", Value::string(class)).unwrap();
        place.set_parent(container, Some(starter)).unwrap();
        local_script(&mut place, name, "print('own', script.Name)", container);
    }
    place
        .set(starter, "CameraMaxZoomDistance", Value::Number(40.0))
        .unwrap();

    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let (output, sink) = recording();
    let mut client = Client::new(Box::new(connection), sink, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    let player = client.local_player().unwrap();

    const SERVER_HAS: [&str; 27] = [
        "StarterPlayer.StarterPlayerScripts.PlayerModule",
        "StarterPlayer.StarterPlayerScripts.DefaultSelection",
        "StarterPlayer.StarterPlayerScripts.DefaultNotifications",
        "StarterPlayer.StarterPlayerScripts.DefaultHealth",
        "StarterPlayer.StarterPlayerScripts.DefaultControl",
        "StarterPlayer.StarterPlayerScripts.DefaultCamera",
        "StarterPlayer.StarterPlayerScripts.DefaultSounds",
        "StarterPlayer.StarterPlayerScripts.DefaultTools",
        "StarterPlayer.StarterPlayerScripts.DefaultSpeed",
        "StarterPlayer.StarterPlayerScripts.DefaultNames",
        "StarterPlayer.StarterPlayerScripts.DefaultPlayerList",
        "StarterPlayer.StarterCharacterScripts.Animate",
        "Players.Ada.PlayerScripts.PlayerModule",
        "Players.Ada.PlayerScripts.DefaultSelection",
        "Players.Ada.PlayerScripts.DefaultNotifications",
        "Players.Ada.PlayerScripts.DefaultHealth",
        "Players.Ada.PlayerScripts.DefaultControl",
        "Players.Ada.PlayerScripts.DefaultCamera",
        "Players.Ada.PlayerScripts.DefaultSounds",
        "Players.Ada.PlayerScripts.DefaultTools",
        "Players.Ada.PlayerScripts.DefaultSpeed",
        "Players.Ada.PlayerScripts.DefaultNames",
        "Players.Ada.PlayerScripts.DefaultPlayerList",
        "Workspace.Ada.Animate",
        "StarterPlayer.StarterPlayerScripts.Own",
        "Players.Ada.PlayerScripts.Own",
        "Workspace.Ada.OwnInCharacter",
    ];
    {
        // The server has the default scripts where a developer finds them, and
        // copied them and the place's own. Only the place's own crossed.
        let theirs = server.runtime().model().borrow();
        let ours = client.runtime.model().borrow();
        for (index, path) in SERVER_HAS.iter().enumerate() {
            assert!(find(&theirs, path).is_some(), "{path}");
            assert_eq!(find(&ours, path).is_some(), index >= 24, "{path}");
        }
        // Nor is anything told of what one of them holds.
        let pose = "Workspace.Ada.Animate.toolnone.ToolNoneAnim";
        assert!(find(&theirs, pose).is_some());
        assert!(find(&ours, pose).is_none());
        // The player's settings came from the server.
        let zoom = ours.get(player, "CameraMaxZoomDistance").unwrap();
        assert_eq!(zoom, Value::Number(40.0));
    }

    // The client puts in its own copy, and runs it and the place's own once each.
    client.start_scripts(Wanted::ALL).unwrap();
    {
        let ours = client.runtime.model().borrow();
        for path in SERVER_HAS {
            assert!(find(&ours, path).is_some(), "{path}");
        }
        let scripts = find(&ours, "Players.Ada.PlayerScripts").unwrap();
        assert_eq!(ours.children(scripts).unwrap().len(), 12);
        assert!(find(&ours, "Workspace.Ada.Animate.toolnone.ToolNoneAnim").is_some());
    }
    let mut printed: Vec<String> = output.borrow().iter().map(|(_, t)| t.clone()).collect();
    printed.sort();
    assert_eq!(printed, ["own Own", "own OwnInCharacter"]);

    // Nothing of it reaches the server, and no source of a default script was sent.
    for _ in 0..5 {
        server.pump_steps(1);
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
    }
    let theirs = server.runtime().model().borrow();
    let scripts = find(&theirs, "Players.Ada.PlayerScripts").unwrap();
    assert_eq!(theirs.children(scripts).unwrap().len(), 12);
    assert!(output.borrow().len() == 2);
}

#[test]
fn a_place_that_brings_its_own_scripts_gets_no_default_on_either_side() {
    let mut place = place();
    let starter = place.create_service("StarterPlayer").unwrap();
    for (class, name) in [
        ("StarterPlayerScripts", "PlayerModule"),
        ("StarterCharacterScripts", "Animate"),
    ] {
        let container = place.create_unchecked(class).unwrap();
        place.set(container, "Name", Value::string(class)).unwrap();
        place.set_parent(container, Some(starter)).unwrap();
        local_script(&mut place, name, "", container);
    }
    let (server, mut client) = joined(place);
    client.start_scripts(Wanted::ALL).unwrap();

    let theirs = server.runtime().model().borrow();
    let ours = client.runtime.model().borrow();
    for model in [&*theirs, &*ours] {
        for (path, there) in [
            ("StarterPlayer.StarterPlayerScripts.PlayerModule", true),
            ("StarterPlayer.StarterPlayerScripts.DefaultControl", false),
            ("StarterPlayer.StarterPlayerScripts.DefaultCamera", false),
            ("StarterPlayer.StarterCharacterScripts.Animate", true),
            (
                "StarterPlayer.StarterCharacterScripts.Animate.toolnone",
                false,
            ),
            ("Players.Ada.PlayerScripts.PlayerModule", true),
            ("Players.Ada.PlayerScripts.DefaultControl", false),
            ("Workspace.Ada.Animate", true),
            ("Workspace.Ada.Animate.toolnone", false),
        ] {
            assert_eq!(find(model, path).is_some(), there, "{path}");
        }
    }
}

#[test]
fn a_second_client_sees_the_first_player_but_not_what_is_only_that_players() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place(), Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let mut clients = Vec::new();
    for (user_id, name) in [(1, "Ada"), (2, "Bob")] {
        let connection = network.connect("game").unwrap();
        let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
        let user = User {
            name: name.to_owned(),
            display_name: name.to_owned(),
            user_id,
        };
        client.join(&ticket(&user)).unwrap();
        server.pump_steps(0);
        client.receive().unwrap();
        client.start_scripts(Wanted::ALL).unwrap();
        clients.push(client);
    }
    // The server puts something into each of Ada's containers.
    server.run_source(
        "fill",
        r#"
        local ada = game.Players.Ada
        Instance.new("ScreenGui", ada.PlayerGui).Name = "Hud"
        Instance.new("Tool", ada.Backpack).Name = "Sword"
        Instance.new("Folder", ada.PlayerScripts).Name = "Kept"
        "#,
    );
    server.pump_steps(1);
    for client in &mut clients {
        client.receive().unwrap();
    }
    let ada = clients[0].runtime.model().borrow();
    let bob = clients[1].runtime.model().borrow();
    for path in [
        "Players.Ada.PlayerGui.Hud",
        "Players.Ada.Backpack.Sword",
        "Players.Ada.PlayerScripts.Kept",
    ] {
        assert!(find(&ada, path).is_some(), "{path}");
        assert!(find(&bob, path).is_none(), "{path}");
    }
    // Each has both players and both characters, and its own containers alone.
    for model in [&*ada, &*bob] {
        for path in [
            "Players.Ada",
            "Players.Bob",
            "Workspace.Ada",
            "Workspace.Bob",
        ] {
            assert!(find(model, path).is_some(), "{path}");
        }
    }
    assert!(find(&ada, "Players.Bob.PlayerGui").is_none());
    assert!(find(&bob, "Players.Ada.PlayerGui").is_none());
    assert!(find(&bob, "Players.Bob.PlayerGui").is_some());
    assert!(find(&bob, "Players.Bob.Backpack").is_some());
}

/// What a server sets of `TextScaled` and `TextWrapped` comes to the same on the client,
/// each change told once and in Studio's order.
#[test]
fn scaled_and_wrapped_text_arrive_together_and_are_told_once() {
    let mut pair = Pair::new();
    pair.enter();
    pair.server.run_source(
        "make",
        r#"
        local folder = Instance.new("Folder")
        folder.Name = "Texts"
        for _, kind in { "FF", "FT", "TT" } do
            for number = 1, 5 do
                local label = Instance.new("TextLabel")
                label.Name = kind .. number
                label.TextWrapped = kind ~= "FF"
                if kind == "TT" then label.TextScaled = true end
                label.Parent = folder
            end
        end
        folder.Parent = workspace
        "#,
    );
    pair.frames(5);
    pair.client.runtime.run_source(
        "watch",
        r#"
        _G.told = {}
        for _, label in workspace.Texts:GetChildren() do
            assert((label.TextScaled and "T" or "F") .. (label.TextWrapped and "T" or "F")
                == label.Name:sub(1, 2))
            _G.told[label.Name] = {}
            label.Changed:Connect(function(name) table.insert(_G.told[label.Name], name) end)
        end
        "#,
    );
    pair.server.run_source(
        "set",
        r#"
        local t = workspace.Texts
        t.FF1.TextScaled = true
        t.FF2.TextWrapped = true
        t.FF3.TextScaled = true t.FF3.TextScaled = false
        t.FF4.TextScaled = true t.FF4.TextWrapped = false
        t.FT1.TextScaled = true
        t.FT2.TextWrapped = false
        t.FT3.TextScaled = true t.FT3.TextWrapped = false
        t.FT4.TextWrapped = false t.FT4.TextScaled = true
        t.TT1.TextScaled = false
        t.TT2.TextWrapped = false
        t.TT3.TextWrapped = false t.TT3.TextWrapped = true
        t.TT4.TextWrapped = false t.TT4.TextScaled = true
        "#,
    );
    pair.frames(10);
    pair.client.runtime.run_source(
        "tell",
        r#"
        local labels = workspace.Texts:GetChildren()
        table.sort(labels, function(a, b) return a.Name < b.Name end)
        for _, label in labels do
            local is = (label.TextScaled and "T" or "F") .. (label.TextWrapped and "T" or "F")
            print(label.Name, is, table.concat(_G.told[label.Name], " "))
        end
        "#,
    );
    assert_eq!(
        pair.printed(),
        [
            "FF1 TT TextScaled TextWrapped",
            "FF2 FT TextWrapped",
            "FF3 FT TextWrapped",
            "FF4 FF ",
            "FF5 FF ",
            "FT1 TT TextScaled",
            "FT2 FF TextWrapped",
            "FT3 FF TextWrapped",
            "FT4 TT TextScaled",
            "FT5 FT ",
            "TT1 FT TextScaled",
            "TT2 FF TextWrapped TextScaled",
            "TT3 FT TextScaled",
            "TT4 TT ",
            "TT5 TT ",
        ]
    );
}
