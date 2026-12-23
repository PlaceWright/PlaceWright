//! Parts that are not a character's: loose ones, constrained ones and one held in a hand.

use super::*;

#[test]
fn loose_parts_are_the_servers_and_the_client_follows_them() {
    let mut place = place();
    let workspace = place.service("Workspace").unwrap();
    let block = place.create("Part").unwrap();
    place.set(block, "Name", Value::string("Block")).unwrap();
    place
        .set(block, "Size", Value::Vector3([2.0, 2.0, 2.0]))
        .unwrap();
    // Further from the player than what a client is given to simulate.
    let high = Value::CFrame(CFrame::from_position([90.0, 20.0, 0.0]));
    place.set(block, "CFrame", high).unwrap();
    place.set_parent(block, Some(workspace)).unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    let place_of = |model: &DataModel| {
        let block = find(model, "Workspace.Block").unwrap();
        match model.get(block, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe,
            _ => panic!("a part has a place"),
        }
    };
    let mut told = vec![place_of(&pair.server.runtime().model().borrow())];
    for frame in 0..120 {
        pair.frames(1);
        // The client shows where the server had it a tenth of a second ago, whatever its
        // own physics would have done.
        told.push(place_of(&pair.server.runtime().model().borrow()));
        let ours = place_of(&pair.client.runtime.model().borrow()).position[1];
        let ago = |n: usize| told[told.len().saturating_sub(n + 1)].position[1];
        let low = (4..=8).map(ago).fold(f32::INFINITY, f32::min);
        let high = (4..=8).map(ago).fold(f32::NEG_INFINITY, f32::max);
        assert!(
            ours >= low - 0.01 && ours <= high + 0.01,
            "frame {frame}: {ours}, and {low} to {high}"
        );
    }
    // At rest, exactly where the server has it.
    let ours = place_of(&pair.client.runtime.model().borrow());
    assert_eq!(Some(&ours), told.last());
    // It fell and came to rest on the floor.
    let rest = place_of(&pair.server.runtime().model().borrow());
    assert!((rest.position[1] - 1.0).abs() < 0.1, "{rest:?}");
}

#[test]
fn a_player_walks_a_loose_ball_along_and_the_client_sees_it_roll() {
    let mut place = place();
    let workspace = place.service("Workspace").unwrap();
    let ball = place.create("Part").unwrap();
    place.set(ball, "Name", Value::string("Ball")).unwrap();
    let item = place
        .class_db()
        .enum_item("PartType", "Ball")
        .unwrap()
        .value;
    place
        .set(ball, "Shape", Value::enum_item("PartType", item))
        .unwrap();
    place
        .set(ball, "Size", Value::Vector3([3.0, 3.0, 3.0]))
        .unwrap();
    // On the ground ahead of the spawn location, which the character walks towards.
    let start = Value::CFrame(CFrame::from_position([0.0, 1.5, -12.0]));
    place.set(ball, "CFrame", start).unwrap();
    place.set_parent(ball, Some(workspace)).unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    let place_of = |model: &DataModel| {
        let ball = find(model, "Workspace.Ball").unwrap();
        match model.get(ball, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe,
            _ => panic!("a part has a place"),
        }
    };
    let rest = place_of(&pair.server.runtime().model().borrow()).position;
    assert!((rest[2] + 12.0).abs() < 0.01, "{rest:?}");

    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    for _ in 0..150 {
        pair.frames(1);
        let theirs = place_of(&pair.server.runtime().model().borrow());
        let ours = place_of(&pair.client.runtime.model().borrow());
        // The ball is this player's to simulate: the server has it where the client
        // had it a moment ago.
        let apart = [0, 1, 2].map(|axis| ours.position[axis] - theirs.position[axis]);
        assert!(
            placewright_core::constraint::length(apart) < 1.5,
            "{ours:?} {theirs:?}"
        );
    }
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    let server = pair.server.runtime().model();
    let server = server.borrow();
    let now = place_of(&server);
    // Pushed well along the way the character walked, and turned as it rolled.
    assert!(now.position[2] < -25.0, "{now:?}");
    assert!(now.rotation[1][1] < 0.99, "{now:?}");
    // The character went where the ball was.
    let player = pair.client.local_player().unwrap();
    let root = in_character(
        &pair.client.runtime.model().borrow(),
        player,
        ROOT_PART_NAME,
    )
    .unwrap();
    let at = match pair.client.runtime.model().borrow().get(root, "CFrame") {
        Ok(Value::CFrame(cframe)) => cframe.position,
        _ => panic!("a root part has a place"),
    };
    assert!(at[2] < -18.0, "{at:?}");
}

