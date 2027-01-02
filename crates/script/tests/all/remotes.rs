//! Remotes and bindables in one runtime, which with a local player plays both sides.

use crate::support::World;
use placewright_core::remote::{Carried, RemoteLeaf, RemoteMessage, RemoteTarget};
use placewright_core::{InstanceId, Value};

/// A runtime that plays both sides, with one remote of each kind in the Workspace.
fn both() -> (World, InstanceId) {
    let world = World::real();
    let user = placewright_script::User {
        name: "Ada".to_owned(),
        display_name: "Ada".to_owned(),
        user_id: 1,
    };
    world.run("game:GetService('Players').CharacterAutoLoads = false");
    let player = world.runtime.add_local_player(&user).unwrap();
    for class in [
        "RemoteEvent",
        "UnreliableRemoteEvent",
        "RemoteFunction",
        "BindableEvent",
        "BindableFunction",
    ] {
        world.add(class, class, world.service("Workspace"));
    }
    (world, player)
}

/// Describes a value as source: tables with their keys in order.
const SHOW: &str = r#"
    local function show(v)
        if type(v) ~= "table" then return typeof(v) == "string" and v or tostring(v) end
        local keys = {}
        for k in v do table.insert(keys, k) end
        table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
        local out = {}
        for _, k in keys do table.insert(out, type(k) .. " " .. tostring(k) .. "=" .. show(v[k])) end
        return "{" .. table.concat(out, ",") .. "}"
    end
"#;

#[test]
fn an_event_is_heard_on_the_other_side_with_the_player_first() {
    let (world, _) = both();
    let source = r#"
        local remote = workspace.RemoteEvent
        remote.OnServerEvent:Connect(function(player, ...) print("server", player, ...) end)
        remote.OnClientEvent:Connect(function(...) print("client", ...) end)
        remote:FireServer(1, nil, "a", nil)
        remote:FireClient(game.Players.Ada, Vector3.new(1, 2, 3))
        remote:FireAllClients(Enum.Material.Wood, Enum.Material)
        workspace.UnreliableRemoteEvent.OnClientEvent:Connect(function(x) print("loose", x) end)
        workspace.UnreliableRemoteEvent:FireAllClients(true)
    "#;
    assert_eq!(
        world.printed(source),
        [
            "server Ada 1 nil a nil",
            "client 1, 2, 3",
            "client Enum.Material.Wood Material",
            "loose true"
        ]
    );
}

#[test]
fn tables_cross_by_the_documented_rules() {
    let (world, _) = both();
    let source = format!(
        r##"{SHOW}
        local remote = workspace.RemoteEvent
        remote.OnClientEvent:Connect(function(...)
            for i = 1, select("#", ...) do print(show((select(i, ...)))) end
        end)
        local meta = setmetatable({{ a = 1 }}, {{ __index = {{ b = 2 }} }})
        remote:FireAllClients(
            {{ 1, nil, 3, x = "dropped" }},
            {{ [true] = 1, [2] = "two", n = {{}} }},
            meta,
            {{ f = print, t = coroutine.running(), v = 1 }},
            print,
            {{ print, 2 }}
        )
        remote.OnClientEvent:Connect(function(b) if typeof(b) == "buffer" then print(buffer.tostring(b)) end end)
        "##
    );
    assert_eq!(
        world.printed(&source),
        [
            "{number 1=1,number 3=3}",
            "{string 2=two,string n={},string true=1}",
            "{string a=1}",
            "{string v=1}",
            "nil",
            "{number 2=2}"
        ]
    );
    let source = r#"
        local t = {} t.t = t
        print(pcall(function() workspace.RemoteEvent:FireAllClients(t) end))
        print(pcall(function() workspace.BindableEvent:Fire(t) end))
        local shared = {}
        workspace.BindableEvent:Fire({ shared, shared })
    "#;
    let refused = "false test:3: tables cannot be cyclic";
    let also = "false test:4: tables cannot be cyclic";
    assert_eq!(world.printed(source), [refused, also]);
}

