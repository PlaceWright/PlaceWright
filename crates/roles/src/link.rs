//! A client's way to its coordinator: what a client asks of the coordinator, asked in
//! one call and answered by a later one, so a client never waits on a coordinator
//! that is far away.

use crate::{Coordinator, GameId, JoinAnswer, JoinError, JoinRequest, ServerId, UserId};

/// What a client holds of its coordinator. Nothing here waits: an ask returns at
/// once, and its answer is collected by polling, as a data store's is.
pub trait CoordinatorLink {
    /// Asks to join a place. The answer arrives through
    /// [`poll_join`](CoordinatorLink::poll_join). An ask made before the last is
    /// answered is answered too, in order.
    fn ask_join(&mut self, request: &JoinRequest);

    /// The answer to the oldest join asked and not yet answered, once it has
    /// arrived.
    fn poll_join(&mut self) -> Option<Result<JoinAnswer, JoinError>>;

    /// Whether the coordinator is done with the user's seat in `server`, as far as
    /// this side can see, once the client's connection to that server has closed.
    /// The game server tells the coordinator of the leave itself; this is only how
    /// long the client waits for that before it goes.
    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool;
}

/// The link to a coordinator in the client's own process, which answers at once:
/// an ask is carried out when it is made and its answer kept for the next poll.
pub struct InProcessLink {
    coordinator: Box<dyn Coordinator>,
    answers: std::collections::VecDeque<Result<JoinAnswer, JoinError>>,
}

impl InProcessLink {
    pub fn new(coordinator: Box<dyn Coordinator>) -> Self {
        InProcessLink {
            coordinator,
            answers: std::collections::VecDeque::new(),
        }
    }

    /// The coordinator behind the link.
    pub fn coordinator(&mut self) -> &mut dyn Coordinator {
        &mut *self.coordinator
    }
}

impl CoordinatorLink for InProcessLink {
    fn ask_join(&mut self, request: &JoinRequest) {
        let answer = self.coordinator.join(request);
        self.answers.push_back(answer);
    }

    fn poll_join(&mut self) -> Option<Result<JoinAnswer, JoinError>> {
        self.answers.pop_front()
    }

    /// True once the coordinator has heard that the user left and the server it
    /// was alone in, if that was asked to stop, has stopped and been reported.
    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool {
        self.coordinator.poll();
        let record = self
            .coordinator
            .servers(game)
            .into_iter()
            .find(|record| record.server == server);
        match record {
            None => true,
            Some(record) => !record.players.contains(&user) && !record.closing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::fake;
    use crate::ticket::fake::Issuer;
    use crate::{InProcessCoordinator, PlaceId, UserRecord};

    #[test]
    fn an_in_process_link_answers_at_the_next_poll() {
        let (launcher, _started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GameId(1), PlaceId(2), 4);
        let mut link = InProcessLink::new(Box::new(coordinator));
        assert!(link.poll_join().is_none());
        let user = UserRecord {
            user: UserId(5),
            name: "Ada".to_owned(),
            display_name: "Ada".to_owned(),
        };
        link.ask_join(&JoinRequest {
            game: GameId(1),
            place: PlaceId(2),
            user: user.clone(),
        });
        link.ask_join(&JoinRequest {
            game: GameId(1),
            place: PlaceId(9),
            user,
        });
        let first = link.poll_join().unwrap().unwrap();
        assert_eq!(first.server, ServerId(1));
        assert_eq!(link.poll_join(), Some(Err(JoinError::UnknownPlace)));
        assert!(link.poll_join().is_none());
        assert!(!link.poll_left(GameId(1), first.server, UserId(5)));
        link.coordinator().leave(GameId(1), first.server, UserId(5));
        // Asked to stop; the fake server stops when asked, and the poll hears it.
        assert!(link.poll_left(GameId(1), first.server, UserId(5)));
    }
}
