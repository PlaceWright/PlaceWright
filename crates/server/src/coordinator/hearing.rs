//! A coordinator that hears its game servers' word on a channel.
//!
//! A game server tells the coordinator things through the `NoticeSink` in its door,
//! from wherever it runs: a thread, or a child process whose word a thread reads. The
//! wiring puts that word on a channel, and [`Hearing`] takes it in at the start of
//! every call that can change anything.

use std::sync::mpsc;

use placewright_roles::{
    Coordinator, GameId, JoinAnswer, JoinError, JoinRequest, ServerAsk, ServerId, ServerNotice,
    ServerRecord, ServerReport, UserId,
};

/// A coordinator, and the channel its servers' word arrives on.
pub struct Hearing<C: Coordinator = Box<dyn Coordinator>> {
    coordinator: C,
    notices: mpsc::Receiver<ServerNotice>,
}

impl<C: Coordinator> Hearing<C> {
    pub fn new(coordinator: C, notices: mpsc::Receiver<ServerNotice>) -> Self {
        Hearing {
            coordinator,
            notices,
        }
    }

    /// The coordinator itself, as the wiring made it, such as to give it a launcher
    /// that has just come.
    pub fn inner(&mut self) -> &mut C {
        &mut self.coordinator
    }

    fn hear(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                ServerNotice::Left { game, server, user } => {
                    eprintln!(
                        "placewright-server: user {} left game server {server}",
                        user.0
                    );
                    self.coordinator.leave(game, server, user);
                }
                ServerNotice::Asked {
                    game,
                    server,
                    number,
                    ask,
                } => self.coordinator.asked(game, server, number, &ask),
                other => eprintln!("warning: the coordinator does not know {other:?}"),
            }
        }
    }
}

impl<C: Coordinator> Coordinator for Hearing<C> {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError> {
        self.hear();
        let answer = self.coordinator.join(request);
        let user = &request.user;
        match &answer {
            Ok(given) => eprintln!(
                "placewright-server: user {} given a ticket to game server {}",
                user.user.0, given.server
            ),
            Err(why) => eprintln!(
                "placewright-server: user {} cannot join: {why}",
                user.user.0
            ),
        }
        answer
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        self.hear();
        self.coordinator.leave(game, server, user);
    }

    fn asked(&mut self, game: GameId, server: ServerId, number: u64, ask: &ServerAsk) {
        self.hear();
        self.coordinator.asked(game, server, number, ask);
    }

    fn servers(&self, game: GameId) -> Vec<ServerRecord> {
        self.coordinator.servers(game)
    }

    fn report(&mut self, report: &ServerReport) {
        self.hear();
        self.coordinator.report(report);
    }

    fn poll(&mut self) {
        self.hear();
        self.coordinator.poll();
    }
}
