//! Animations of a game's own, by asset id, played by the server and by a client: each
//! side reads them from its pack, and the clients see what the server plays.

use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};

use placewright_testkit::animations::{GRAPH, RAISE};

use super::*;
use crate::client::AnimationFeed;

/// A pack with [`RAISE`] as asset 42, and [`GRAPH`], which plays it, as 43.
fn feed() -> AnimationFeed {
    let mut builder = PackBuilder::new();
    for (id, file) in [(42, RAISE), (43, GRAPH)] {
        let animation = placewright_place::pack_animation(file.as_bytes()).unwrap();
        let ours = format!("placewright://assets/{id}");
        builder.add(&ours, Kind::Animation, animation);
        builder.alias(&format!("rbxassetid://{id}"), &ours);
    }
    let pack = builder.build("b", Sides::BOTH).unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("game", pack.folder());
    let location = Location::Folder("game".to_owned());
    AnimationFeed::new(Loader::new(Box::new(fetch), location))
}

/// A server whose scripts play asset 42 on a rig of its own, and Ada and Bob on it.
fn game() -> Game {
    let mut game = Game::new(place());
    game.server.set_animations(feed());
    let ran = game.server.run_source(
        "guard",
        r#"
        local rig = PlaceWrightDev.DefaultRig()
        rig.Name = "Guard"
        rig.HumanoidRootPart.Anchored = true
        rig.HumanoidRootPart.CFrame = CFrame.new(20, 10, 0)
        rig.Parent = workspace
        local animation = Instance.new("Animation")
        animation.AnimationId = "http://www.roblox.com/asset/?id=42"
        local track = rig.Humanoid.Animator:LoadAnimation(animation)
        track:GetMarkerReachedSignal("Strike"):Connect(function(value)
            print("server strike", value)
        end)
        _G.track = track
        "#,
    );
    assert_eq!(
        ran,
        placewright_script::Outcome::Finished,
        "{:?}",
        game.server_printed()
    );
    for name in ["Ada", "Bob"] {
        let index = game.join(name);
        game.clients[index].client.set_animations(feed());
    }
    game
}

/// As [`Game::frames`], each client by the whole of its frame, as its host runs it.
fn frames(game: &mut Game, count: usize) {
    for _ in 0..count {
        game.server.pump_steps(1);
        for joined in &mut game.clients {
            joined.client.frame(1, Pace::step_length()).unwrap();
        }
    }
}

/// How far ahead of its shoulder a character's right arm points: 0 hanging, 1 level.
fn raised(model: &DataModel, character: &str) -> f32 {
    let arm = find(model, &format!("Workspace.{character}.RightUpperArm")).unwrap();
    let Ok(Value::CFrame(arm)) = model.get(arm, "CFrame") else {
        panic!("an arm has a place");
    };
    // The way the arm's lower end points, along the way the character faces.
    arm.rotation[2][1]
}

#[test]
fn the_clients_see_an_animation_the_server_plays_on_a_rig_of_its_own() {
    let mut game = game();
    frames(&mut game, 5);
    let watch = r#"
        local animator = workspace:WaitForChild("Guard").Humanoid.Animator
        animator.AnimationPlayed:Connect(function(track)
            print("played", track.Animation.AnimationId, track.Looped)
            track.KeyframeReached:Connect(function(name) print("reached", name) end)
            track:GetMarkerReachedSignal("Strike"):Connect(function(value) print("strike", value) end)
            track.Stopped:Connect(function() print("stopped") end)
        end)
    "#;
    game.clients[0].client.runtime.run_source("watch", watch);
    game.server.run_source("play", "_G.track:Play(0)");
    frames(&mut game, 45);
    assert!(raised(&game.server.runtime().model().borrow(), "Guard").abs() > 0.99);
    for index in 0..2 {
        let up = raised(&game.model(index), "Guard").abs();
        assert!(up > 0.99, "client {index}: {up}");
    }
    // Each side poses the arm: where it is, is not told.
    let told = {
        let mut server = game.server.runtime().model().borrow_mut();
        let arm = find(&server, "Workspace.Guard.RightUpperArm").unwrap();
        let away = Value::CFrame(CFrame::from_position([0.0, 500.0, 0.0]));
        server.set(arm, "CFrame", away).unwrap();
        drop(server);
        game.server.send();
        game.clients[0].client.receive().unwrap();
        raised(&game.model(0), "Guard").abs()
    };
    assert!(told > 0.99, "{told}");
    let printed = game.printed(0);
    for line in ["played rbxassetid://42 true", "reached Up", "strike hard"] {
        assert!(
            printed.iter().any(|said| said == line),
            "{line}: {printed:?}"
        );
    }
    assert!(game
        .server_printed()
        .iter()
        .any(|l| l == "server strike hard"));

    // Cid joins while it plays, and is told of it.
    let cid = game.join("Cid");
    game.clients[cid].client.set_animations(feed());
    frames(&mut game, 40);
    assert!(raised(&game.model(cid), "Guard").abs() > 0.5);

    game.server.run_source("stop", "_G.track:Stop(0)");
    frames(&mut game, 5);
    for index in 0..3 {
        let down = raised(&game.model(index), "Guard").abs();
        assert!(down < 0.01, "client {index}: {down}");
    }
    assert!(game.printed(0).iter().any(|line| line == "stopped"));
}

