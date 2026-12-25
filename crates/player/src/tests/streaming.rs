//! A place that streams, from the server's scripts to the client's.

use super::*;

/// A pair on a place that streams, with the properties given to `Workspace` and what
/// `build` puts there.
fn streaming(properties: &[(&str, Value)], build: impl FnOnce(&mut DataModel, InstanceId)) -> Pair {
    let mut model = place();
    let workspace = model.service("Workspace").unwrap();
    let usual = [
        ("StreamingEnabled", Value::Bool(true)),
        ("StreamingMinRadius", Value::Number(64.0)),
        ("StreamingTargetRadius", Value::Number(128.0)),
        (
            "StreamOutBehavior",
            Value::enum_item("StreamOutBehavior", 2),
        ),
    ];
    for (name, value) in usual.iter().chain(properties) {
        model.set_unchecked(workspace, name, value.clone()).unwrap();
    }
    build(&mut model, workspace);
    let mut pair = Pair::on(model);
    pair.join();
    pair
}

fn part(model: &mut DataModel, parent: InstanceId, name: &str, x: f32) -> InstanceId {
    let part = model.create("Part").unwrap();
    for (name, value) in [
        ("Name", Value::string(name)),
        ("Anchored", Value::Bool(true)),
        ("Size", Value::Vector3([8.0, 1.0, 8.0])),
        ("Position", Value::Vector3([x, 0.0, 0.0])),
    ] {
        model.set(part, name, value).unwrap();
    }
    model.set_parent(part, Some(parent)).unwrap();
    part
}

impl Pair {
    fn run_on_server(&self, source: &str) {
        self.server.run_source("server", source);
    }

    fn run_on_client(&self, source: &str) {
        self.client.runtime.run_source("client", source);
    }

    fn take_printed(&self) -> Vec<String> {
        let printed = self.printed();
        self.output.borrow_mut().clear();
        printed
    }

    fn put_character(&self, x: f32) {
        self.run_on_server(&format!(
            "game.Players:GetPlayers()[1].Character:PivotTo(CFrame.new({x}, 4, 0))"
        ));
    }
}

#[test]
fn parts_come_and_go_with_the_character_and_scripts_hear_of_it() {
    let mut pair = streaming(&[], |model, workspace| {
        part(model, workspace, "Far", 400.0);
    });
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.whole_frames(30);
    pair.run_on_client(
        "workspace.ChildAdded:Connect(function(c) if c.Name == 'Far' then print('added') end end)
        workspace.ChildRemoved:Connect(function(c) if c.Name == 'Far' then print('removed', c.Parent) end end)
        print(workspace:FindFirstChild('Far'))
        task.spawn(function() _G.far = workspace:WaitForChild('Far') print('waited') end)",
    );
    pair.whole_frames(5);
    assert_eq!(pair.take_printed(), ["nil"]);
    pair.put_character(400.0);
    pair.whole_frames(40);
    let mut heard = pair.take_printed();
    heard.sort();
    assert_eq!(heard, ["added", "waited"]);
    pair.run_on_client("_G.far.Transparency = 1; Instance.new('Folder', _G.far).Name = 'Mine'");
    pair.put_character(0.0);
    pair.whole_frames(40);
    assert_eq!(pair.take_printed(), ["removed nil"]);
    pair.put_character(400.0);
    pair.whole_frames(40);
    pair.run_on_client(
        "local far = workspace.Far print(far == _G.far, far.Transparency, far:FindFirstChild('Mine'))",
    );
    assert_eq!(pair.take_printed(), ["added", "true 0 Mine"]);
}

