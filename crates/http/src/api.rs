//! The coordinator's HTTP API: its paths and the JSON each carries.
//!
//! Every path starts with the version, `/v1`. A body is JSON. A field this side does
//! not know is ignored and a field it misses takes its default where it has one, so
//! either end can add to a message before the other knows of it.

use serde::{Deserialize, Serialize};

use placewright_roles::{
    GameId, JoinAnswer, JoinError, JoinRequest, LaunchError, PlaceId, ServerAddress, ServerId,
    ServerRecord, Ticket, UserId, UserRecord,
};

/// `POST`: asks to join a place. Takes a [`JoinBody`]; answers 200 with a
/// [`JoinReply`], or an [`ErrorReply`].
pub const JOIN: &str = "/v1/join";
/// `GET`: whether the coordinator is up, and the servers it runs. Answers 200 with a
/// [`Health`].
pub const HEALTH: &str = "/v1/health";

/// The most bytes a request's body may have.
pub const MOST_BODY: usize = 64 * 1024;

/// The longest `Name` or `DisplayName` a join may carry, in bytes.
pub const LONGEST_NAME: usize = 64;

/// Who is joining. Until logins are built the coordinator takes the client's word
/// for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserBody {
    pub id: i64,
    pub name: String,
    pub display_name: String,
}

/// The body of a [`JOIN`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinBody {
    pub game: u64,
    pub place: u64,
    pub user: UserBody,
}

/// The answer to a [`JOIN`]: the server, where to reach it and the ticket for the
/// user's seat, as hex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinReply {
    pub server: u64,
    pub address: String,
    pub ticket: String,
}

/// Why a request was not answered: a code a program reads and a message a person
/// does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorReply {
    pub error: String,
    pub message: String,
}

/// The codes of an [`ErrorReply`].
pub mod code {
    /// The request could not be read. Status 400.
    pub const BAD_REQUEST: &str = "bad_request";
    /// No such place of that game. Status 404.
    pub const UNKNOWN_PLACE: &str = "unknown_place";
    /// There is nothing to start a server with. Status 503.
    pub const NO_LAUNCHER: &str = "no_launcher";
    /// A server could not be started. Status 503.
    pub const LAUNCH_FAILED: &str = "launch_failed";
    /// The coordinator is stopping. Status 503.
    pub const STOPPING: &str = "stopping";
}

/// The answer to a [`HEALTH`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub servers: Vec<HealthServer>,
}

/// One running server, as [`HEALTH`] tells it: who is in it is not told, only how
/// many.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthServer {
    pub game: u64,
    pub place: u64,
    pub server: u64,
    pub players: usize,
    pub max_players: usize,
    pub closing: bool,
}

impl JoinBody {
    pub fn from_request(request: &JoinRequest) -> JoinBody {
        JoinBody {
            game: request.game.0,
            place: request.place.0,
            user: UserBody {
                id: request.user.user.0,
                name: request.user.name.clone(),
                display_name: request.user.display_name.clone(),
            },
        }
    }

    /// The request, or why it cannot be one.
    pub fn to_request(&self) -> Result<JoinRequest, String> {
        for (what, text) in [
            ("name", &self.user.name),
            ("display_name", &self.user.display_name),
        ] {
            if text.is_empty() || text.len() > LONGEST_NAME || text.chars().any(char::is_control) {
                return Err(format!(
                    "the user's {what} must be 1 to {LONGEST_NAME} bytes with no control characters"
                ));
            }
        }
        Ok(JoinRequest {
            game: GameId(self.game),
            place: PlaceId(self.place),
            user: UserRecord {
                user: UserId(self.user.id),
                name: self.user.name.clone(),
                display_name: self.user.display_name.clone(),
            },
        })
    }
}

impl JoinReply {
    pub fn from_answer(answer: &JoinAnswer) -> JoinReply {
        JoinReply {
            server: answer.server.0,
            address: answer.address.0.clone(),
            ticket: hex(&answer.ticket.0),
        }
    }