#[test]
fn events_wait_for_a_first_connection_and_a_loop_of_waits_hears_each() {
    let (world, _) = both();
    world.run("for i = 1, 3 do workspace.RemoteEvent:FireServer(i) end");
    world.steps(2);
    let source = r#"
        task.spawn(function()
            while true do print(select(2, workspace.RemoteEvent.OnServerEvent:Wait())) end
        end)
        workspace.RemoteEvent:FireServer(4)
    "#;
    assert_eq!(world.printed(source), ["1", "2", "3", "4"]);

    // Too many are dropped, and said once; the unreliable ones do not wait at all.
    world.clear();
    world.run(
        "for i = 1, 300 do workspace.RemoteEvent:FireAllClients(i) end
         workspace.UnreliableRemoteEvent:FireAllClients()
         workspace.UnreliableRemoteEvent:FireAllClients()",
    );
    assert_eq!(
        world.lines(),
        [
            "Remote event invocation queue exhausted for Workspace.RemoteEvent; did you forget to implement OnClientEvent?",
            "Remote event invocation discarded event for Workspace.UnreliableRemoteEvent; did you forget to implement OnClientEvent?",
        ]
    );
    let count = "local n = 0
        workspace.RemoteEvent.OnClientEvent:Connect(function() n += 1 end)
        task.wait() print(n)";
    world.clear();
    world.run(count);
    world.steps(3);
    assert_eq!(world.lines(), ["256"]);
}

#[test]
fn a_function_waits_for_the_answer_and_its_errors_cross_back() {
    let (world, _) = both();
    let source = r#"
        local remote = workspace.RemoteFunction
        task.spawn(function() print("early", remote:InvokeServer("x")) end)
        remote.OnServerInvoke = function(player, word)
            task.wait()
            if word == "bad" then error("no " .. word) end
            return player.Name, { word }, nil
        end
        task.spawn(function()
            local name, list, last = remote:InvokeServer("good")
            print(name, list[1], last)
            print(pcall(function() return remote:InvokeServer("bad") end))
            print(pcall(function() remote:InvokeClient() end))
        end)
        remote.OnClientInvoke = function(x) return x + 1 end
        task.spawn(function() print(remote:InvokeClient(game.Players.Ada, 1)) end)
    "#;
    world.run(source);
    world.steps(6);
    let lines = world.lines();
    assert!(lines[0] == "2", "{lines:?}");
    assert!(lines[1].starts_with("early Ada table"), "{lines:?}");
    assert_eq!(
        lines[2..],
        [
            "Ada good nil",
            "test:6: no bad",
            "false test:12: test:6: no bad",
            "false test:13: InvokeClient: player argument must be a Player object",
        ]
    );
}

#[test]
fn a_player_who_leaves_ends_the_calls_that_wait_for_it() {
    let (world, player) = both();
    world.run(
        "game.Players.PlayerRemoving:Connect(function(p, why) print(p, why, p.PlayerGui, p.Parent) end)
         local ok, e = pcall(function() workspace.RemoteFunction:InvokeClient(game.Players.Ada) end)
         print(ok, e)",
    );
    world.steps(2);
    let reason = placewright_script::ExitReason::Unknown;
    world.runtime.remove_player(player, reason);
    assert_eq!(
        world.lines(),
        [
            "Ada Enum.PlayerExitReason.Unknown PlayerGui Players",
            "false test:2: the player left the game before their client answered",
        ]
    );
}

#[test]
fn a_bindable_function_runs_in_the_thread_that_invokes_it() {
    let (world, _) = both();
    let source = format!(
        r#"{SHOW}
        local fn = workspace.BindableFunction
        task.spawn(function() print("early", fn:Invoke(1)) end)
        local given = {{ 1 }}
        fn.OnInvoke = function(x, f)
            task.wait()
            if type(x) == "table" then return x == given, f == print end
            if x == 2 then error("two") end
            return {{ x }}
        end
        task.spawn(function() print(fn:Invoke(given, print)) end)
        task.spawn(function() print(pcall(function() fn:Invoke(2) end)) end)
        print(pcall(function() return fn.OnInvoke end))
        print(pcall(function() fn.OnInvoke = 1 end))
        workspace.BindableEvent.Event:Connect(function(t, f) t.x = 1 print(f == print) end)
        workspace.BindableEvent.Event:Connect(function(t) print(t.x) end)
        workspace.BindableEvent:Fire({{}}, print)
        "#
    );
    world.run(&source);
    world.steps(4);
    let lines = world.lines();
    let has = |line: &str| assert!(lines.iter().any(|l| l.contains(line)), "{line}: {lines:?}");
    has("OnInvoke is a callback member of BindableFunction; you can only set the callback value, get is not available");
    has("Unable to assign callback OnInvoke. function expected, got number");
    has("early table");
    has("false true");
    has("two");
    assert_eq!(world.errors(), Vec::<String>::new());
    let events: Vec<_> = lines
        .iter()
        .filter(|l| *l == "true" || *l == "nil")
        .collect();
    assert_eq!(events, ["true", "nil"]);
}

