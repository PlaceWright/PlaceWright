//! Players who come one after another, and who leave or vanish.

use super::*;

#[test]
fn players_join_one_after_another_and_each_sees_the_others() {
    let mut game = Game::new(place());
    for name in NAMES {
        game.join(name);
        game.frames(5);
    }
    for (index, own) in NAMES.iter().enumerate() {
        let model = game.model(index);
        let players = model.service("Players").unwrap();
        let local = model.get(players, "LocalPlayer").unwrap();
        assert_eq!(local, Value::Instance(Some(game.clients[index].player)));
        assert_eq!(
            model.get(game.clients[index].player, "Name"),
            Ok(Value::string(*own))
        );
        for name in NAMES {
            for path in [
                format!("Players.{name}"),
                format!("Workspace.{name}.HumanoidRootPart"),
            ] {
                assert!(find(&model, &path).is_some(), "{own} lacks {path}");
            }
            // Each is told the containers of its own player alone.
            for container in ["PlayerGui", "PlayerScripts", "Backpack"] {
                let path = format!("Players.{name}.{container}");
                assert_eq!(find(&model, &path).is_some(), name == *own, "{own}: {path}");
            }
        }
    }
    // `PlayerAdded`, then the player's first `CharacterAdded`, on the server and on
    // every client that was there to hear it.
    let all = [
        "added Ada",
        "character Ada true",
        "added Bob",
        "character Bob true",
        "added Cid",
        "character Cid true",
    ];
    assert_eq!(comings(&game.server_printed()), all);
    assert_eq!(comings(&game.printed(0)), all[2..]);
    assert_eq!(comings(&game.printed(1)), all[4..]);
    assert!(comings(&game.printed(2)).is_empty());
}

/// Three players; one leaves cleanly and one vanishes. The others see each go, the
/// coordinator hears of each, and the server plays on for whoever remains.
#[test]
fn players_who_leave_or_vanish_are_removed_everywhere() {
    let mut game = Game::new(place());
    for name in NAMES {
        game.join(name);
    }
    game.frames(10);
    // Bob vanishes: his transport stops hearing him, and he runs no more.
    game.vanish.borrow()[1].set(true);
    let frozen = game.clients.remove(1);
    game.frames(2);
    let left = |game: &Game| match game.notices.try_recv() {
        Ok(ServerNotice::Left { user, .. }) => Some(user),
        _ => None,
    };
    assert_eq!(left(&game), Some(UserId(named("Bob").user_id)));
    for index in [0, 1] {
        assert!(game.player_in(index, "Bob").is_none());
        assert!(find(&game.model(index), "Workspace.Bob").is_none());
        assert_eq!(
            comings(&game.printed(index)).last().unwrap(),
            "removing Bob"
        );
    }
    drop(frozen);
    // Cid leaves cleanly.
    game.clients.remove(1);
    game.frames(2);
    assert_eq!(left(&game), Some(UserId(named("Cid").user_id)));
    assert!(game.player_in(0, "Cid").is_none());
    assert!(left(&game).is_none());
    let model = game.server.runtime().model().borrow();
    let players = model.children(model.service("Players").unwrap()).unwrap();
    assert_eq!(players.len(), 1);
}
