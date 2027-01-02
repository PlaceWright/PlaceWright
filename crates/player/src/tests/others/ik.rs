//! `IKControl`s across the wire: the instance crosses and each side solves its own copy.

use super::*;

const MAKE: &str = r#"
    local function reach(character, target)
        local ik = Instance.new("IKControl")
        ik.Type = Enum.IKControlType.Position
        ik.ChainRoot = character.LeftUpperArm
        ik.EndEffector = character.LeftHand
        ik.Target = target
        ik.SmoothTime = 0
        ik.Parent = character.Humanoid
        return ik
    end
"#;

/// Where a character's left hand is, in a tree, and as its root part sees it.
fn hand(model: &DataModel, character: &str) -> ([f32; 3], [f32; 3]) {
    let of = |part: &str| {
        let id = find(model, &format!("Workspace.{character}.{part}")).unwrap();
        model.read(id).cframe("CFrame").unwrap()
    };
    let at = of("LeftHand").position;
    (at, of("HumanoidRootPart").point_to_object(at))
}

fn near(a: [f32; 3], b: [f32; 3], within: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < within)
}

fn run(game: &Game, source: &str) {
    game.server.run_source("ik", &format!("{MAKE} {source}"));
}

#[test]
fn every_side_solves_a_control_the_server_made() {
    let mut game = Game::new(place());
    for name in ["Ada", "Bob"] {
        game.join(name);
    }
    run(
        &game,
        r#"
        local rig = PlaceWrightDev.DefaultRig()
        rig.Name = "Guard"
        rig.HumanoidRootPart.Anchored = true
        rig.HumanoidRootPart.CFrame = CFrame.new(20, 10, 0)
        rig.Parent = workspace
        local target = Instance.new("Part")
        target.Name = "Mark"
        target.Anchored = true
        target.CanCollide = false
        target.Position = Vector3.new(18.8, 10.4, -1.2)
        target.Parent = workspace
        _G.ik = reach(rig, target)
        "#,
    );
    game.whole_frames(20);
    let check = |game: &Game, want: [f32; 3]| {
        let server = hand(&game.server.runtime().model().borrow(), "Guard").0;
        assert!(near(server, want, 3e-3), "the server has it at {server:?}");
        for index in 0..2 {
            let seen = hand(&game.model(index), "Guard").0;
            assert!(near(seen, want, 3e-3), "client {index} has it at {seen:?}");
        }
    };
    check(&game, [18.8, 10.4, -1.2]);

    // The target moves, and each side's hand goes along.
    game.server.run_source(
        "move",
        "workspace.Mark.Position = Vector3.new(18.5, 9.9, -1)",
    );
    game.whole_frames(30);
    check(&game, [18.5, 9.9, -1.0]);

    // Where the joints hold the arm is not told: each side finds it.
    {
        let mut server = game.server.runtime().model().borrow_mut();
        let arm = find(&server, "Workspace.Guard.LeftHand").unwrap();
        let away = Value::CFrame(CFrame::from_position([0.0, 500.0, 0.0]));
        server.set(arm, "CFrame", away).unwrap();
        drop(server);
        game.server.send();
        game.clients[0].client.receive().unwrap();
        let seen = hand(&game.model(0), "Guard").0;
        assert!(near(seen, [18.5, 9.9, -1.0], 3e-3), "{seen:?}");
    }

    // One that joins later has the control and solves it too.
    let cid = game.join("Cid");
    game.whole_frames(20);
    let seen = hand(&game.model(cid), "Guard").0;
    assert!(near(seen, [18.5, 9.9, -1.0], 3e-3), "{seen:?}");

    // A target that no client has is one only the server reaches for.
    game.server.run_source(
        "hide",
        "workspace.Mark.Position = Vector3.new(18.8, 10.4, -1.2)
        workspace.Mark.Parent = game:GetService('ServerStorage')",
    );
    game.whole_frames(20);
    let server = hand(&game.server.runtime().model().borrow(), "Guard").0;
    assert!(near(server, [18.8, 10.4, -1.2], 3e-3), "{server:?}");
    let seen = hand(&game.model(0), "Guard").0;
    assert!(near(seen, [18.5, 9.9, -1.0], 3e-3), "{seen:?}");
}