#[test]
fn what_no_script_minds_is_let_go_of_and_made_anew() {
    let mut pair = streaming(&[], |model, workspace| {
        let far = part(model, workspace, "Far", 400.0);
        // The runtime hears of a script's settings itself, which holds nothing.
        let script = model.create("Script").unwrap();
        model.set_parent(script, Some(far)).unwrap();
        part(model, workspace, "Minded", 410.0);
    });
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.whole_frames(5);
    let find = |pair: &Pair, name: &str| {
        let model = pair.client.runtime.model().borrow();
        find(&model, &format!("Workspace.{name}"))
    };
    pair.put_character(400.0);
    pair.whole_frames(40);
    let (far, minded) = (find(&pair, "Far").unwrap(), find(&pair, "Minded").unwrap());
    pair.run_on_client("workspace.Minded.Changed:Connect(function() end)");
    pair.put_character(0.0);
    pair.whole_frames(40);
    assert_eq!(find(&pair, "Far"), None);
    assert!(pair.client.runtime.model().borrow().contains(far));
    // Nothing goes that a script could still come upon.
    pair.run_on_client("collectgarbage('count')");
    pair.whole_frames(900);
    let model = Rc::clone(pair.client.runtime.model());
    assert!(!model.borrow().contains(far));
    assert!(model.borrow().contains(minded));
    pair.put_character(400.0);
    pair.whole_frames(40);
    assert!(find(&pair, "Far").is_some_and(|new| new != far));
    assert_eq!(find(&pair, "Minded"), Some(minded));
}

#[test]
fn a_script_of_either_side_waits_for_a_place_to_be_streamed() {
    let mut pair = streaming(&[], |model, workspace| {
        part(model, workspace, "Far", 600.0);
    });
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.whole_frames(30);
    pair.run_on_client(
        "local player = game.Players.LocalPlayer
        task.spawn(function()
            print(workspace:FindFirstChild('Far'))
            player:RequestStreamAroundAsync(Vector3.new(600, 0, 0))
            print(workspace:FindFirstChild('Far'))
        end)
        print(select(2, pcall(player.RequestStreamAroundAsync, player)))
        print(select(2, pcall(player.RequestStreamAroundAsync, player, 'x')))
        print(select(2, pcall(player.RequestStreamAroundAsync, player, Vector3.zero, 'x')))
        print(select(2, pcall(player.AddReplicationFocus, player, workspace)))",
    );
    pair.whole_frames(10);
    assert_eq!(
        pair.take_printed(),
        [
            "nil",
            "Argument 1 missing or nil",
            "Unable to cast string to Vector3",
            "Unable to cast string to double",
            "AddReplicationFocus should not be called on clients",
            "Far"
        ]
    );
    // It goes again when nobody has asked for a while.
    pair.whole_frames(420);
    pair.run_on_client("print(workspace:FindFirstChild('Far'))");
    assert_eq!(pair.take_printed(), ["nil"]);
    pair.run_on_server(
        "local player = game.Players:GetPlayers()[1]
        local began = os.clock()
        player:RequestStreamAroundAsync(Vector3.new(600, 0, 0), 5)
        print('there')",
    );
    pair.whole_frames(10);
    assert_eq!(pair.server_printed().last().unwrap(), "there");
    pair.run_on_client("print(workspace:FindFirstChild('Far'))");
    assert_eq!(pair.take_printed(), ["Far"]);
}