#[test]
fn the_parameters_of_a_graph_reach_the_other_side_whichever_side_sets_them() {
    let mut game = game();
    frames(&mut game, 30);
    let play = r#"
        local animation = Instance.new("Animation")
        animation.AnimationId = "rbxassetid://43"
        _G.graph = RIG.Humanoid.Animator:LoadAnimation(animation)
        _G.graph:Play(0)
    "#;
    let guard = play.replace("RIG", "workspace.Guard");
    game.server.run_source("play", &guard);
    let ada = play.replace("RIG", "game:GetService('Players').LocalPlayer.Character");
    game.clients[0].client.runtime.run_source("play", &ada);
    frames(&mut game, 45);
    let shown = |game: &Game, name: &str| {
        let server = raised(&game.server.runtime().model().borrow(), name);
        [
            server,
            raised(&game.model(0), name),
            raised(&game.model(1), name),
        ]
    };
    let down = shown(&game, "Guard");
    assert!(down.iter().all(|up| up.abs() < 0.01), "{down:?}");

    game.server
        .run_source("set", "_G.graph:SetParameter('Lift', 5)");
    let ada = &game.clients[0].client.runtime;
    ada.run_source("set", "_G.graph:SetParameter('Lift', 1)");
    frames(&mut game, 45);
    for name in ["Guard", "Ada"] {
        let up = shown(&game, name);
        assert!(up.iter().all(|up| up.abs() > 0.99), "{name}: {up:?}");
    }
}

#[test]
fn a_players_own_client_shows_what_the_server_plays_on_the_character() {
    let mut game = game();
    frames(&mut game, 30);
    let play = r#"
        local animation = Instance.new("Animation")
        animation.AnimationId = "rbxassetid://42"
        local animator = workspace.Ada.Humanoid.Animator
        animator:LoadAnimation(animation):Play(0)
    "#;
    game.server.run_source("play", play);
    frames(&mut game, 45);
    for index in 0..2 {
        let up = raised(&game.model(index), "Ada").abs();
        assert!(up > 0.9, "client {index}: {up}");
    }
    // Ada plays its own idle under it, which the server is told of; the server's track
    // is not told back to it as one of Ada's.
    let ada = {
        let model = game.model(0);
        let player = find(&model, "Players.Ada").unwrap();
        in_character(&model, player, "Humanoid.Animator").unwrap()
    };
    let own = game.clients[0].client.runtime.own_animator_tracks(ada);
    assert!(!own.is_empty());
    assert!(own.iter().all(|track| track.animation != "rbxassetid://42"));
    let on_server = playing(&animator_of(&game, 1, "Ada"));
    let count = on_server.iter().filter(|id| *id == "rbxassetid://42");
    assert_eq!(count.count(), 1, "{on_server:?}");
}

