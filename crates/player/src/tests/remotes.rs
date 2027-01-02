//! Remotes between a server and its client, and how a player leaves.

use super::*;

/// The pair with one remote of each kind, its client's scripts started.
fn pair() -> Pair {
    let mut pair = Pair::new();
    pair.server.run_source(
        "make",
        r#"
        for _, class in { "RemoteEvent", "UnreliableRemoteEvent", "RemoteFunction" } do
            local remote = Instance.new(class)
            remote.Parent = game:GetService("ReplicatedStorage")
        end
        "#,
    );
    pair.enter();
    pair
}

#[test]
fn events_cross_both_ways_after_the_changes_made_before_them() {
    let mut pair = pair();
    pair.server.run_source(
        "server",
        r#"
        local storage = game.ReplicatedStorage
        storage.RemoteEvent.OnServerEvent:Connect(function(player, ...)
            print(player, ...)
            local made = Instance.new("Folder")
            made.Name = "Made"
            made:SetAttribute("Colour", Color3.new(1, 0, 0))
            made.Parent = workspace
            storage.RemoteEvent:FireClient(player, made, game.ServerStorage.Hidden, { made })
            made.Name = "Later"
        end)
        storage.UnreliableRemoteEvent.OnServerEvent:Connect(function(_, x) print("loose", x) end)
        "#,
    );
    pair.client.runtime.run_source(
        "client",
        r#"
        local storage = game.ReplicatedStorage
        storage.RemoteEvent.OnClientEvent:Connect(function(made, hidden, list)
            print(made, made:GetAttribute("Colour"), hidden, list[1] == made)
        end)
        local own = Instance.new("Folder", workspace)
        storage.RemoteEvent:FireServer(workspace.Baseplate, own, CFrame.new(1, 2, 3).Position)
        storage.UnreliableRemoteEvent:FireServer(string.rep("x", 990))
        storage.UnreliableRemoteEvent:FireServer(string.rep("x", 1100))
        "#,
    );
    pair.frames(4);
    let server = pair.server_printed();
    assert_eq!(server[0], "Ada Baseplate nil 1, 2, 3");
    assert_eq!(server.len(), 2, "{server:?}");
    assert!(server[1].starts_with("loose xxx"));
    let client = pair.printed();
    assert!(
        client[0].contains("bytes more than the 1000 it may send"),
        "{client:?}"
    );
    assert_eq!(client[1..], ["Later 1, 0, 0 nil true"]);
}

#[test]
fn more_than_a_frame_has_time_for_is_heard_over_the_next_ones_in_order() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let (server, server_output) = serve(place(), Box::new(listener), door());
    let (output, sink) = recording();
    // Each look at this clock takes a tenth of what a frame has for what was sent.
    let looks = std::cell::Cell::new(0.0);
    let clock = move || {
        looks.set(looks.get() + 0.0004);
        looks.get()
    };
    let connection = Box::new(network.connect("game").unwrap());
    let mut pair = Pair {
        server,
        client: Client::new(connection, sink, clock).unwrap(),
        output,
        server_output,
    };
    pair.server.run_source(
        "make",
        r#"Instance.new("RemoteEvent", game:GetService("ReplicatedStorage"))"#,
    );
    pair.enter();
    pair.frames(20);
    pair.on_client(
        r#"
        game.ReplicatedStorage.RemoteEvent.OnClientEvent:Connect(function(n)
            _G.heard = (_G.heard or 0) + 1
            assert(n == _G.heard, "in order")
        end)
        "#,
    );
    pair.on_server("for n = 1, 60 do game.ReplicatedStorage.RemoteEvent:FireAllClients(n) end");
    pair.server.pump_steps(1);
    let mut heard = Vec::new();
    while heard.last() != Some(&60) {
        step(&mut pair.client);
        let said = pair.on_client("print(_G.heard or 0)");
        heard.push(said[0].parse::<usize>().unwrap());
        assert!(heard.len() < 20, "{heard:?}");
    }
    assert!(heard.len() > 2 && heard[0] > 0, "{heard:?}");
    // Each frame that leaves some gives the next longer.
    assert!(heard[1] - heard[0] > heard[0], "{heard:?}");
}