    pub fn to_answer(&self) -> Result<JoinAnswer, String> {
        let ticket = unhex(&self.ticket).ok_or("the ticket is not hex")?;
        Ok(JoinAnswer {
            server: ServerId(self.server),
            address: ServerAddress(self.address.clone()),
            ticket: Ticket(ticket),
        })
    }
}

impl ErrorReply {
    /// The status and the body a join error is answered with.
    pub fn from_join_error(error: &JoinError) -> (u16, ErrorReply) {
        let (status, code) = match error {
            JoinError::UnknownPlace => (404, code::UNKNOWN_PLACE),
            JoinError::NoLauncher => (503, code::NO_LAUNCHER),
            _ => (503, code::LAUNCH_FAILED),
        };
        let reply = ErrorReply {
            error: code.to_owned(),
            message: error.to_string(),
        };
        (status, reply)
    }

    /// The join error an answer with this body stands for.
    pub fn to_join_error(&self) -> JoinError {
        match self.error.as_str() {
            code::UNKNOWN_PLACE => JoinError::UnknownPlace,
            code::NO_LAUNCHER => JoinError::NoLauncher,
            code::LAUNCH_FAILED => JoinError::Launch(LaunchError::Failed(self.message.clone())),
            _ => JoinError::Unreachable(format!("the coordinator said: {}", self.message)),
        }
    }
}

impl HealthServer {
    pub fn from_record(record: &ServerRecord) -> HealthServer {
        HealthServer {
            game: record.game.0,
            place: record.place.0,
            server: record.server.0,
            players: record.players.len(),
            max_players: record.max_players,
            closing: record.closing,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_join_crosses_as_json_and_back() {
        let request = JoinRequest {
            game: GameId(3),
            place: PlaceId(4),
            user: UserRecord {
                user: UserId(-5),
                name: "Ada".to_owned(),
                display_name: "Ada L".to_owned(),
            },
        };
        let text = serde_json::to_string(&JoinBody::from_request(&request)).unwrap();
        assert_eq!(
            text,
            r#"{"game":3,"place":4,"user":{"id":-5,"name":"Ada","display_name":"Ada L"}}"#
        );
        // A field this side does not know is ignored.
        let extended = text.replace(r#""game":3"#, r#""game":3,"login":{"kind":"guest"}"#);
        let body: JoinBody = serde_json::from_str(&extended).unwrap();
        assert_eq!(body.to_request(), Ok(request));

        let answer = JoinAnswer {
            server: ServerId(9),
            address: ServerAddress("quic://127.0.0.1:5/sha256:00".to_owned()),
            ticket: Ticket(vec![0, 1, 254, 255]),
        };
        let reply = JoinReply::from_answer(&answer);
        assert_eq!(reply.ticket, "0001feff");
        assert_eq!(reply.to_answer(), Ok(answer));
    }

    #[test]
    fn a_name_that_is_too_long_or_empty_is_refused() {
        let mut body = JoinBody {
            game: 0,
            place: 0,
            user: UserBody {
                id: 1,
                name: String::new(),
                display_name: "x".to_owned(),
            },
        };
        assert!(body.to_request().is_err());
        body.user.name = "x".repeat(LONGEST_NAME + 1);
        assert!(body.to_request().is_err());
        body.user.name = "a\nb".to_owned();
        assert!(body.to_request().is_err());
    }

    #[test]
    fn join_errors_keep_their_meaning_across() {
        for error in [
            JoinError::UnknownPlace,
            JoinError::NoLauncher,
            JoinError::Launch(LaunchError::Failed("no".to_owned())),
        ] {
            let (_, reply) = ErrorReply::from_join_error(&error);
            let back = reply.to_join_error();
            match (&error, &back) {
                (JoinError::Launch(_), JoinError::Launch(LaunchError::Failed(why))) => {
                    assert!(why.contains("no"), "{why}");
                }
                _ => assert_eq!(back, error),
            }
        }
    }
}
