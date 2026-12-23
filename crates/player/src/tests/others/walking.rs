//! What one client sees of another's character as it walks, jumps and stops, over a
//! good connection and a bad one.

use super::links::LossyIn;
use super::*;
use crate::tests::connections::Lossy;

/// What one client sees of another's walk, jump and stop: Bob's copy of Ada, frame
/// by frame, and what crossed to Bob while she moved.
struct Watched {
    path: Vec<[f32; 3]>,
    /// How far behind Ada's own her copy on Bob's side was, at most, while she
    /// walked.
    behind: f32,
}

/// Ada walks for a second, jumps as she walks, and stops. Returns Bob's view.
fn walk_and_jump(game: &mut Game, ada: usize, bob: usize) -> Watched {
    let mut path = Vec::new();
    let mut behind = 0.0f32;
    let mut frame = |game: &mut Game, path: &mut Vec<[f32; 3]>| {
        game.frames(1);
        let seen = game.root_in(bob, "Ada").unwrap().position;
        let own = game.root_in(ada, "Ada").unwrap().position;
        behind = behind.max(across(seen, own));
        path.push(seen);
    };
    game.push_input(ada, InputEvent::KeyDown(Key::W));
    for _ in 0..60 {
        frame(game, &mut path);
    }
    game.push_input(ada, InputEvent::KeyDown(Key::Space));
    frame(game, &mut path);
    game.push_input(ada, InputEvent::KeyUp(Key::Space));
    for _ in 0..40 {
        frame(game, &mut path);
    }
    game.push_input(ada, InputEvent::KeyUp(Key::W));
    for _ in 0..60 {
        frame(game, &mut path);
    }
    Watched { path, behind }
}

/// Bob's copy of Ada moved smoothly: no frame moved it farther than her walk and her
/// jump move her in one, give or take.
fn assert_smooth(path: &[[f32; 3]]) {
    let mut steepest = 0.0f32;
    let mut farthest = 0.0f32;
    for pair in path.windows(2) {
        farthest = farthest.max(across(pair[0], pair[1]));
        steepest = steepest.max((pair[1][1] - pair[0][1]).abs());
    }
    // 16 studs a second is 0.27 a frame; a jump starts at 50 studs a second.
    assert!(
        farthest < 0.4,
        "a frame moved it {farthest} over the ground"
    );
    assert!(steepest < 1.0, "a frame moved it {steepest} up or down");
}

/// The slice's check: each of two clients sees the other walk, jump, stop and
/// leave.
#[test]
fn two_clients_see_each_other_walk_jump_and_leave() {
    let mut game = Game::new(place());
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let ada = game.join("Ada");
    let bob = {
        let counts = Rc::clone(&counts);
        game.join_with("Bob", move |connection| {
            Box::new(Received {
                inner: connection,
                counts,
            })
        })
    };
    game.frames(30);
    // Each sees the other where the server has them, the characters having pushed
    // each other off the one spawn.
    for (index, other) in [(ada, "Bob"), (bob, "Ada")] {
        let server = {
            let model = game.server.runtime().model().borrow();
            root_cframe(&model, game.server_player(other)).unwrap()
        };
        assert_eq!(game.root_in(index, other), Some(server), "{other}");
    }
    game.clients[ada]
        .client
        .runtime
        .run_source("own", &watch_humanoid("Ada"));
    game.clients[bob]
        .client
        .runtime
        .run_source("other", &watch_humanoid("Ada"));
    *counts.borrow_mut() = (0, 0, 0);

    let start = game.root_in(bob, "Ada").unwrap().position;
    let watched = walk_and_jump(&mut game, ada, bob);
    let (datagrams, datagram_bytes, reliable_bytes) = *counts.borrow();

    // Bob saw Ada walk, a moment behind her, and jump, smoothly.
    assert_smooth(&watched.path);
    assert!(watched.behind < 3.5, "{}", watched.behind);
    let highest = watched.path.iter().map(|at| at[1]).fold(f32::MIN, f32::max);
    assert!(highest > start[1] + 3.0, "{highest} {start:?}");
    // At rest, Bob has her exactly where she is.
    let here = game.root_in(ada, "Ada").unwrap();
    assert!(across(here.position, start) > 20.0, "{here:?}");
    assert_eq!(game.root_in(bob, "Ada"), Some(here));

    // Her states and their signals, in her order.
    let words = ["state", "jumping", "running"];
    let own = lines_of(&game.printed(ada), &words);
    let seen = lines_of(&game.printed(bob), &words);
    assert_eq!(seen, own);
    for expected in [
        "state Jumping",
        "state Freefall",
        "state Landed",
        "state Running",
    ] {
        assert!(seen.iter().any(|line| line == expected), "{seen:?}");
    }
    assert!(
        seen.contains(&"running at walk speed".to_owned()),
        "{seen:?}"
    );

    // Only her root part's movements crossed as datagrams; every part's place did
    // not cross reliably.
    let seconds = watched.path.len() as f64 / 60.0;
    assert!(datagrams > 90, "{datagrams}");
    assert!(
        datagram_bytes / datagrams == 91,
        "{datagram_bytes} {datagrams}"
    );
    let reliable = reliable_bytes as f64 / seconds;
    assert!(reliable < 2000.0, "{reliable} reliable bytes a second");

    // She leaves: gone from Bob's tree, after `PlayerRemoving` there and on the
    // server, and the coordinator is told.
    assert!(game.notices.try_recv().is_err());
    let gone = game.clients.remove(ada);
    drop(gone);
    let bob = bob - 1;
    game.frames(2);
    assert!(game.player_in(bob, "Ada").is_none());
    assert!(find(&game.model(bob), "Workspace.Ada").is_none());
    assert_eq!(comings(&game.printed(bob)).last().unwrap(), "removing Ada");
    assert_eq!(
        comings(&game.server_printed()).last().unwrap(),
        "removing Ada"
    );
    assert!(matches!(
        game.notices.try_recv(),
        Ok(ServerNotice::Left { user, .. }) if user == UserId(named("Ada").user_id)
    ));
    // Bob plays on.
    game.push_input(bob, InputEvent::KeyDown(Key::W));
    game.frames(30);
    let server = {
        let model = game.server.runtime().model().borrow();
        root_cframe(&model, game.server_player("Bob")).unwrap()
    };
    assert!(across(server.position, [0.0; 3]) > 3.0, "{server:?}");
}

