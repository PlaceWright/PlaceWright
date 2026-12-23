//! The messages between a client and its coordinator, as frames of bytes that any
//! carrier takes as they are: an HTTPS request's body and its answer's, or a call in
//! the same process. The coordinator's side is [`serve`], one call from a request's
//! bytes to the answer's.
//!
//! Every request starts with the client's build id, so that a coordinator of any
//! build can read it and refuse another build with words the player understands.

use placewright_roles::{
    admit, build, AdmitError, Challenge, ClientJoin, Coordinator, GameId, GuestProof,
    GuestPublicKey, Identity, JoinAnswer, Login, PlaceId, ServerAddress, ServerId, Ticket, UserId,
    UserRecord, CHALLENGE_LEN,
};
use placewright_transport::{decode, encode, FrameError, Message, Reader, Writer};

use crate::GuestKey;

/// The path of the coordinator's HTTP API these frames are posted to.
pub const JOIN_PATH: &str = "/v1/join";

/// The codes of a [`FromCoordinator::Refused`].
pub mod refusal {
    /// The client is from another build, or sent what this build cannot read.
    pub const WRONG_BUILD: u32 = 1;
    /// The login proved nobody.
    pub const LOGIN: u32 = 2;
    /// The login was good but no server could be given.
    pub const JOIN: u32 = 3;
}

/// From a client to its coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToCoordinator {
    /// Asks for a challenge to sign, to log in to `game`.
    Challenge { build: String, game: GameId },
    /// Asks to play a place, as the guest the proof proves.
    Join {
        build: String,
        game: GameId,
        place: PlaceId,
        proof: GuestProof,
    },
}

/// From a coordinator to a client: the answer to one [`ToCoordinator`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromCoordinator {
    Challenge(Challenge),
    /// The server to connect to with its ticket, and who the login proved.
    Joined {
        answer: JoinAnswer,
        user: UserRecord,
    },
    /// No. `message` is for the player, as it is.
    Refused {
        code: u32,
        message: String,
    },
}

const CHALLENGE: u8 = 1;
const JOIN: u8 = 2;

const ANSWER_CHALLENGE: u8 = 1;
const JOINED: u8 = 2;
const REFUSED: u8 = 3;

fn write_fixed(out: &mut Writer, bytes: &[u8]) {
    for &byte in bytes {
        out.u8(byte);
    }
}

fn read_challenge_bytes(payload: &mut Reader<'_>) -> Result<Challenge, FrameError> {
    Ok(Challenge(payload.fixed::<CHALLENGE_LEN>()?))
}

