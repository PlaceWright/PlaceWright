//! What crosses for a teleport between the places of a game: where the client is, what
//! becomes of its player's teleport, and what a client's own script asks for.
//!
//! The data of a teleport crosses as a remote's arguments do. The server that sends the
//! player hands it to the client, which hands it to the server it arrives at; that one
//! compares it with the hash in the ticket.

use placewright_core::remote::Argument;
use placewright_transport::{FrameError, Reader, Writer};

use crate::messages::remote::{decode_arguments, encode_arguments};
use crate::messages::wire::{DecodeOther, EncodeOther, NetId};

/// The most bytes the data of one teleport takes.
pub const MOST_TELEPORT_DATA: usize = 1024 * 1024;

/// The server a client has joined, as its scripts read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerFacts {
    /// `game.JobId`, `game.GameId` and `game.PlaceId`.
    pub job: String,
    pub game: u64,
    pub place: u64,
    /// `game.PrivateServerId`, empty for a server open to all.
    pub private_server: String,
    /// Whether the player was teleported here.
    pub arrived: bool,
}

/// A word to a client about the teleport of its player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeleportWord {
    /// It has come so far: the number of a `TeleportState` item.
    State {
        state: u32,
        place: u64,
        spawn: String,
    },
    /// The client is to leave for this server.
    Go {
        server: u64,
        address: String,
        ticket: Vec<u8>,
        place: u64,
        data: Vec<u8>,
        /// The interface a script of the server gave to show on the way.
        gui: Option<NetId>,
    },
    /// The player stays: the number of a `TeleportResult` item and why, with what a
    /// script needs to try again.
    Failed {
        result: u32,
        message: String,
        place: u64,
        job: String,
        data: Vec<u8>,
    },
}

/// A teleport a script of the client asks for, always of its own player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeleportWish {
    pub place: u64,
    /// The `JobId` of the server to go to, or empty.
    pub job: String,
    /// The `SpawnLocation` to arrive at, or empty.
    pub spawn: String,
    pub data: Vec<u8>,
}

const STATE: u8 = 1;
const GO: u8 = 2;
const FAILED: u8 = 3;

/// The data of a teleport as bytes: none for no data. The same data is always the same
/// bytes, so their hash can stand for it.
pub fn encode_data(data: Option<&Argument>, other: Option<EncodeOther>) -> Vec<u8> {
    data.map_or_else(Vec::new, |data| {
        encode_arguments(std::slice::from_ref(data), &|_| None, other)
    })
}

/// Reads [`encode_data`].
pub fn decode_data(
    bytes: &[u8],
    other: Option<DecodeOther>,
) -> Result<Option<Argument>, FrameError> {
    if bytes.is_empty() {
        return Ok(None);
    }
    Ok(decode_arguments(bytes, &|_| None, other)?.pop())
}

fn read_data(payload: &mut Reader<'_>) -> Result<Vec<u8>, FrameError> {
    let data = payload.bytes()?;
    if data.len() > MOST_TELEPORT_DATA {
        let size = data.len();
        return Err(FrameError::Payload(format!(
            "{size} bytes of teleport data"
        )));
    }
    Ok(data.to_vec())
}

impl ServerFacts {
    pub(crate) fn write(&self, out: &mut Writer) {
        out.str(&self.job);
        out.u64(self.game);
        out.u64(self.place);
        out.str(&self.private_server);
        out.u8(u8::from(self.arrived));
    }

    pub(crate) fn read(payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(ServerFacts {
            job: payload.str()?.to_owned(),
            game: payload.u64()?,
            place: payload.u64()?,
            private_server: payload.str()?.to_owned(),
            arrived: payload.u8()? != 0,
        })
    }
}

impl TeleportWord {
    pub(crate) fn write(&self, out: &mut Writer) {
        match self {
            TeleportWord::State {
                state,
                place,
                spawn,
            } => {
                out.u8(STATE);
                out.u32(*state);
                out.u64(*place);
                out.str(spawn);
            }
            TeleportWord::Go {
                server,
                address,
                ticket,
                place,
                data,
                gui,
            } => {
                out.u8(GO);
                out.u64(*server);
                out.str(address);
                out.bytes(ticket);
                out.u64(*place);
                out.bytes(data);
                out.u8(u8::from(gui.is_some()));
                if let Some(gui) = gui {
                    out.u64(gui.0);
                }
            }
            TeleportWord::Failed {
                result,
                message,
                place,
                job,
                data,
            } => {
                out.u8(FAILED);
                out.u32(*result);
                out.str(message);
                out.u64(*place);
                out.str(job);
                out.bytes(data);
            }
        }
    }

    pub(crate) fn read(payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match payload.u8()? {
            STATE => TeleportWord::State {
                state: payload.u32()?,
                place: payload.u64()?,
                spawn: payload.str()?.to_owned(),
            },
            GO => TeleportWord::Go {
                server: payload.u64()?,
                address: payload.str()?.to_owned(),
                ticket: payload.bytes()?.to_vec(),
                place: payload.u64()?,
                data: read_data(payload)?,
                gui: match payload.u8()? {
                    0 => None,
                    _ => Some(NetId(payload.u64()?)),
                },
            },
            FAILED => TeleportWord::Failed {
                result: payload.u32()?,
                message: payload.str()?.to_owned(),
                place: payload.u64()?,
                job: payload.str()?.to_owned(),
                data: read_data(payload)?,
            },
            other => {
                return Err(FrameError::Payload(format!(
                    "a word about a teleport of kind {other}"
                )))
            }
        })
    }
}

impl TeleportWish {
    pub(crate) fn write(&self, out: &mut Writer) {
        out.u64(self.place);
        out.str(&self.job);
        out.str(&self.spawn);
        out.bytes(&self.data);
    }

    pub(crate) fn read(payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(TeleportWish {
            place: payload.u64()?,
            job: payload.str()?.to_owned(),
            spawn: payload.str()?.to_owned(),
            data: read_data(payload)?,
        })
    }
}

/// Reads the data a client hands over as it joins.
pub(crate) fn read_joining(payload: &mut Reader<'_>) -> Result<Vec<u8>, FrameError> {
    read_data(payload)
}

/// One of each word, for the tests of the wire.
#[doc(hidden)]
pub fn samples() -> Vec<TeleportWord> {
    let go = |gui| TeleportWord::Go {
        server: 3,
        address: "quic://127.0.0.1:1/sha256:00".to_owned(),
        ticket: vec![4, 5],
        place: 9_876_543_210_123,
        data: vec![6],
        gui,
    };
    vec![
        TeleportWord::State {
            state: 1,
            place: 2,
            spawn: "North".to_owned(),
        },
        go(None),
        go(Some(NetId(7))),
        TeleportWord::Failed {
            result: 4,
            message: "full".to_owned(),
            place: 2,
            job: "job".to_owned(),
            data: vec![8, 9],
        },
    ]
}
