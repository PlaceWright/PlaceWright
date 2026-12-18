//! A coordinator that hears its game servers' word on a channel.
//!
//! A game server tells the coordinator things through the `NoticeSink` in its door,
//! from wherever it runs: a thread, or a child process whose word a thread reads. The
//! wiring puts that word on a channel, and [`Hearing`] takes it in at the start of
//! every call that can change anything.

use std::sync::mpsc;

use placewright_roles::{
    Coordinator, GameId, JoinAnswer, JoinError, JoinRequest, ServerId, ServerNotice, ServerRecord,
    ServerReport, UserId,
};

/// A coordinator, and the channel its servers' word arrives on.
pub struct Hearing {
    coordinator: Box<dyn Coordinator>,
    notices: mpsc::Receiver<ServerNotice>,
}

impl Hearing {
    pub fn new(coordinator: Box<dyn Coordinator>, notices: mpsc::Receiver<ServerNotice>) -> Self {
        Hearing {
            coordinator,
            notices,
        }
    }

    fn hear(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                ServerNotice::Left { game, server, user } => {
                    self.coordinator.leave(game, server, user);
                }
                other => eprintln!("warning: the coordinator does not know {other:?}"),
            }
        }
    }
}

impl Coordinator for Hearing {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError> {
        self.hear();
        self.coordinator.join(request)
    }

    fn leave(&mut self, game: GameId, server: ServerId, user: UserId) {
        self.hear();
        self.coordinator.leave(game, server, user);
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
