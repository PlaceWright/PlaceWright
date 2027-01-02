//! The game server's end of teleports: what its scripts ask goes to the coordinator, the
//! answers come back, and each player's client is told what becomes of it.
//!
//! The coordinator is asked through the server's [`Door`](super::server::Door) and answers when it can; the
//! server goes on meanwhile. A client that is told to go closes its connection itself.
//! One that is still here when its ticket for the other server has expired has not gone:
//! its seat there is given back, and its player stays.

use std::sync::mpsc;

use placewright_classdata::wire::{decode_other, encode_other};
use placewright_core::remote::Argument;
use placewright_core::InstanceId;
use placewright_pack::Hash;
use placewright_replication::teleport::{decode_data, encode_data};
use placewright_replication::{
    ServerFacts, TeleportWish, TeleportWord, ToClient, MOST_TELEPORT_DATA,
};
use placewright_roles::{
    Arrival, PlaceId, Refused, Seat, ServerAsk, ServerId, ServerNotice, ServerReply, Teleport,
    TeleportError, UserId, UserRecord,
};
use placewright_script::{Here, Leaving, TeleportAsk, TeleportNews, Wish};

use super::lines::Caused;
use super::server::GameServer;

/// The coordinator's answers to what a game server asked, as its thread or process hears
/// them: each with the number it was asked with.
pub type Replies = mpsc::Receiver<(u64, ServerReply)>;

/// How long a client that was told to go may take, in seconds: as long as its ticket
/// for the other server is good.
const TIME_TO_GO: f64 = 30.0;

/// A client that was told to go to another server.
#[derive(Clone, Copy, Debug)]
pub(super) struct Departing {
    pub(super) server: ServerId,
    since: f64,
}

impl GameServer {
    /// Which server this is, for its scripts.
    pub(super) fn here(door: &super::server::Door) -> Here {
        Here {
            job: door.job.clone(),
            game: door.gate.game(),
            place: door.gate.place(),
            private_server: door.private_server.clone(),
        }
    }

    /// Which server this is, for a client whose player came with `arrival` or without.
    pub(super) fn facts(&self, arrived: bool) -> ServerFacts {
        let here = Self::here(&self.door);
        ServerFacts {
            job: here.job,
            game: here.game.0,
            place: here.place.0,
            private_server: here.private_server,
            arrived,
        }
    }

    /// Where a player who joins with this ticket came from, and the data it brings if
    /// that is the data it was sent with.
    pub(super) fn arrival(
        &mut self,
        seat: &Seat,
        data: &[u8],
    ) -> Option<(Arrival, Option<Argument>)> {
        let arrival = seat.arrival.clone()?;
        let brought = match arrival.data {
            Some(hash) if Hash::of(data).0 == hash => decode_data(data, Some(decode_other)).ok(),
            Some(_) => {
                let what = format!(
                    "user {} brought other data than it was teleported with, which is dropped",
                    seat.user
                );
                let now = (self.clock)();
                (self.lines).warn(Caused::TeleportData, seat.user, now, &what);
                None
            }
            None => None,
        };
        Some((arrival, brought.flatten()))
    }

    /// Gives a user's seat in a server back to the coordinator.
    pub(super) fn give_back(&mut self, server: ServerId, user: UserId) {
        let game = self.door.gate.game();
        (self.door.notices)(&ServerNotice::Left { game, server, user });
    }

    /// A client's script has its player go somewhere.
    pub(super) fn teleport_wished(&mut self, index: usize, wish: TeleportWish) {
        let Some(player) = self.clients[index].here() else {
            return;
        };
        let data = match decode_data(&wish.data, Some(decode_other)) {
            Ok(data) => data,
            Err(error) => {
                if let Some(user) = self.clients[index].user {
                    let what = format!("teleport data of user {user} was dropped: {error}");
                    let now = (self.clock)();
                    (self.lines).warn(Caused::TeleportData, user, now, &what);
                }
                return;
            }
        };
        let wish = Wish {
            place: PlaceId(wish.place),
            job: wish.job,
            spawn: wish.spawn,
            data,
        };
        self.runtime.teleport_wished(player, wish);
    }