#[test]
fn an_animation_a_client_plays_by_id_reaches_everyone() {
    let mut game = game();
    frames(&mut game, 30);
    let play = r#"
        local animation = Instance.new("Animation")
        animation.AnimationId = "rbxassetid://42"
        local character = game.Players.LocalPlayer.Character
        local track = character.Humanoid.Animator:LoadAnimation(animation)
        track:Play(0)
        track:GetMarkerReachedSignal("Strike"):Wait()
        print("struck", track.Length)
        local clip = game:GetService("KeyframeSequenceProvider"):GetKeyframeSequenceAsync("rbxassetid://42")
        print(clip.ClassName, clip.Name, #clip:GetKeyframes())
    "#;
    game.clients[0].client.runtime.run_source("play", play);
    frames(&mut game, 45);
    for name in ["struck 1", "KeyframeSequence Raise 3"] {
        assert!(
            game.printed(0).iter().any(|line| line == name),
            "{:?}",
            game.printed(0)
        );
    }
    let up = raised(&game.server.runtime().model().borrow(), "Ada").abs();
    assert!(up > 0.9, "the server: {up}");
    let up = raised(&game.model(1), "Ada").abs();
    assert!(up > 0.9, "Bob: {up}");
}

#[test]
fn an_id_the_pack_lacks_is_said_once_and_plays_nothing() {
    let mut game = game();
    let load = r#"
        local animation = Instance.new("Animation")
        animation.AnimationId = "rbxassetid://44"
        local animator = workspace.Guard.Humanoid.Animator
        local a, b = animator:LoadAnimation(animation), animator:LoadAnimation(animation)
        a:Play()
        b:Play()
        print("length", a.Length)
    "#;
    game.server.run_source("load", load);
    frames(&mut game, 5);
    let told = game.server_printed();
    let warnings = told.iter().filter(|line| line.contains("rbxassetid://44"));
    assert_eq!(warnings.count(), 1, "{told:?}");
}

/// How far a part of the guard is from where its root part and its joint have it when
/// nothing but the arm moves.
fn astray(model: &DataModel, part: &str, from_root: [f32; 3]) -> f32 {
    let place = |name: &str| {
        let part = find(model, &format!("Workspace.Guard.{name}")).unwrap();
        model.read(part).cframe("CFrame").unwrap()
    };
    let there = place("HumanoidRootPart").point_to_world(from_root);
    let at = place(part).position;
    (0..3).map(|n| (at[n] - there[n]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_guard_one_client_walks_is_seen_by_all_with_what_the_server_plays() {
    let mut game = game();
    frames(&mut game, 30);
    let head = {
        let model = game.server.runtime().model().borrow();
        let at = |name: &str| {
            let part = find(&model, &format!("Workspace.Guard.{name}")).unwrap();
            model.read(part).cframe("CFrame").unwrap()
        };
        let root = at("HumanoidRootPart");
        root.inverse().point_to_world(at("Head").position)
    };
    let give = r#"
        local guard = workspace.Guard
        guard.HumanoidRootPart.CFrame = CFrame.new(12, 4, 0)
        guard.HumanoidRootPart.Anchored = false
        guard.HumanoidRootPart:SetNetworkOwner(game.Players.Ada)
        _G.track:Play(0)
    "#;
    game.server.run_source("give", give);
    frames(&mut game, 60);
    game.server.run_source(
        "walk",
        "print(workspace.Guard.HumanoidRootPart:GetNetworkOwner())
        workspace.Guard.Humanoid:MoveTo(Vector3.new(12, 0, 60))",
    );
    assert!(game.server_printed().iter().any(|line| line == "Ada"));
    let root = |model: &DataModel| {
        let part = find(model, "Workspace.Guard.HumanoidRootPart").unwrap();
        model.read(part).cframe("CFrame").unwrap().position[2]
    };
    frames(&mut game, 45);
    let mut before = root(&game.model(1));
    let mut most = 0.0_f32;
    for _ in 0..45 {
        frames(&mut game, 1);
        let server = root(&game.server.runtime().model().borrow());
        let bob = root(&game.model(1));
        // Bob sees it a moment ago, going on evenly, its limbs with it.
        assert!((0.5..5.0).contains(&(server - bob)), "{server} {bob}");
        assert!((0.0..0.6).contains(&(bob - before)), "{before} {bob}");
        before = bob;
        for index in 0..2 {
            let model = game.model(index);
            let off = astray(&model, "Head", head);
            assert!(off < 0.01, "client {index}: {off}");
        }
        most = most.max(raised(&game.model(1), "Guard").abs());
    }
    assert!(most > 0.9, "{most}");
    let up = [
        raised(&game.server.runtime().model().borrow(), "Guard"),
        raised(&game.model(0), "Guard"),
        raised(&game.model(1), "Guard"),
    ];
    assert!(up.iter().all(|one| (one - up[0]).abs() < 0.3), "{up:?}");

    // Taken back by the server, with the track going on.
    let take = "workspace.Guard.HumanoidRootPart:SetNetworkOwner(nil)";
    game.server.run_source("take", take);
    frames(&mut game, 40);
    game.server.run_source("stop", "_G.track:Stop(0)");
    frames(&mut game, 20);
    for index in 0..2 {
        let model = game.model(index);
        assert!(raised(&model, "Guard").abs() < 0.01, "client {index}");
        assert!(astray(&model, "Head", head) < 0.01, "client {index}");
    }
}
