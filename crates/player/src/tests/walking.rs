//! A client's own character, followed by the server's copy of it.

use placewright_testkit::links::{CountSent, Lossy};

use super::*;

const WATCH_STATES: &str = r#"
    local player = (game.Players.LocalPlayer or game.Players:GetPlayers()[1])
    local humanoid = player.Character:WaitForChild("Humanoid")
    humanoid.StateChanged:Connect(function(_, new) print("state " .. new.Name) end)
    humanoid.Jumping:Connect(function(active) print("jumping", active) end)
    humanoid.FreeFalling:Connect(function(active) print("falling", active) end)
"#;

/// The slice's check: the server's copy of the character follows the client's
/// through the transport. Where it is, how it moves, its states and their signals,
/// and the animation tracks that pose it.
#[test]
fn the_servers_copy_follows_the_clients_walk_jump_and_fall() {
    let mut pair = Pair::new();
    let player = pair.join();
    let server_player = pair.server_player();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.run_source("watch", WATCH_STATES);
    pair.server.run_source("watch", WATCH_STATES);
    pair.server.run_source(
        "running",
        r#"
        local told = false
        game.Players:GetPlayers()[1].Character.Humanoid.Running:Connect(function(speed)
            if speed > 15.9 and not told then
                told = true
                print("running at walk speed")
            end
        end)
        "#,
    );
    pair.frames(10);

    // Each frame the server takes where the client's simulation put the character in
    // the frame before.
    let client_at = |pair: &Pair| root_cframe(&pair.client.runtime.model().borrow(), player);
    let server_at =
        |pair: &Pair| root_cframe(&pair.server.runtime().model().borrow(), server_player);
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    let mut before = client_at(&pair);
    for _ in 0..60 {
        pair.frames(1);
        assert_eq!(server_at(&pair), before);
        before = client_at(&pair);
    }

    // While it walks, the server has what the client has: the walk, the way it
    // moves and what it stands on.
    {
        let ours = pair.client.runtime.model().borrow();
        let theirs = pair.server.runtime().model().borrow();
        let humanoid = |model: &DataModel, player| in_character(model, player, "Humanoid").unwrap();
        let (mine, copy) = (humanoid(&ours, player), humanoid(&theirs, server_player));
        for property in ["MoveDirection", "FloorMaterial"] {
            assert_eq!(
                theirs.get(copy, property),
                ours.get(mine, property),
                "{property}"
            );
        }
        assert_eq!(
            theirs.get(copy, "MoveDirection").unwrap(),
            Value::Vector3([0.0, 0.0, -1.0])
        );
        let root = |model: &DataModel, player| in_character(model, player, ROOT_PART_NAME).unwrap();
        let velocity = theirs
            .get(root(&theirs, server_player), "AssemblyLinearVelocity")
            .unwrap();
        let Value::Vector3([x, _, z]) = velocity else {
            panic!("{velocity:?}");
        };
        assert_eq!((x, z), (0.0, -16.0));
        // The client's own reads the same, a frame on.
        let own = ours.get(root(&ours, player), "AssemblyLinearVelocity");
        assert!(
            matches!(own, Ok(Value::Vector3([0.0, _, -16.0]))),
            "{own:?}"
        );
    }
    assert_same_animation(&pair, player, server_player);

    // A jump, then a fall from where the server puts it.
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    pair.client
        .runtime
        .push_input(InputEvent::KeyDown(Key::Space));
    pair.frames(1);
    pair.client
        .runtime
        .push_input(InputEvent::KeyUp(Key::Space));
    pair.frames(20);
    assert_same_animation(&pair, player, server_player);
    pair.frames(60);
    pair.server.run_source(
        "lift",
        "local root = game.Players:GetPlayers()[1].Character.HumanoidRootPart
         root.CFrame = root.CFrame + Vector3.new(0, 30, 0)",
    );
    pair.frames(90);

    // At rest, the two agree exactly, and so do the parts the animation poses.
    let here = client_at(&pair).unwrap();
    assert_eq!(server_at(&pair), Some(here));
    assert!(here.position[2] < -10.0, "it walked: {here:?}");
    assert!(
        (here.position[1] - 3.191).abs() < 0.01,
        "it landed: {here:?}"
    );
    assert_same_animation(&pair, player, server_player);

    // The same states, in the same order, with the same signals.
    let words = ["state", "jumping", "falling"];
    let ours = lines_of(&pair.printed(), &words);
    let theirs = lines_of(&pair.server_printed(), &words);
    assert_eq!(theirs, ours);
    for expected in [
        "state Jumping",
        "state Freefall",
        "state Landed",
        "state Running",
    ] {
        assert!(ours.iter().any(|line| line == expected), "{ours:?}");
    }
    assert_eq!(
        ours.iter().filter(|line| *line == "state Jumping").count(),
        1,
        "{ours:?}"
    );
    assert_eq!(
        // The first fall is the drop onto the spawn.
        ours.iter().filter(|line| *line == "state Freefall").count(),
        3,
        "{ours:?}"
    );
    // `Running` told the server the walk's speed.
    let running = "running at walk speed".to_owned();
    assert!(pair.server_printed().contains(&running));
}