#[test]
fn a_control_on_a_players_character_is_seen_by_all_and_a_clients_own_by_it_alone() {
    let mut game = Game::new(place());
    for name in ["Ada", "Bob"] {
        game.join(name);
    }
    game.whole_frames(30);
    let hold = r#"
        local hold = Instance.new("Attachment")
        hold.Name = "Hold"
        hold.CFrame = CFrame.new(-1.2, 0.4, -1.2)
        hold.Parent = CHARACTER.HumanoidRootPart
        reach(CHARACTER, hold)
    "#;
    run(&game, &hold.replace("CHARACTER", "workspace.Ada"));
    // It holds while she walks and her arms would swing.
    game.push_input(0, InputEvent::KeyDown(placewright_script::Key::W));
    let held = [-1.2, 0.4, -1.2];
    game.whole_frames(20);
    for _ in 0..30 {
        game.whole_frames(1);
        let server = hand(&game.server.runtime().model().borrow(), "Ada").1;
        let seen = [0, 1].map(|index| hand(&game.model(index), "Ada").1);
        for (side, at) in [server, seen[0], seen[1]].into_iter().enumerate() {
            // As on Roblox, `Position` leaves it a little off while an animation plays.
            assert!(near(at, held, 0.3), "side {side} has it at {at:?}");
        }
    }

    let own = format!("{MAKE} {}", hold.replace("CHARACTER", "workspace.Bob"));
    game.clients[1].client.runtime.run_source("own", &own);
    game.whole_frames(20);
    let at = hand(&game.model(1), "Bob").1;
    assert!(near(at, held, 0.3), "{at:?}");
    let server = hand(&game.server.runtime().model().borrow(), "Bob").1;
    let other = hand(&game.model(0), "Bob").1;
    for at in [server, other] {
        assert!(!near(at, held, 0.5), "{at:?}");
    }
}

#[test]
fn a_walking_characters_knee_goes_forwards_on_every_side_with_no_pole() {
    let mut game = Game::new(place());
    for name in ["Ada", "Bob"] {
        game.join(name);
    }
    game.whole_frames(30);
    run(
        &game,
        r#"
        local step = Instance.new("Attachment")
        step.CFrame = CFrame.new(-0.5, -2.2, -0.4)
        step.Parent = workspace.Ada.HumanoidRootPart
        local ik = reach(workspace.Ada, step)
        ik.Type = Enum.IKControlType.Transform
        ik.ChainRoot = workspace.Ada.LeftUpperLeg
        ik.EndEffector = workspace.Ada.LeftFoot
        "#,
    );
    game.push_input(0, InputEvent::KeyDown(placewright_script::Key::W));
    game.whole_frames(20);
    for _ in 0..30 {
        game.whole_frames(1);
        let server = game.server.runtime().model().borrow();
        for model in [&*server, &*game.model(0), &*game.model(1)] {
            let of = |part: &str| {
                let id = find(model, &format!("Workspace.Ada.{part}")).unwrap();
                model.read(id).cframe("CFrame").unwrap()
            };
            let root = of("HumanoidRootPart");
            // The knee is at the top of the shin.
            let knee = of("LeftLowerLeg").point_to_world([0.0, 0.413, 0.0]);
            let [knee, foot] = [knee, of("LeftFoot").position].map(|at| root.point_to_object(at));
            assert!(near(foot, [-0.5, -2.2, -0.4], 0.15), "{foot:?}");
            assert!(knee[2] < -0.6, "{knee:?}");
        }
        // No constraint shows that it has limits.
        for model in [&*server, &*game.model(0)] {
            let ada = find(model, "Workspace.Ada").unwrap();
            let mut below = model.descendants(ada).unwrap().into_iter();
            assert!(!below.any(|id| model.is_a(id, "Constraint") == Ok(true)));
        }
    }
}