impl Message for ToCoordinator {
    fn kind(&self) -> u8 {
        match self {
            ToCoordinator::Challenge { .. } => CHALLENGE,
            ToCoordinator::Join { .. } => JOIN,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            ToCoordinator::Challenge { build, game } => {
                out.str(build);
                out.u64(game.0);
            }
            ToCoordinator::Join {
                build,
                game,
                place,
                proof,
            } => {
                out.str(build);
                out.u64(game.0);
                out.u64(place.0);
                out.u64(proof.game.0);
                write_fixed(out, &proof.key.0);
                write_fixed(out, &proof.challenge.0);
                write_fixed(out, &proof.signature);
            }
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        let build = payload.str()?.to_owned();
        Ok(match kind {
            CHALLENGE => ToCoordinator::Challenge {
                build,
                game: GameId(payload.u64()?),
            },
            JOIN => ToCoordinator::Join {
                build,
                game: GameId(payload.u64()?),
                place: PlaceId(payload.u64()?),
                proof: GuestProof {
                    game: GameId(payload.u64()?),
                    key: GuestPublicKey(payload.fixed()?),
                    challenge: read_challenge_bytes(payload)?,
                    signature: payload.fixed()?,
                },
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}

impl Message for FromCoordinator {
    fn kind(&self) -> u8 {
        match self {
            FromCoordinator::Challenge(_) => ANSWER_CHALLENGE,
            FromCoordinator::Joined { .. } => JOINED,
            FromCoordinator::Refused { .. } => REFUSED,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            FromCoordinator::Challenge(challenge) => write_fixed(out, &challenge.0),
            FromCoordinator::Joined { answer, user } => {
                out.u64(answer.server.0);
                out.str(&answer.address.0);
                out.bytes(&answer.ticket.0);
                out.u64(user.user.0 as u64);
                out.str(&user.name);
                out.str(&user.display_name);
            }
            FromCoordinator::Refused { code, message } => {
                out.u32(*code);
                out.str(message);
            }
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match kind {
            ANSWER_CHALLENGE => FromCoordinator::Challenge(read_challenge_bytes(payload)?),
            JOINED => FromCoordinator::Joined {
                answer: JoinAnswer {
                    server: ServerId(payload.u64()?),
                    address: ServerAddress(payload.str()?.to_owned()),
                    ticket: Ticket(payload.bytes()?.to_vec()),
                },
                user: UserRecord {
                    user: UserId(payload.u64()? as i64),
                    name: payload.str()?.to_owned(),
                    display_name: payload.str()?.to_owned(),
                },
            },
            REFUSED => FromCoordinator::Refused {
                code: payload.u32()?,
                message: payload.str()?.to_owned(),
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}

/// The frame of a message. Only a message over the frame's 16 MiB limit cannot be
/// made, and none of these comes near it.
fn frame(message: &impl Message) -> Vec<u8> {
    encode(message).unwrap_or_default()
}

fn wrong_build(client: &str) -> FromCoordinator {
    FromCoordinator::Refused {
        code: refusal::WRONG_BUILD,
        message: build::wrong_build(client, build::id()),
    }
}

/// The coordinator's side: answers the bytes of one request from a client with the
/// bytes of the answer. A request of another build, or one this build cannot read,
/// is refused with [`refusal::WRONG_BUILD`] before anything else is done.
pub fn serve(
    identity: &mut dyn Identity,
    coordinator: &mut dyn Coordinator,
    request: &[u8],
) -> Vec<u8> {
    let answer = match decode::<ToCoordinator>(request) {
        Err(_) => FromCoordinator::Refused {
            code: refusal::WRONG_BUILD,
            message: build::unreadable_build(build::id()),
        },
        Ok(ToCoordinator::Challenge { build, .. }) if build != build::id() => wrong_build(&build),
        Ok(ToCoordinator::Challenge { game, .. }) => match identity.challenge(game) {
            Ok(challenge) => FromCoordinator::Challenge(challenge),
            Err(error) => FromCoordinator::Refused {
                code: refusal::LOGIN,
                message: error.to_string(),
            },
        },
        Ok(ToCoordinator::Join {
            build,
            game,
            place,
            proof,
        }) => {
            let request = ClientJoin {
                build,
                game,
                place,
                login: Login::Guest(proof),
            };
            match admit(identity, coordinator, &request) {
                Ok((answer, user)) => FromCoordinator::Joined { answer, user },
                Err(error) => FromCoordinator::Refused {
                    code: match error {
                        AdmitError::WrongBuild { .. } => refusal::WRONG_BUILD,
                        AdmitError::Login(_) => refusal::LOGIN,
                        _ => refusal::JOIN,
                    },
                    message: error.to_string(),
                },
            }
        }
    };
    frame(&answer)
}

/// A client's request for a challenge to log in to `game`.
pub fn challenge_request(game: GameId) -> Vec<u8> {
    frame(&ToCoordinator::Challenge {
        build: build::id().to_owned(),
        game,
    })
}

/// A client's request to play `place` of `game`, as the guest `key` is, answering the
/// coordinator's `challenge`.
pub fn join_request(
    key: &GuestKey,
    game: GameId,
    place: PlaceId,
    challenge: &Challenge,
) -> Vec<u8> {
    frame(&ToCoordinator::Join {
        build: build::id().to_owned(),
        game,
        place,
        proof: key.prove(game, challenge),
    })
}

/// Reads the coordinator's answer. A refusal is an error whose words are for the
/// player, and so is an answer this build cannot read.
pub fn read_answer(answer: &[u8]) -> Result<FromCoordinator, String> {
    match decode::<FromCoordinator>(answer) {
        Ok(FromCoordinator::Refused { message, .. }) => Err(message),
        Ok(answer) => Ok(answer),
        Err(_) => Err(
            "The server's answer could not be read: this copy of the game is probably a \
             different version from the server's. Get the current version of the game and \
             try again."
                .to_owned(),
        ),
    }
}

/// The challenge in the coordinator's answer to [`challenge_request`].
pub fn read_challenge(answer: &[u8]) -> Result<Challenge, String> {
    match read_answer(answer)? {
        FromCoordinator::Challenge(challenge) => Ok(challenge),
        _ => Err("the coordinator answered a challenge with something else".to_owned()),
    }
}

/// The server and ticket in the coordinator's answer to [`join_request`], and who
/// the login proved.
pub fn read_joined(answer: &[u8]) -> Result<(JoinAnswer, UserRecord), String> {
    match read_answer(answer)? {
        FromCoordinator::Joined { answer, user } => Ok((answer, user)),
        _ => Err("the coordinator answered a join with something else".to_owned()),
    }
}