#[test]
fn functions_answer_both_ways_and_a_player_who_leaves_ends_the_wait() {
    let mut pair = pair();
    pair.server.run_source(
        "server",
        r#"
        local remote = game.ReplicatedStorage.RemoteFunction
        remote.OnServerInvoke = function(player, x)
            if x == 0 then error("zero") end
            task.wait()
            return player.UserId + x
        end
        local ada = game.Players.Ada
        task.spawn(function()
            print(remote:InvokeClient(ada, 5))
            print(pcall(function() remote:InvokeClient(ada, 0) end))
        end)
        game.Players.PlayerRemoving:Connect(function(player, why)
            print("leaving", player, why, player:FindFirstChild("PlayerGui"))
        end)
        "#,
    );
    pair.client.runtime.run_source(
        "client",
        r#"
        local remote = game.ReplicatedStorage.RemoteFunction
        task.spawn(function()
            print(remote:InvokeServer(1))
            print(pcall(function() remote:InvokeServer(0) end))
            local own = Instance.new("RemoteFunction", workspace)
            print(pcall(function() own:InvokeServer() end))
        end)
        remote.OnClientInvoke = function(x)
            if x == 0 then task.wait(100) end
            return x * 2
        end
        "#,
    );
    pair.frames(10);
    assert_eq!(
        pair.printed(),
        [
            "43",
            "false client:5: server:4: zero",
            "false client:7: the server does not have this RemoteFunction",
        ]
    );
    assert_eq!(pair.server_printed()[0], "10");

    drop(pair.client);
    pair.server.pump_steps(1);
    let output = pair.server_output.borrow();
    let printed: Vec<_> = output.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(
        printed[2..],
        [
            "leaving Ada Enum.PlayerExitReason.Unknown PlayerGui",
            "false server:11: the player left the game before their client answered",
        ]
    );
}

#[test]
fn a_kicked_player_is_shown_the_scripts_words() {
    let mut pair = pair();
    pair.server.run_source(
        "server",
        r#"
        local remote = game.ReplicatedStorage.RemoteEvent
        game.Players.PlayerRemoving:Connect(function(_, why) print(why) end)
        remote:FireAllClients("last")
        game.Players.Ada:Kick("No running.")
        "#,
    );
    pair.client.runtime.run_source(
        "client",
        "game.ReplicatedStorage.RemoteEvent.OnClientEvent:Connect(print)",
    );
    pair.server.pump_steps(1);
    assert_eq!(pair.client.receive(), Err("No running.".to_owned()));
    // What was fired before it still arrives.
    assert_eq!(pair.printed(), ["last"]);
    assert_eq!(pair.server_printed(), ["Enum.PlayerExitReason.CreatorKick"]);
    let model = pair.server.runtime().model().borrow();
    let players = model.service("Players").unwrap();
    assert_eq!(model.children(players).unwrap(), []);
}

/// As when the kick comes after a frame has heard the server, and before it has sent.
#[test]
fn a_kick_that_comes_as_the_client_sends_keeps_its_words() {
    let mut pair = pair();
    pair.server
        .run_source("server", "game.Players.Ada:Kick(\"No running.\")");
    pair.server.pump_steps(1);
    let fire = "game.ReplicatedStorage.RemoteEvent:FireServer()";
    pair.client.runtime.run_source("client", fire);
    assert_eq!(pair.client.send(), Ok(()));
    assert_eq!(pair.client.receive(), Err("No running.".to_owned()));
}

#[test]
fn a_player_turned_away_as_it_joins_is_told_nothing_of_the_place() {
    let mut pair = Pair::new();
    pair.server.run_source(
        "server",
        "game.Players.PlayerAdded:Connect(function(player) player:Kick() end)",
    );
    pair.client.join(&ticket(&user())).unwrap();
    pair.server.pump_steps(1);
    let told = crate::server::KICKED_REASON.to_owned();
    assert_eq!(pair.client.receive(), Err(told));
    assert_eq!(pair.client.replicated(), 0);
}

#[test]
fn a_client_may_kick_itself_and_no_one_else() {
    let mut pair = pair();
    pair.client.runtime.run_source(
        "client",
        r#"
        print(game:IsLoaded())
        game.Players.LocalPlayer:Kick("I left.")
        "#,
    );
    assert_eq!(pair.client.frame(1, 0.01), Err("I left.".to_owned()));
    assert_eq!(pair.printed(), ["true"]);
    pair.server.pump_steps(1);
    let model = pair.server.runtime().model().borrow();
    let players = model.service("Players").unwrap();
    assert_eq!(model.children(players).unwrap(), []);
}

