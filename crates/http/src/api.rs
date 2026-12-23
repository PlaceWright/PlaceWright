//! The coordinator's HTTP API: its paths and what each carries.
//!
//! Every path starts with the version, `/v1`.

use serde::{Deserialize, Serialize};

use placewright_roles::ServerRecord;

/// `POST`: a client's request to its coordinator, as the bytes of a
/// `placewright_login::wire` frame (`application/octet-stream`); the answer is the
/// bytes of the coordinator's frame, with status 200, a refusal among them.
pub const JOIN: &str = placewright_login::wire::JOIN_PATH;
/// `GET`: whether the coordinator is up, and the servers it runs. Answers 200 with a
/// [`Health`] as JSON.
pub const HEALTH: &str = "/v1/health";

/// The most bytes of a request's body.
pub const MOST_BODY: usize = 64 * 1024;

/// The answer to a [`HEALTH`]. A field one side does not know is ignored.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_crosses_as_json() {
        let health = Health {
            servers: vec![HealthServer {
                game: 0,
                place: 0,
                server: 1,
                players: 2,
                max_players: 50,
                closing: false,
            }],
        };
        let text = serde_json::to_string(&health).unwrap();
        assert_eq!(
            text,
            r#"{"servers":[{"game":0,"place":0,"server":1,"players":2,"max_players":50,"closing":false}]}"#
        );
        let extended = text.replace(r#""closing":false"#, r#""closing":false,"later":1"#);
        assert_eq!(serde_json::from_str::<Health>(&extended).unwrap(), health);
    }
}