/// The constraints place, driven by its own script: the client sees what the server's
/// physics did with it, and reads the same measures from its constraints.
#[test]
fn the_client_follows_the_constraints_place() {
    let place = places::load("08-constraints/Constraints.rbxlx");
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    // Past the servo's first turn, at two seconds, and the time it takes.
    pair.frames(200);
    assert_eq!(pair.server_printed(), Vec::<String>::new());
    assert_eq!(pair.printed(), Vec::<String>::new());
    let theirs = pair.server.runtime().model().borrow();
    let ours = pair.client.runtime.model().borrow();
    let measure = |model: &DataModel, path: &str, property: &str| {
        let id = find(model, &format!("Workspace.Stations.{path}")).unwrap();
        match placewright_core::constraint::worked_out(model, id, property) {
            Some(Value::Number(n)) => n,
            other => panic!("{path}: {other:?}"),
        }
    };
    // The spring still swings, and the client sees it a moment later.
    for (path, property, within) in [
        ("07 HingeConstraint: servo.Servo", "CurrentAngle", 0.01),
        ("08 PrismaticConstraint.Slide", "CurrentPosition", 0.01),
        ("10 SpringConstraint.Free", "CurrentLength", 0.3),
        ("14 RodConstraint.Lean", "CurrentDistance", 0.01),
    ] {
        let (there, here) = (
            measure(&theirs, path, property),
            measure(&ours, path, property),
        );
        assert!((there - here).abs() < within, "{path}: {there} and {here}");
    }
    let turned = measure(&ours, "07 HingeConstraint: servo.Servo", "CurrentAngle");
    assert!((turned - 60.0).abs() < 1.0, "{turned}");
    let servo = "Workspace.Stations.07 HingeConstraint: servo.Servo";
    let target = ours.get(find(&ours, servo).unwrap(), "TargetAngle");
    assert_eq!(target, Ok(Value::Number(60.0)));
}

/// A part welded to a character's hand goes where the hand is, on both sides.
#[test]
fn a_part_welded_to_a_hand_goes_with_it() {
    let mut pair = Pair::new();
    let player = pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    let server_player = pair.server_player();
    {
        let mut model = pair.server.runtime().model().borrow_mut();
        let hand = in_character(&model, server_player, "RightHand").expect("a hand");
        let Ok(Value::CFrame(at)) = model.get(hand, "CFrame") else {
            panic!("a hand has a place");
        };
        let workspace = model.service("Workspace").unwrap();
        let held = model.create("Part").unwrap();
        for (name, value) in [
            ("Name", Value::string("Held")),
            ("Size", Value::Vector3([0.4, 0.4, 3.0])),
            ("CanCollide", Value::Bool(false)),
            (
                "CFrame",
                Value::CFrame(at.times(&CFrame::from_position([0.0, 0.0, -1.5]))),
            ),
        ] {
            model.set(held, name, value).unwrap();
        }
        model.set_parent(held, Some(workspace)).unwrap();
        let weld = model.create("WeldConstraint").unwrap();
        model
            .set(weld, "Part0", Value::Instance(Some(hand)))
            .unwrap();
        model
            .set(weld, "Part1", Value::Instance(Some(held)))
            .unwrap();
        model.set_parent(weld, Some(held)).unwrap();
    }
    pair.frames(60);
    let apart = |model: &DataModel, player: InstanceId| {
        let hand = in_character(model, player, "RightHand").unwrap();
        let held = find(model, "Workspace.Held").expect("the held part");
        let at = |id| match model.get(id, "CFrame") {
            Ok(Value::CFrame(at)) => at,
            _ => panic!("a part has a place"),
        };
        let off = at(hand).inverse().times(&at(held)).position;
        placewright_core::constraint::length([off[0], off[1], off[2] + 1.5])
    };
    let there = apart(&pair.server.runtime().model().borrow(), server_player);
    assert!(there < 0.001, "{there} studs off on the server");
    let here = apart(&pair.client.runtime.model().borrow(), player);
    assert!(here < 0.2, "{here} studs off on the client");
}