/// The same tracks play on both sides, a frame apart, and pose the parts alike.
fn assert_same_animation(pair: &Pair, player: InstanceId, server_player: InstanceId) {
    let animator = |model: &DataModel, player| {
        in_character(model, player, "Humanoid.Animator").expect("an animator")
    };
    let ours = {
        let model = pair.client.runtime.model().borrow();
        pair.client
            .runtime
            .animator_tracks(animator(&model, player))
    };
    let theirs = {
        let model = pair.server.runtime().model().borrow();
        pair.server
            .runtime()
            .animator_tracks(animator(&model, server_player))
    };
    let playing = |tracks: &[placewright_script::TrackMirror]| {
        let mut names: Vec<(String, bool, placewright_script::Priority)> = tracks
            .iter()
            .filter(|track| track.weight > 0.05)
            .map(|track| (track.animation.clone(), track.playing, track.priority))
            .collect();
        names.sort();
        names
    };
    assert_eq!(playing(&theirs), playing(&ours));
    assert!(!ours.is_empty());
    for track in &ours {
        let Some(copy) = theirs.iter().find(|t| t.animation == track.animation) else {
            continue;
        };
        // A frame apart, at the track's speed.
        let frame = Pace::step_length() * track.speed.abs() * 2.0;
        let apart = (copy.time - track.time).abs();
        let apart = apart.min((apart - copy.time.max(track.time)).abs());
        assert!(
            apart <= frame + 1e-6 || track.time == 0.0,
            "{track:?} {copy:?}"
        );
        assert!(
            (copy.weight - track.weight).abs() < 0.2,
            "{track:?} {copy:?}"
        );
        assert_eq!(copy.speed, track.speed as f32 as f64, "{track:?} {copy:?}");
    }
    // A foot is where the pose puts it, on both sides.
    let foot = |model: &DataModel, player| {
        let foot = in_character(model, player, "RightFoot").unwrap();
        match model.get(foot, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe.position,
            _ => panic!("a foot has a place"),
        }
    };
    let root = |model: &DataModel, player| root_cframe(model, player).unwrap().position;
    let model = pair.client.runtime.model().borrow();
    let server = pair.server.runtime().model().borrow();
    let (ours, theirs) = (foot(&model, player), foot(&server, server_player));
    let (ours_root, theirs_root) = (root(&model, player), root(&server, server_player));
    for axis in 0..3 {
        let ours = ours[axis] - ours_root[axis];
        let theirs = theirs[axis] - theirs_root[axis];
        assert!((ours - theirs).abs() < 0.25, "{ours} {theirs}");
    }
}

#[test]
fn a_server_script_moves_the_players_character_and_sets_its_humanoid() {
    let mut pair = Pair::new();
    let player = pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    pair.frames(30);

    // In the same turn as the client's word arrives, a server script teleports the
    // character, and sets how fast it walks. The server's word wins.
    pair.server.run_source(
        "teleport",
        r#"
        local character = game.Players:GetPlayers()[1].Character
        character.HumanoidRootPart.CFrame = CFrame.new(100, 3.191, 100)
        character.Humanoid.WalkSpeed = 32
        "#,
    );
    pair.frames(1);
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(
        (here.position[0] - 100.0).abs() < 1.0 && (here.position[2] - 100.0).abs() < 1.0,
        "the client was put there: {here:?}"
    );
    // It walks on from there, twice as fast, and the server follows.
    let started = here.position[2];
    pair.frames(60);
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    pair.frames(30);
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(started - here.position[2] > 25.0, "{started} {here:?}");
    assert!((here.position[0] - 100.0).abs() < 0.01, "{here:?}");
    let server_player = pair.server_player();
    let server = pair.server.runtime().model().borrow();
    assert_eq!(root_cframe(&server, server_player), Some(here));
}

#[test]
fn a_client_that_teleports_its_own_character_is_put_back() {
    let mut pair = Pair::new();
    let player = pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    let start = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    pair.client.runtime.run_source(
        "cheat",
        "game.Players.LocalPlayer.Character.HumanoidRootPart.CFrame = CFrame.new(500, 3.191, 0)",
    );
    pair.frames(10);
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    for axis in [0, 2] {
        assert!(
            (here.position[axis] - start.position[axis]).abs() < 0.01,
            "{here:?}"
        );
    }
    let server_player = pair.server_player();
    let server = pair.server.runtime().model().borrow();
    assert_eq!(root_cframe(&server, server_player), Some(here));
}

#[test]
fn the_servers_copy_converges_though_datagrams_are_lost_repeated_and_reordered() {
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let mut pair = {
        let counts = Rc::clone(&counts);
        Pair::over(place(), move |connection| {
            Box::new(CountSent {
                inner: Lossy::new(connection),
                counts,
            })
        })
    };
    let player = pair.join();
    let server_player = pair.server_player();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::D));
    let mut farthest = 0.0f32;
    for _ in 0..90 {
        pair.frames(1);
        // While it walks, the server's copy is never more than a few frames behind.
        let ours = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
        let theirs = root_cframe(&pair.server.runtime().model().borrow(), server_player).unwrap();
        let apart = (0..3)
            .map(|axis| (ours.position[axis] - theirs.position[axis]).powi(2))
            .sum::<f32>()
            .sqrt();
        farthest = farthest.max(apart);
    }
    assert!(farthest < 2.0, "{farthest}");
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::D));
    pair.frames(30);
    // At rest, the last word went where it cannot be lost.
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(
        here.position[2] < -15.0 && here.position[0] > 15.0,
        "{here:?}"
    );
    assert_eq!(
        root_cframe(&pair.server.runtime().model().borrow(), server_player),
        Some(here)
    );
    let (datagrams, _, _) = *counts.borrow();
    assert!(datagrams > 80, "{datagrams}");
}
