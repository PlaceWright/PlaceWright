//! The first messages: a greeting and a round-trip probe. Replication messages join
//! them in later slices.

use crate::frame::{FrameError, Message, Reader, Writer};

/// Messages that manage a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    /// The first message from a client: which build it is.
    Hello { build_id: String },
    /// Asks the other end to answer with a [`Control::Pong`] carrying the same number.
    Ping { sequence: u32 },
    /// The answer to a [`Control::Ping`].
    Pong { sequence: u32 },
}

const HELLO: u8 = 1;
const PING: u8 = 2;
const PONG: u8 = 3;

impl Message for Control {
    fn kind(&self) -> u8 {
        match self {
            Control::Hello { .. } => HELLO,
            Control::Ping { .. } => PING,
            Control::Pong { .. } => PONG,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            Control::Hello { build_id } => out.str(build_id),
            Control::Ping { sequence } | Control::Pong { sequence } => out.u32(*sequence),
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match kind {
            HELLO => Control::Hello {
                build_id: payload.str()?.to_owned(),
            },
            PING => Control::Ping {
                sequence: payload.u32()?,
            },
            PONG => Control::Pong {
                sequence: payload.u32()?,
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}