#[test]
fn each_side_refuses_what_is_the_others() {
    // A server: no local player.
    let world = World::real();
    world.add("RemoteEvent", "E", world.service("Workspace"));
    world.add("RemoteFunction", "F", world.service("Workspace"));
    world.refuses(&[
        (
            "workspace.E:FireServer()",
            "FireServer can only be called from the client",
        ),
        (
            "workspace.F:InvokeServer()",
            "InvokeServer can only be called from the client",
        ),
        (
            "workspace.E.OnClientEvent:Connect(print)",
            "OnClientEvent can only be used on the client",
        ),
        (
            "workspace.E:FireClient(workspace)",
            "FireClient: player argument must be a Player object",
        ),
    ]);
    let client = World::real();
    client.add("RemoteEvent", "E", client.service("Workspace"));
    client.runtime.follow_server();
    client.refuses(&[
        (
            "workspace.E:FireAllClients()",
            "FireAllClients can only be called from the server",
        ),
        (
            "workspace.E.OnServerEvent:Connect(print)",
            "OnServerEvent can only be used on the server",
        ),
    ]);
}

#[test]
fn a_host_that_carries_remotes_is_given_them_in_order() {
    let world = World::real();
    let remote = world.add("RemoteEvent", "E", world.service("Workspace"));
    let folder = world.add("Folder", "Folder", world.service("Workspace"));
    world.runtime.carry_remotes();
    world.run("workspace.E:FireAllClients(workspace.Folder) workspace.E:FireAllClients('b')");
    let sent = world.runtime.take_remotes();
    let event = |value| {
        let args = vec![Carried::Leaf(RemoteLeaf::Value(value))];
        let reliable = true;
        let message = RemoteMessage::Event {
            remote,
            reliable,
            args,
        };
        (RemoteTarget::AllPlayers, message)
    };
    let expected = [
        event(Value::Instance(Some(folder))),
        event(Value::string("b")),
    ];
    assert_eq!(sent, expected);
    assert_eq!(world.runtime.take_remotes(), []);

    // What names something that is no remote is not taken.
    let args = Vec::new();
    let reliable = true;
    let remote = folder;
    let message = RemoteMessage::Event {
        remote,
        reliable,
        args,
    };
    world.runtime.receive_remote(message, None);
    world.assert_no_errors();
}

#[test]
fn a_standalone_kick_and_the_rest_of_a_session() {
    let (world, _) = both();
    let source = r#"
        print(game:IsLoaded(), game.Players.Ada:GetNetworkPing())
        game:GetService("ReplicatedFirst"):RemoveDefaultLoadingScreen()
        game.Players.PlayerRemoving:Connect(function(p, why) print(p, why) end)
        game.Players.Ada:Kick("bye")
    "#;
    assert_eq!(
        world.printed(source),
        ["true 0", "Ada Enum.PlayerExitReason.CreatorKick"]
    );
    assert!(world.runtime.loading_screen_removed());
}

/// A server with a remote function, a remote event and a player of each of two users.
struct Hosted {
    world: World,
    function: InstanceId,
    players: [InstanceId; 2],
}

fn player(world: &World, user_id: i64) -> InstanceId {
    let name = format!("User{user_id}");
    let user = placewright_script::User {
        name: name.clone(),
        display_name: name,
        user_id,
    };
    world.runtime.add_player(&user).unwrap()
}

impl Hosted {
    fn new(callback: &str) -> Hosted {
        let world = World::real();
        world.run("game:GetService('Players').CharacterAutoLoads = false");
        let function = world.add("RemoteFunction", "F", world.service("Workspace"));
        world.runtime.carry_remotes();
        let players = [1, 2].map(|user| player(&world, user));
        world.run(callback);
        world.runtime.take_remotes();
        Hosted {
            world,
            function,
            players,
        }
    }

    fn invoke(&self, from: InstanceId, call: u32) {
        let message = RemoteMessage::Invoke {
            remote: self.function,
            call,
            args: Vec::new(),
        };
        self.world.runtime.receive_remote(message, Some(from));
    }

    /// The calls answered since the last time: how many were with a value, and the error
    /// of the last that was with one.
    fn answers(&self) -> (usize, usize, String) {
        let (mut good, mut bad, mut why) = (0, 0, String::new());
        for (_, message) in self.world.runtime.take_remotes() {
            match message {
                RemoteMessage::Return { result: Ok(_), .. } => good += 1,
                RemoteMessage::Return {
                    result: Err(text), ..
                } => (bad, why) = (bad + 1, text),
                _ => {}
            }
        }
        (good, bad, why)
    }
}