#[test]
fn the_scripts_of_replicated_first_run_before_the_game_has_loaded() {
    let mut place = place();
    let first = place.create_service("ReplicatedFirst").unwrap();
    let script = place.create("LocalScript").unwrap();
    let source = r#"
        print("first", game:IsLoaded())
        game.Loaded:Wait()
        print("loaded", game:IsLoaded())
    "#;
    place.set(script, "Source", Value::string(source)).unwrap();
    place.set_parent(script, Some(first)).unwrap();
    let mut pair = Pair::on(place);
    pair.enter();
    assert_eq!(pair.printed(), ["first false", "loaded true"]);
}

#[test]
fn a_server_that_stops_waits_for_what_its_scripts_bound_to_it() {
    let mut pair = pair();
    pair.server.run_source(
        "bind",
        r#"
        game:BindToClose(function(reason)
            print(reason, #game.Players:GetPlayers())
            task.wait(0.1)
            print("saved")
        end)
        game:BindToClose(function() error("cannot save") end)
        "#,
    );
    pair.client
        .runtime
        .run_source("bind", "game:BindToClose(function() end)");
    assert!(pair.printed()[0].contains("can only be called on the server"));
    pair.server.begin_close();
    assert!(!pair.server.runtime().is_closed());
    let mut turns = 0;
    while !pair.server.runtime().is_closed() {
        pair.frames(1);
        turns += 1;
        assert!(turns < 30, "it never finished");
    }
    let said = pair.server_printed();
    assert_eq!(said[0], "Enum.CloseReason.DeveloperShutdown 1");
    assert!(said[1].contains("cannot save"), "{said:?}");
    assert_eq!(said[2..], ["saved"]);
}

#[test]
fn what_a_server_script_asks_of_an_effect_is_shown_by_each_client_that_has_it() {
    use placewright_core::effects::EffectCommand;
    let mut pair = pair();
    // From here on the client keeps what is asked, as one that shows effects does.
    pair.client.take_effect_commands();
    pair.server.run_source(
        "server",
        r#"
        local part = Instance.new("Part")
        part.Anchored = true
        local emitter = Instance.new("ParticleEmitter", part)
        local beam = Instance.new("Beam", part)
        part.Parent = workspace
        emitter:Emit(7)
        emitter:Clear()
        beam:SetTextureOffset(0.5)
        -- No client has these.
        Instance.new("ParticleEmitter", game:GetService("ServerStorage")):Emit(3)
        Instance.new("ParticleEmitter"):Emit(3)
        "#,
    );
    pair.frames(4);
    let asked = pair.client.take_effect_commands();
    let model = pair.client.runtime.model().borrow();
    let class = |id| model.class_name(id).unwrap().to_string();
    let [EffectCommand::Emit { emitter, count: 7 }, EffectCommand::Clear { effect }, EffectCommand::TextureOffset { beam, offset }] =
        asked[..]
    else {
        panic!("{asked:?}");
    };
    assert_eq!(class(emitter), "ParticleEmitter");
    assert_eq!(effect, emitter);
    assert_eq!((class(beam), offset), ("Beam".to_owned(), 0.5));
}

/// A client that calls far faster than its calls are run has them run later, in order, and
/// none dropped, as on Roblox; and nobody else waits for them.
#[test]
fn calls_beyond_the_rate_are_held_back_and_not_dropped() {
    let mut pair = pair();
    pair.server.run_source(
        "server",
        r#"
        local heard = 0
        game.ReplicatedStorage.RemoteEvent.OnServerEvent:Connect(function(_, n)
            heard += 1
            assert(n == heard, "in order")
            if n % 1000 == 0 then print(n) end
        end)
        "#,
    );
    pair.client.runtime.run_source(
        "client",
        "for n = 1, 12000 do game.ReplicatedStorage.RemoteEvent:FireServer(n) end",
    );
    pair.frames(60 * 25);
    let heard = pair.server_printed();
    let all: Vec<String> = (1..=12).map(|n| (n * 1000).to_string()).collect();
    assert_eq!(heard, all);
}