    /// Passes on what is new of the teleports, once each turn.
    pub(super) fn run_teleports(&mut self) {
        while let Some((number, reply)) = self.door.replies.as_ref().and_then(|r| r.try_recv().ok())
        {
            self.runtime.teleport_answered(number, reply);
        }
        for (number, ask) in self.runtime.take_teleport_asks() {
            match self.question(ask) {
                Ok(ask) => (self.door.notices)(&ServerNotice::Asked {
                    game: self.door.gate.game(),
                    server: self.door.gate.server(),
                    number,
                    ask,
                }),
                Err(why) => {
                    let refused = TeleportError::new(Refused::Failure, why);
                    let reply = ServerReply::Refused(refused);
                    self.runtime.teleport_answered(number, reply);
                }
            }
        }
        let now = self.runtime.time();
        for index in 0..self.clients.len() {
            let late = |departing: &Departing| now - departing.since > TIME_TO_GO;
            let Some(departing) = self.clients[index].departing.filter(late) else {
                continue;
            };
            self.clients[index].departing = None;
            if let Some((user, player)) = self.clients[index].user.zip(self.clients[index].here()) {
                self.give_back(departing.server, user);
                let why = "the player's client did not leave for the other server in time";
                self.runtime.teleport_undone(player, why);
            }
        }
        for (player, news) in self.runtime.take_teleport_news() {
            self.pass_on(player, news, now);
        }
    }

    /// What the scripts ask as the coordinator is asked it.
    fn question(&self, ask: TeleportAsk) -> Result<ServerAsk, String> {
        Ok(match ask {
            TeleportAsk::Reserve { place } => ServerAsk::Reserve { place },
            TeleportAsk::Find { user } => ServerAsk::Find { user },
            TeleportAsk::Leave(leaving) => ServerAsk::Teleport(self.teleport(&leaving)?),
        })
    }

    fn teleport(&self, leaving: &Leaving) -> Result<Teleport, String> {
        // Who a player is is what its ticket said, whatever its instance says now.
        let record = |player: &InstanceId| {
            let client = self.clients.iter().find(|c| c.here() == Some(*player));
            client.and_then(|client| client.record.clone())
        };
        let players: Option<Vec<UserRecord>> = leaving.players.iter().map(record).collect();
        let data = encode_data(leaving.data.as_ref(), Some(encode_other));
        if data.len() > MOST_TELEPORT_DATA {
            return Err(format!(
                "the teleport data takes more than {MOST_TELEPORT_DATA} bytes"
            ));
        }
        Ok(Teleport {
            place: leaving.place,
            to: leaving.to.clone(),
            players: players.ok_or("a player has left the game")?,
            spawn: leaving.spawn.clone(),
            data: (!data.is_empty()).then(|| Hash::of(&data).0),
            by_server: leaving.by_server,
        })
    }

    /// Tells a player's client what becomes of its teleport.
    fn pass_on(&mut self, player: InstanceId, news: TeleportNews, now: f64) {
        let index = self.clients.iter().position(|c| c.here() == Some(player));
        let word = match news {
            TeleportNews::Go {
                user,
                answer,
                place,
                data,
                gui,
            } => {
                let Some(index) = index else {
                    // It left before the answer came.
                    return self.give_back(answer.server, user);
                };
                let client = &mut self.clients[index];
                client.departing = Some(Departing {
                    server: answer.server,
                    since: now,
                });
                let gui = gui.filter(|gui| client.view.knows(*gui));
                TeleportWord::Go {
                    server: answer.server.0,
                    address: answer.address.0,
                    ticket: answer.ticket.0,
                    place: place.0,
                    data: encode_data(data.as_ref(), Some(encode_other)),
                    gui: gui.map(|gui| self.replicator.name(gui)),
                }
            }
            TeleportNews::State {
                state,
                place,
                spawn,
            } => TeleportWord::State {
                state,
                place: place.0,
                spawn,
            },
            TeleportNews::Failed {
                result,
                message,
                place,
                job,
                data,
            } => TeleportWord::Failed {
                result,
                message,
                place: place.0,
                job,
                data: encode_data(data.as_ref(), Some(encode_other)),
            },
        };
        if let Some(index) = index {
            self.send_to(index, &ToClient::Teleport(word));
        }
    }
}