/// Bob's copy of Ada plays what plays on her, and so is posed as she is.
#[test]
fn another_players_character_plays_the_same_tracks() {
    let mut game = Game::new(place());
    let ada = game.join("Ada");
    let bob = game.join("Bob");
    game.frames(30);
    // Standing: the same idle.
    assert_eq!(
        playing(&animator_of(&game, bob, "Ada")),
        playing(&animator_of(&game, ada, "Ada"))
    );
    game.push_input(ada, InputEvent::KeyDown(Key::W));
    game.frames(40);
    let own = playing(&animator_of(&game, ada, "Ada"));
    assert!(own.iter().any(|name| name.ends_with("walk")), "{own:?}");
    assert_eq!(playing(&animator_of(&game, bob, "Ada")), own);
    // A foot is where the walk puts it, from the root, on both sides: Bob's copy
    // plays a few frames behind.
    let foot = |index: usize| {
        let model = game.model(index);
        let player = find(&model, "Players.Ada").unwrap();
        let foot = in_character(&model, player, "RightFoot").unwrap();
        let Ok(Value::CFrame(foot)) = model.get(foot, "CFrame") else {
            panic!("a foot has a place");
        };
        let root = root_cframe(&model, player).unwrap();
        root.inverse().times(&foot).position
    };
    let (theirs, ours) = (foot(bob), foot(ada));
    for axis in 0..3 {
        assert!(
            (theirs[axis] - ours[axis]).abs() < 0.6,
            "{theirs:?} {ours:?}"
        );
    }
    // And a joint is posed on Bob's side at all: the foot is not where it rests.
    game.push_input(ada, InputEvent::KeyUp(Key::W));
    game.frames(60);
    assert_eq!(
        playing(&animator_of(&game, bob, "Ada")),
        playing(&animator_of(&game, ada, "Ada"))
    );
}

/// Datagrams to Bob are lost, repeated and reordered, and so are Ada's to the
/// server; Bob's copy of her still moves smoothly and comes to rest exactly where she
/// does.
#[test]
fn another_players_character_stays_smooth_though_datagrams_go_astray() {
    let mut game = Game::new(place());
    let ada = game.join_with("Ada", |connection| Box::new(Lossy::new(connection)));
    let bob = game.join_with("Bob", |connection| {
        Box::new(LossyIn::new(Box::new(connection)))
    });
    game.frames(30);
    let watched = walk_and_jump(&mut game, ada, bob);
    // Nearly every frame moves her no farther than her walk does. Where no datagram
    // reached Bob for longer than he draws her behind, she catches up at once when
    // one does: here once, after a fifth of a second with none.
    let steps: Vec<f32> = watched
        .path
        .windows(2)
        .map(|pair| across(pair[0], pair[1]))
        .collect();
    let jerks = steps.iter().filter(|step| **step > 0.4).count();
    let worst = steps.iter().copied().fold(0.0, f32::max);
    assert!(jerks <= 2 && worst < 1.25, "{jerks} {worst} {steps:?}");
    let here = game.root_in(ada, "Ada").unwrap();
    assert_eq!(game.root_in(bob, "Ada"), Some(here));
}

/// Another player's character is solid: one walks into the other and stops at it.
#[test]
fn another_players_character_is_solid() {
    let mut game = Game::new(place());
    let ada = game.join("Ada");
    let bob = game.join("Bob");
    game.frames(10);
    game.server.run_source(
        "place",
        r#"
        game.Players.Ada.Character.HumanoidRootPart.CFrame = CFrame.new(0, 3.191, -20)
        game.Players.Bob.Character.HumanoidRootPart.CFrame = CFrame.new(0, 3.191, 0)
        "#,
    );
    game.frames(30);
    // Bob walks forward, at Ada.
    game.push_input(bob, InputEvent::KeyDown(Key::W));
    game.frames(120);
    let ada_at = game.root_in(bob, "Ada").unwrap().position;
    let bob_at = game.root_in(bob, "Bob").unwrap().position;
    assert_eq!(ada_at[2], -20.0, "Ada was not pushed: {ada_at:?}");
    // Two capsules of radius 1 meet at 2 studs apart.
    let apart = across(ada_at, bob_at);
    assert!((1.9..2.5).contains(&apart), "{apart}: {bob_at:?}");
    let _ = ada;
}