#[test]
fn callbacks_that_never_return_are_bounded_for_each_client_and_take_nothing_from_others() {
    let hosted = Hosted::new(
        "workspace.F.OnServerInvoke = function(player)
             if player.UserId == 2 then task.wait() return 'bought' end
             task.wait(1e6)
         end",
    );
    let [greedy, honest] = hosted.players;
    for call in 0..5000 {
        hosted.invoke(greedy, call);
    }
    hosted.invoke(honest, 1);
    hosted.world.steps(2);
    let (good, bad, why) = hosted.answers();
    assert_eq!((good, bad), (1, 5000 - 2048));
    assert_eq!(why, "too many calls of InvokeServer wait for an answer");
    let lines = hosted.world.lines();
    assert_eq!(lines.len(), 1, "it is said once: {lines:?}");
    assert!(lines[0].contains("the client of user 1"), "{lines:?}");

    // One who leaves and comes again begins no new count.
    let reason = placewright_script::ExitReason::Unknown;
    hosted.world.runtime.remove_player(greedy, reason);
    let again = player(&hosted.world, 1);
    hosted.invoke(again, 1);
    assert_eq!(hosted.answers().1, 1);
}

#[test]
fn slow_callbacks_are_all_answered_and_make_room_for_more() {
    let hosted = Hosted::new(
        "waiting = {}
         workspace.F.OnServerInvoke = function()
             table.insert(waiting, coroutine.running())
             return coroutine.yield()
         end
         workspace.F:SetAttribute('Ready', true)
         function _G.choose()
             local all = waiting
             waiting = {}
             for _, thread in all do task.spawn(thread, 'this one') end
         end",
    );
    let ada = hosted.players[0];
    for _ in 0..3 {
        for call in 0..2000 {
            hosted.invoke(ada, call);
        }
        assert_eq!(hosted.answers(), (0, 0, String::new()));
        hosted.world.run("_G.choose()");
        assert_eq!(hosted.answers(), (2000, 0, String::new()));
    }
    // So do those that fail.
    hosted
        .world
        .run("workspace.F.OnServerInvoke = function() error('sold out', 0) end");
    for call in 0..3000 {
        hosted.invoke(ada, call);
    }
    let (good, bad, why) = hosted.answers();
    assert_eq!((good, bad, why.as_str()), (0, 3000, "sold out"));
}

#[test]
fn what_nobody_hears_is_bounded_for_each_client_and_goes_with_it() {
    let hosted = Hosted::new("");
    let [greedy, honest] = hosted.players;
    let workspace = hosted.world.service("Workspace");
    let events: Vec<InstanceId> = (0..20)
        .map(|n| hosted.world.add("RemoteEvent", &format!("E{n}"), workspace))
        .collect();
    let fire = |from, remote, times| {
        for _ in 0..times {
            let message = RemoteMessage::Event {
                remote,
                reliable: true,
                args: Vec::new(),
            };
            hosted.world.runtime.receive_remote(message, Some(from));
        }
    };
    for event in &events {
        fire(greedy, *event, 300);
    }
    hosted.invoke(greedy, 1);
    fire(honest, events[19], 5);
    hosted.world.clear();
    let listen = |event: usize| {
        let source = format!(
            "local heard = {{}}
             workspace.E{event}.OnServerEvent:Connect(function(player)
                 heard[player.UserId] = (heard[player.UserId] or 0) + 1
             end)
             task.wait() print(heard[1], heard[2])"
        );
        hosted.world.clear();
        hosted.world.run(&source);
        hosted.world.steps(3);
        hosted.world.lines()
    };
    assert_eq!(listen(0), ["256 nil"]);
    assert_eq!(
        listen(19),
        ["nil 5"],
        "another's events have their own room"
    );
    // What the first listener took makes room again.
    fire(greedy, events[4], 300);
    assert_eq!(listen(4), ["256 nil"]);
    // And what is left goes with the player.
    let reason = placewright_script::ExitReason::Unknown;
    hosted.world.runtime.remove_player(greedy, reason);
    assert_eq!(listen(1), ["nil nil"]);
    hosted.answers();
    hosted
        .world
        .run("workspace.F.OnServerInvoke = function() print('called') end");
    hosted.world.steps(2);
    assert!(!hosted.world.lines().contains(&"called".to_owned()));
}
