//! A client's way to its coordinator: what a client asks of the coordinator, asked in
//! one call and answered by a later one, so a client never waits on a coordinator
//! that is far away.

use crate::{
    admit, ClientJoin, Coordinator, GameId, Identity, JoinAnswer, Login, PlaceId, ServerId, UserId,
    UserRecord,
};

/// What a join is answered with: the server and its ticket, and who the login proved;
/// or words for the player.
pub type Joined = Result<(JoinAnswer, UserRecord), String>;

/// What a client holds of its coordinator. Nothing here waits: an ask returns at
/// once, and its answer is collected by polling, as a data store's is.
pub trait CoordinatorLink {
    /// Asks to join a place of a game, logged in as the link's user, with this
    /// build's id. The answer arrives through
    /// [`poll_join`](CoordinatorLink::poll_join). An ask made before the last is
    /// answered is answered too, in order.
    fn ask_join(&mut self, game: GameId, place: PlaceId);

    /// The answer to the oldest join asked and not yet answered, once it has
    /// arrived.
    fn poll_join(&mut self) -> Option<Joined>;

    /// Whether the coordinator is done with the user's seat in `server`, as far as
    /// this side can see, once the client's connection to that server has closed.
    /// The game server tells the coordinator of the leave itself; this is only how
    /// long the client waits for that before it goes.
    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool;
}

/// The link to a coordinator and an identity role in the client's own process,
/// which answers at once: an ask is [`admit`]ted when it is made, with `login`, and
/// its answer kept for the next poll.
pub struct InProcessLink {
    coordinator: Box<dyn Coordinator>,
    identity: Box<dyn Identity>,
    login: Login,
    answers: std::collections::VecDeque<Joined>,
}

impl InProcessLink {
    pub fn new(
        coordinator: Box<dyn Coordinator>,
        identity: Box<dyn Identity>,
        login: Login,
    ) -> Self {
        InProcessLink {
            coordinator,
            identity,
            login,
            answers: std::collections::VecDeque::new(),
        }
    }

    /// The coordinator behind the link.
    pub fn coordinator(&mut self) -> &mut dyn Coordinator {
        &mut *self.coordinator
    }
}

impl CoordinatorLink for InProcessLink {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        let request = ClientJoin {
            build: crate::build::id().to_owned(),
            game,
            place,
            login: self.login.clone(),
        };
        let answer = admit(&mut *self.identity, &mut *self.coordinator, &request);
        self.answers
            .push_back(answer.map_err(|error| error.to_string()));
    }

    fn poll_join(&mut self) -> Option<Joined> {
        // Nothing else gives the coordinator a turn while the player plays, and its
        // servers may have asked it something.
        self.coordinator.poll();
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
    use crate::coordinator::launcher::fake;
    use crate::coordinator::ticket::fake::Issuer;
    use crate::{InProcessCoordinator, LocalIdentity};

    #[test]
    fn an_in_process_link_answers_at_the_next_poll() {
        let (launcher, _started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GameId(1), PlaceId(2), 4);
        let identity = Box::new(LocalIdentity::default());
        let mut link = InProcessLink::new(Box::new(coordinator), identity, Login::Local);
        assert!(link.poll_join().is_none());
        link.ask_join(GameId(1), PlaceId(2));
        link.ask_join(GameId(1), PlaceId(9));
        let (first, user) = link.poll_join().unwrap().unwrap();
        assert_eq!(first.server, ServerId(1));
        assert_eq!(user.user, UserId(1));
        let unknown = link.poll_join().unwrap().unwrap_err();
        assert!(unknown.contains("no such place"), "{unknown}");
        assert!(link.poll_join().is_none());
        assert!(!link.poll_left(GameId(1), first.server, UserId(1)));
        link.coordinator().leave(GameId(1), first.server, UserId(1));
        // Asked to stop; the fake server stops when asked, and the poll hears it.
        assert!(link.poll_left(GameId(1), first.server, UserId(1)));
    }
}
