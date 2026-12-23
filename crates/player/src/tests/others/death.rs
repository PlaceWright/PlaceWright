//! Another player's death and return.

use placewright_core::humanoid::{self, HumanoidState};

use super::*;

/// Ada dies on the server: Bob sees her die, fall apart and come back.
#[test]
fn another_players_death_and_respawn_are_seen() {
    let mut game = Game::new(place());
    let ada = game.join("Ada");
    let bob = game.join("Bob");
    game.frames(10);
    game.clients[bob]
        .client
        .runtime
        .run_source("other", &watch_humanoid("Ada"));
    let first = find(&game.model(bob), "Workspace.Ada").unwrap();
    game.server
        .run_source("kill", "game.Players.Ada.Character.Humanoid.Health = 0");
    game.frames(5);
    assert!(game.printed(bob).contains(&"died".to_owned()));
    {
        let model = game.model(bob);
        let humanoid = model.find_first_child(first, "Humanoid").unwrap().unwrap();
        assert_eq!(humanoid::state(&model, humanoid), HumanoidState::Dead);
        // Its joints are gone and its parts fall where the server has them.
        assert!(find(&model, "Workspace.Ada.RightFoot.RightAnkle").is_none());
    }
    // Her parts fall where the server's physics puts them, as Bob sees a moment later.
    let foot = |model: &DataModel| {
        let foot = find(model, "Workspace.Ada.RightFoot").unwrap();
        model.read(foot).cframe("CFrame").unwrap().position[1]
    };
    game.frames(7);
    let then = foot(&game.server.runtime().model().borrow());
    game.frames(8);
    let now = foot(&game.server.runtime().model().borrow());
    let seen = foot(&game.model(bob));
    assert!(now < seen && seen < then + 0.5, "{now} {seen} {then}");
    // Half a second after death the server gives her another, and Bob sees it.
    game.frames(20);
    let comings = comings(&game.printed(bob));
    assert_eq!(comings.last().unwrap(), "character Ada true");
    let second = find(&game.model(bob), "Workspace.Ada").unwrap();
    assert_ne!(second, first);
    // Once she has come to rest, Bob has her where she is.
    game.frames(60);
    let server = {
        let model = game.server.runtime().model().borrow();
        root_cframe(&model, game.server_player("Ada")).unwrap()
    };
    assert_eq!(game.root_in(bob, "Ada"), Some(server));
    // And she walks again, as Bob sees, with the same tracks.
    game.push_input(ada, InputEvent::KeyDown(Key::W));
    game.frames(30);
    assert!(across(game.root_in(bob, "Ada").unwrap().position, server.position) > 3.0);
    assert_eq!(
        playing(&animator_of(&game, bob, "Ada")),
        playing(&animator_of(&game, ada, "Ada"))
    );
}
