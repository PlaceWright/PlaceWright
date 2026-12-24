//! The client's end of teleports: what its scripts ask goes to the server, what becomes
//! of its player's teleport is heard, and what the player takes along goes from the
//! client that leaves to the one that joins the next server.
//!
//! A client is one stay in one game server. Told to go, it hands its host a
//! [`Departure`]; the host drops the client, makes another on a connection to the server
//! named, and joins with the departure in place of a ticket of the coordinator's.

use placewright_classdata::wire::{decode_other, encode_other};
use placewright_core::remote::Argument;
use placewright_replication::teleport::{decode_data, encode_data};
use placewright_replication::{TeleportWish, TeleportWord, ToServer, MOST_TELEPORT_DATA};
use placewright_roles::{JoinAnswer, PlaceId, ServerAddress, ServerId, Ticket};
use placewright_script::{Belongings, TeleportNews};
use placewright_transport::{Channel, MessageConnection};

use crate::Client;

/// Where a teleport takes the client's player, and what the player takes along.
pub struct Departure {
    /// The server to go to, and the ticket for it.
    pub answer: JoinAnswer,
    pub place: PlaceId,
    pub(crate) luggage: Luggage,
}

/// What a player takes from one place to the next.
#[derive(Default)]
pub(crate) struct Luggage {
    /// The data of the teleport, as the server that sent the player gave it.
    pub(crate) data: Vec<u8>,
    belongings: Belongings,
}

/// The number of `TeleportResult.Failure`.
const FAILURE: u32 = 1;

impl Client {
    /// Where the server has said the player goes, once: the host closes this client and
    /// has a new one [join from there](Self::join_from).
    pub fn take_departure(&mut self) -> Option<Departure> {
        self.departure.take()
    }

    /// As [`join`](Self::join), for a player who was teleported from another server,
    /// with what it takes along.
    pub fn join_from(&mut self, departure: Departure) -> Result<(), String> {
        self.luggage = Some(departure.luggage);
        self.join(&departure.answer.ticket)
    }

    fn data(&self, bytes: &[u8]) -> Option<Argument> {
        match decode_data(bytes, Some(decode_other)) {
            Ok(data) => data,
            Err(error) => {
                self.warn(&format!("the data of a teleport was dropped: {error}"));
                None
            }
        }
    }

    /// Gives the scripts what the player brought, before they start.
    pub(crate) fn unpack(&mut self) {
        if let Some(luggage) = self.luggage.take() {
            let data = self.data(&luggage.data);
            self.runtime.arrive(luggage.belongings, data);
        }
    }

    /// Hears what becomes of the player's teleport.
    pub(crate) fn teleport_told(&mut self, word: TeleportWord) {
        let news = match word {
            TeleportWord::Go {
                server,
                address,
                ticket,
                place,
                data,
                gui,
            } => {
                let gui = gui.and_then(|gui| self.mirror.instance(gui));
                self.departure = Some(Departure {
                    answer: JoinAnswer {
                        server: ServerId(server),
                        address: ServerAddress(address),
                        ticket: Ticket(ticket),
                    },
                    place: PlaceId(place),
                    luggage: Luggage {
                        data,
                        belongings: self.runtime.take_belongings(gui),
                    },
                });
                return;
            }
            TeleportWord::State {
                state,
                place,
                spawn,
            } => TeleportNews::State {
                state,
                place: PlaceId(place),
                spawn,
            },
            TeleportWord::Failed {
                result,
                message,
                place,
                job,
                data,
            } => {
                // One that failed after the client was told to go takes it back.
                self.departure = None;
                TeleportNews::Failed {
                    result,
                    message,
                    place: PlaceId(place),
                    job,
                    data: self.data(&data),
                }
            }
        };
        if let Some(player) = self.player {
            self.runtime.teleport_heard(player, &news);
        }
    }

    /// Sends the teleports the scripts asked for since the last time.
    pub(crate) fn send_wishes(&mut self) -> Result<(), String> {
        for wish in self.runtime.take_teleport_wishes() {
            let data = encode_data(wish.data.as_ref(), Some(encode_other));
            if data.len() > MOST_TELEPORT_DATA {
                let news = TeleportNews::Failed {
                    result: FAILURE,
                    message: format!(
                        "the teleport data takes more than {MOST_TELEPORT_DATA} bytes"
                    ),
                    place: wish.place,
                    job: wish.job,
                    data: None,
                };
                if let Some(player) = self.player {
                    self.runtime.teleport_heard(player, &news);
                }
                continue;
            }
            let message = ToServer::Teleport(TeleportWish {
                place: wish.place.0,
                job: wish.job,
                spawn: wish.spawn,
                data,
            });
            self.connection
                .send_message(Channel::Reliable, &message)
                .map_err(|error| format!("cannot reach the game server: {error}"))?;
        }
        Ok(())
    }
}
