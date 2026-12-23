//! Leaving a game: the seat is given up once the client's connection has closed.

use placewright_roles::{CoordinatorLink, GameId, ServerId, UserId};

/// How many times the run asks the coordinator, once the client has gone, whether it
/// has heard so, and how long it waits between two.
const LEAVE_TURNS: u32 = 600;
const LEAVE_TURN: std::time::Duration = std::time::Duration::from_millis(5);

/// Waits, once the client's connection has closed, until the coordinator is done
/// with the user's seat, as far as the player can see: with a coordinator in this
/// process, until it has heard from the server that the user left, and then until
/// that server, if it was asked to stop for it, has stopped.
pub fn leave(
    coordinator: &mut dyn CoordinatorLink,
    game: GameId,
    server: ServerId,
    user: UserId,
) -> Result<(), String> {
    for _ in 0..LEAVE_TURNS {
        if coordinator.poll_left(game, server, user) {
            return Ok(());
        }
        std::thread::sleep(LEAVE_TURN);
    }
    Err("the game server did not hear the player leave".to_owned())
}