#[test]
fn further_foci_and_persistent_players_have_a_place_stay() {
    let mut pair = streaming(&[], |model, workspace| {
        part(model, workspace, "Far", 600.0);
        let kept = model.create("Model").unwrap();
        model.set(kept, "Name", Value::string("Kept")).unwrap();
        let mode = Value::enum_item("ModelStreamingMode", 3);
        model.set(kept, "ModelStreamingMode", mode).unwrap();
        part(model, kept, "Inside", -600.0);
        model.set_parent(kept, Some(workspace)).unwrap();
    });
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.whole_frames(30);
    let look = "print(workspace:FindFirstChild('Far'), workspace:FindFirstChild('Kept'))";
    pair.run_on_client(look);
    pair.run_on_server(
        "local player = game.Players:GetPlayers()[1]
        player:AddReplicationFocus(workspace.Far)
        player:AddReplicationFocus(workspace.Far)
        workspace.Kept:AddPersistentPlayer(player)
        print(#workspace.Kept:GetPersistentPlayers())
        for _, given in {workspace.Kept, 'x', false} do
            print(select(2, pcall(player.AddReplicationFocus, player, given or nil)))
        end
        print(select(2, pcall(workspace.Kept.AddPersistentPlayer, workspace.Kept, workspace)))",
    );
    pair.whole_frames(30);
    pair.run_on_client(look);
    pair.run_on_client(
        "print(#workspace.Kept:GetPersistentPlayers())
        print(select(2, pcall(workspace.Kept.AddPersistentPlayer, workspace.Kept, game.Players.LocalPlayer)))",
    );
    pair.run_on_server(
        "local player = game.Players:GetPlayers()[1]
        player:RemoveReplicationFocus(workspace.Far)
        player:RemoveReplicationFocus(workspace.Far)
        workspace.Kept:RemovePersistentPlayer(player)",
    );
    pair.whole_frames(30);
    pair.run_on_client(look);
    assert_eq!(
        pair.take_printed(),
        [
            "nil nil",
            "Far Kept",
            "0",
            "PersistentPerPlayer API can only be called from the Server.",
            "nil nil"
        ]
    );
    assert_eq!(
        pair.server_printed(),
        [
            "1",
            "Invalid replication focus",
            "Unable to cast value to Object",
            "Argument 1 missing or nil",
            "PersistentPerPlayer player not specified."
        ]
    );
}

#[test]
fn both_sides_hear_when_the_persistent_models_have_come() {
    for enabled in [true, false] {
        let on = [("StreamingEnabled", Value::Bool(enabled))];
        let mut pair = streaming(&on, |model, workspace| {
            let kept = model.create("Model").unwrap();
            model.set(kept, "Name", Value::string("Kept")).unwrap();
            let mode = Value::enum_item("ModelStreamingMode", 2);
            model.set(kept, "ModelStreamingMode", mode).unwrap();
            part(model, kept, "Inside", 600.0);
            model.set_parent(kept, Some(workspace)).unwrap();
            let services = model.create_service("ServerScriptService").unwrap();
            let script = model.create("Script").unwrap();
            let source = "workspace.PersistentLoaded:Connect(function(p) print('loaded', p) end)";
            model.set(script, "Source", Value::string(source)).unwrap();
            model.set_parent(script, Some(services)).unwrap();
            let starter = model.create_service("StarterPlayer").unwrap();
            let scripts = model.create_unchecked("StarterPlayerScripts").unwrap();
            model.set_parent(scripts, Some(starter)).unwrap();
            let script = model.create("LocalScript").unwrap();
            let source = "workspace.PersistentLoaded:Connect(function(p)
                print('loaded', p, #workspace.Kept:GetChildren()) end)";
            model.set(script, "Source", Value::string(source)).unwrap();
            model.set_parent(script, Some(scripts)).unwrap();
        });
        pair.client.start_scripts(Wanted::ALL).unwrap();
        pair.whole_frames(30);
        assert_eq!(pair.server_printed(), ["loaded Ada"], "{enabled}");
        assert_eq!(pair.take_printed(), ["loaded Ada 1"], "{enabled}");
    }
}

/// In each mode that pauses, a character put where nothing has come yet stands still
/// until it has, and the server hears of it.
#[test]
fn the_game_stands_still_until_the_place_has_come() {
    for (mode, pauses) in [(0, false), (1, false), (2, true), (3, true)] {
        let integrity = Value::enum_item("StreamingIntegrityMode", mode);
        let mut pair = streaming(&[("StreamingIntegrityMode", integrity)], |_, _| {});
        pair.client.start_scripts(Wanted::ALL).unwrap();
        pair.whole_frames(60);
        pair.run_on_server(
            "local player = game.Players:GetPlayers()[1]
            player:GetPropertyChangedSignal('GameplayPaused'):Connect(function()
                print('server', player.GameplayPaused)
            end)",
        );
        pair.run_on_client(
            "local player = game.Players.LocalPlayer
            player:GetPropertyChangedSignal('GameplayPaused'):Connect(function()
                print('client', player.GameplayPaused)
            end)
            print(select(2, pcall(function() player.GameplayPaused = true end)))
            player.Character:PivotTo(CFrame.new(3000, 50, 0))",
        );
        // The client's own frames, while the server hears nothing.
        for _ in 0..20 {
            pair.client.frame(1, Pace::step_length()).unwrap();
        }
        let height = |pair: &Pair| {
            let model = pair.client.runtime.model().borrow();
            root_position(&model, pair.client.local_player().unwrap()).unwrap()[1]
        };
        let first = height(&pair);
        assert_eq!(pair.client.shows_paused(), pauses, "{mode}");
        for _ in 0..20 {
            pair.client.frame(1, Pace::step_length()).unwrap();
        }
        let fell = first - height(&pair);
        if pauses {
            assert!(fell.abs() < 0.01, "{mode}: {fell}");
            let model = pair.client.runtime.model().borrow();
            let notice = find(&model, "CoreGui.PauseNotice").unwrap();
            assert_eq!(model.get(notice, "Enabled"), Ok(Value::Bool(true)));
        } else {
            assert!(fell > 1.0, "{mode}: {fell}");
        }
        pair.whole_frames(40);
        assert!(!pair.client.shows_paused());
        assert!(height(&pair) < first - 1.0, "{mode}: it falls again");
        let printed = pair.take_printed();
        assert!(printed[0].contains("GameplayPaused"), "{printed:?}");
        let of = |side: &str| [format!("{side} true"), format!("{side} false")];
        if pauses {
            assert_eq!(printed[1..], of("client"), "{mode}");
            assert_eq!(pair.server_printed(), of("server"), "{mode}");
        } else {
            assert_eq!(printed.len(), 1);
            assert!(pair.server_printed().is_empty());
        }
    }
}

#[test]
fn a_client_short_of_memory_gives_up_what_is_far() {
    let low = Value::enum_item("StreamOutBehavior", 1);
    let target = ("StreamingTargetRadius", Value::Number(512.0));
    let mut pair = streaming(&[("StreamOutBehavior", low), target], |model, workspace| {
        part(model, workspace, "Near", 30.0);
        part(model, workspace, "Edge", 450.0);
    });
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.whole_frames(30);
    let look = "print(workspace:FindFirstChild('Near'), workspace:FindFirstChild('Edge'))";
    pair.run_on_client(look);
    pair.client.set_low_memory(true);
    pair.whole_frames(40);
    pair.run_on_client(look);
    pair.client.set_low_memory(false);
    pair.whole_frames(40);
    pair.run_on_client(look);
    assert_eq!(pair.take_printed(), ["Near Edge", "Near nil", "Near Edge"]);
}

/// A model far off is drawn as the bare shapes of its parts where it says so, until its
/// own parts have come, and no script sees anything of it.
#[test]
fn a_model_that_shows_from_afar_is_drawn_before_it_comes() {
    let mut pair = streaming(&[], |model, workspace| {
        for (name, level) in [("Tower", 1), ("Hidden", 2)] {
            let tower = model.create("Model").unwrap();
            model.set(tower, "Name", Value::string(name)).unwrap();
            let level = Value::enum_item("ModelLevelOfDetail", level);
            model.set(tower, "LevelOfDetail", level).unwrap();
            let mode = Value::enum_item("ModelStreamingMode", 1);
            model.set(tower, "ModelStreamingMode", mode).unwrap();
            let far = part(model, tower, "Stone", 700.0);
            let red = Value::Color3([1.0, 0.0, 0.0]);
            model.set(far, "Color", red).unwrap();
            model.set_parent(tower, Some(workspace)).unwrap();
        }
    });
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.whole_frames(90);
    let drawn = |pair: &Pair| {
        let blocks = placewright_scene::blocks(&pair.client.runtime.model().borrow());
        // As large as the stones are, which nothing of the character is.
        let far = blocks.iter().filter(|b| b.size == [8.0, 1.0, 8.0]);
        far.map(|b| (b.transform.position[0], b.color.r))
            .collect::<Vec<_>>()
    };
    assert_eq!(drawn(&pair), [(700.0, 1.0)]);
    pair.run_on_client(
        "print(workspace:FindFirstChild('Tower'), #workspace:QueryDescendants('#Stone'))",
    );
    assert_eq!(pair.take_printed(), ["nil 0"]);
    // It follows what the server does to it, a moment later.
    pair.run_on_server("workspace.Tower.Stone.Position += Vector3.new(50, 0, 0)");
    pair.whole_frames(90);
    assert_eq!(drawn(&pair), [(750.0, 1.0)]);
    pair.put_character(750.0);
    pair.whole_frames(40);
    // The real ones of both, and nothing in their place.
    assert_eq!(drawn(&pair).len(), 2);
    pair.run_on_client("print(workspace:FindFirstChild('Tower'))");
    assert_eq!(pair.take_printed(), ["Tower"]);
    pair.run_on_server("workspace.Tower:Destroy()");
    pair.whole_frames(3);
    assert_eq!(drawn(&pair).len(), 1);
}
