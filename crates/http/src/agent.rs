//! The agents' side of the API: how an agent on a host machine joins a coordinator,
//! proves it may with the agents' secret, hears what to start and stop, and tells
//! what its game servers do.
//!
//! The secret never crosses the network. The coordinator hands out a challenge, and
//! the agent answers with an HMAC-SHA256 of it keyed by the secret; the coordinator
//! checks it and gives the agent a token for the rest of its stay. Everything goes
//! over the coordinator's HTTPS, which the agent trusts as a client does.
//!
//! The bodies are JSON. A field one side does not know is ignored.

use std::fmt;
use std::path::Path;

use placewright_native::files::{keep_secret, make_folder};
use placewright_roles::{Exit, MachineLoad, ServerReport};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::HttpsClient;

pub use placewright_roles::hex::{decode as from_hex, encode as hex};

/// `POST`, no body: a challenge to prove the secret with. Answers a [`Challenge`].
pub const CHALLENGE: &str = "/v1/agent/challenge";
/// `POST` an [`AgentJoin`]: answers 200 and an [`AgentJoined`], or a refusal in
/// words: 403 for a proof that is not the secret's, 409 for another build. 410 for a
/// challenge not given, already used or expired, and 503 from a coordinator that is
/// stopping, as [`CHALLENGE`] has too: the agent asks for another challenge in a moment.
pub const JOIN: &str = "/v1/agent/join";
/// `POST` an [`OrdersAsk`]: answers the [`Orders`] not yet taken, waiting up to
/// [`ORDERS_HOLD_MS`] for one when there is none. 410 for an agent the coordinator
/// no longer knows.
pub const ORDERS: &str = "/v1/agent/orders";
/// `POST` a [`News`]: answers 204, or 410 for an agent the coordinator no longer
/// knows.
pub const NEWS: &str = "/v1/agent/news";

/// How long the coordinator holds an ask for orders when it has none. An agent asks
/// again at once, so this is also how often it is heard from when nothing happens.
pub const ORDERS_HOLD_MS: u64 = 2_000;
/// An agent not heard from for this long is taken to be gone: the coordinator
/// forgets it and its servers, and an agent that cannot reach its coordinator for
/// as long stops its servers.
pub const TIME_LIMIT_MS: u64 = 10_000;

/// The file the coordinator keeps the agents' secret in, in its save folder.
pub const SECRET_FILE: &str = "agent-secret";
/// The bytes of a secret, and of a challenge.
const SECRET_LEN: usize = 32;
const CHALLENGE_LEN: usize = 32;
/// What a proof signs besides the challenge, so it is good for nothing else.
const PROOF_CONTEXT: &[u8] = b"placewright agent join\n";

/// The secret a coordinator and its agents share: 32 random bytes, kept as hex in a
/// file. It is never written to a log; its `Debug` shows nothing of it.
pub struct AgentSecret(hmac::Key);

impl fmt::Debug for AgentSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AgentSecret(..)")
    }
}

impl AgentSecret {
    fn from_bytes(bytes: &[u8]) -> AgentSecret {
        AgentSecret(hmac::Key::new(hmac::HMAC_SHA256, bytes))
    }

    /// Reads the secret in `path`: 64 hex digits.
    pub fn read(path: &Path) -> Result<AgentSecret, String> {
        let shown = path.display();
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read the agents' secret `{shown}`: {error}"))?;
        let bytes = from_hex(text.trim())
            .filter(|bytes| bytes.len() == SECRET_LEN)
            .ok_or_else(|| format!("`{shown}` does not hold an agents' secret: 64 hex digits"))?;
        Ok(AgentSecret::from_bytes(&bytes))
    }

    /// Reads the secret in `path`, or makes one and keeps it there if there is none.
    /// Returns it and whether it was made now.
    pub fn load_or_make(path: &Path) -> Result<(AgentSecret, bool), String> {
        if path.exists() {
            return Ok((AgentSecret::read(path)?, false));
        }
        let bytes = random_bytes(SECRET_LEN)?;
        if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
            make_folder(folder)?;
        }
        let kept = keep_secret(path, format!("{}\n", hex(&bytes)).as_bytes())
            .map_err(|error| format!("cannot write `{}`: {error}", path.display()))?;
        if !kept {
            return Ok((AgentSecret::read(path)?, false));
        }
        Ok((AgentSecret::from_bytes(&bytes), true))
    }

    /// The proof of the secret for a challenge.
    pub fn prove(&self, challenge: &[u8]) -> Vec<u8> {
        let mut context = hmac::Context::with_key(&self.0);
        context.update(PROOF_CONTEXT);
        context.update(challenge);
        context.sign().as_ref().to_vec()
    }

    /// Whether `proof` is this secret's for the challenge, compared in constant time.
    pub fn proves(&self, challenge: &[u8], proof: &[u8]) -> bool {
        let mut message = PROOF_CONTEXT.to_vec();
        message.extend_from_slice(challenge);
        hmac::verify(&self.0, &message, proof).is_ok()
    }
}

/// Random bytes from the system, for challenges and tokens.
pub fn random_bytes(count: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0; count];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "cannot draw random bytes from the system".to_owned())?;
    Ok(bytes)
}

/// A new challenge.
pub fn new_challenge() -> Result<Vec<u8>, String> {
    random_bytes(CHALLENGE_LEN)
}

/// The answer to [`CHALLENGE`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Challenge {
    /// Hex.
    pub challenge: String,
}

/// An agent's join: its build, its proof and what it can host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentJoin {
    pub build: String,
    /// The challenge it was given, as hex.
    pub challenge: String,
    /// [`AgentSecret::prove`] of the challenge, as hex.
    pub proof: String,
    /// The most game servers it runs at once.
    pub max_servers: usize,
    /// The UDP ports its game servers listen on, `<first>-<last>`, if it was given
    /// a range.
    pub ports: Option<String>,
    /// The host players reach its game servers by, if it was given one.
    pub host: Option<String>,
}

/// The answer to an [`AgentJoin`]: the token the agent sends from then on, and the
/// number the coordinator knows it by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentJoined {
    pub agent: u64,
    pub token: String,
}

/// An agent's ask for orders, with the last order it has taken, so that orders it
/// took are not sent again and orders whose answer was lost are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrdersAsk {
    pub token: String,
    pub taken_through: u64,
}

/// The orders not yet taken.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    pub orders: Vec<Order>,
}

/// One order, numbered from 1 in the order given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub number: u64,
    pub order: Do,
}

/// What an agent is told to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Do {
    /// Start a game server; `ticket_key` is the coordinator's public key for tickets,
    /// as hex.
    Start {
        game: u64,
        place: u64,
        server: u64,
        ticket_key: String,
        /// The most players it takes.
        max_players: usize,
        /// Its `JobId`, and its `PrivateServerId` if it is reserved.
        job: String,
        private_server: Option<String>,
    },
    /// Hand a game server the coordinator's answer to its question `number`, as
    /// `placewright_login::servers::reply_word` writes it.
    Tell {
        game: u64,
        server: u64,
        number: u64,
        reply: String,
    },
    /// Have a game server do something for whoever hosts the game, as
    /// `placewright_login::servers::order_word` writes it. An [`Event::Done`] with the
    /// same number answers.
    Order {
        game: u64,
        server: u64,
        number: u64,
        order: String,
    },
    Stop {
        game: u64,
        server: u64,
    },
    /// Erase a user who was deleted from the data store this machine keeps. It may be told
    /// again of one that is erased.
    Erase {
        game: u64,
        user: i64,
    },
}

/// What an agent tells: every game server it runs now, and what has happened since
/// it last told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct News {
    pub token: String,
    pub servers: Vec<AgentServer>,
    pub events: Vec<Event>,
    /// How busy its machine is, once it has looked.
    pub machine: Option<AgentMachine>,
    /// What it and its game servers wrote since. The rest waits for the next news.
    pub log: Vec<LogLine>,
}

/// A line of what an agent or a game server of its wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// The game server that wrote it; none for the agent.
    pub server: Option<u64>,
    /// How long ago it was written: two machines' clocks may differ.
    pub age_ms: u64,
    /// `error`, `warning` or `info`.
    pub level: String,
    /// The script that wrote it, whose name is empty where that is not known.
    pub script: Option<String>,
    pub text: String,
}

/// How busy an agent's machine is: a [`MachineLoad`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentMachine {
    /// From 0 to 1.
    pub processor: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub received_per_second: u64,
    pub sent_per_second: u64,
    pub disk_used: u64,
    pub disk_total: u64,
}

impl From<MachineLoad> for AgentMachine {
    fn from(load: MachineLoad) -> AgentMachine {
        AgentMachine {
            processor: load.processor,
            memory_used: load.memory_used,
            memory_total: load.memory_total,
            received_per_second: load.received_per_second,
            sent_per_second: load.sent_per_second,
            disk_used: load.disk_used,
            disk_total: load.disk_total,
        }
    }
}

impl From<AgentMachine> for MachineLoad {
    fn from(load: AgentMachine) -> MachineLoad {
        MachineLoad {
            processor: load.processor,
            memory_used: load.memory_used,
            memory_total: load.memory_total,
            received_per_second: load.received_per_second,
            sent_per_second: load.sent_per_second,
            disk_used: load.disk_used,
            disk_total: load.disk_total,
        }
    }
}

/// One game server an agent runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentServer {
    pub game: u64,
    pub place: u64,
    pub server: u64,
    /// Where clients reach it now.
    pub address: String,
    /// Asked to stop, and not yet seen to have exited.
    pub stopping: bool,
}

/// Something that has happened on an agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A server it was told to start listens at `address`.
    Started { server: u64, address: String },
    /// A server it was told to start did not start: `full` when it had no room.
    NotStarted {
        server: u64,
        full: bool,
        why: String,
    },
    /// A user has been let into a game server.
    Joined { game: u64, server: u64, user: i64 },
    /// A user's connection to a game server has closed.
    Left { game: u64, server: u64, user: i64 },
    /// A game server asks something of the coordinator, as
    /// `placewright_login::servers::ask_word` writes it; a [`Do::Tell`] with the same
    /// number answers.
    Asked {
        game: u64,
        server: u64,
        number: u64,
        ask: String,
    },
    /// A game server's answer to the [`Do::Order`] of that number, as
    /// `placewright_login::servers::done_word` writes it.
    Done {
        game: u64,
        server: u64,
        number: u64,
        done: String,
    },
    /// How a game server is doing, as `placewright_login::servers::load_word` writes it.
    Report {
        game: u64,
        server: u64,
        report: String,
    },
    /// A game server has exited: `stopped`, `finished` or `failed`, with `why`.
    Exited {
        game: u64,
        server: u64,
        exit: String,
        why: Option<String>,
    },
}

impl Event {
    /// The event that tells of a game server's exit.
    pub fn exited(report: ServerReport) -> Event {
        let (exit, why) = match report.exit {
            Exit::Stopped => ("stopped", None),
            Exit::Finished => ("finished", None),
            Exit::Failed(why) => ("failed", Some(why)),
            _ => ("failed", None),
        };
        Event::Exited {
            game: report.game.0,
            server: report.server.0,
            exit: exit.to_owned(),
            why,
        }
    }
}

/// The exit that an [`Event::Exited`] tells of. A word this build does not know is a
/// failure.
pub fn exit_told(exit: String, why: Option<String>) -> Exit {
    match exit.as_str() {
        "stopped" => Exit::Stopped,
        "finished" => Exit::Finished,
        _ => Exit::Failed(why.unwrap_or(exit)),
    }
}

/// Why an agent's request came to nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentError {
    /// The coordinator refused, in words: a wrong secret or another build. Asking
    /// again will not help.
    Refused(String),
    /// The coordinator no longer knows this agent, or the challenge it answered: it must
    /// join again.
    Forgotten,
    /// The coordinator could not be reached, or answered oddly: try again.
    Unreachable(String),
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AgentError::Refused(why) => write!(f, "the coordinator refused this agent: {why}"),
            AgentError::Forgotten => f.write_str("the coordinator no longer knows this agent"),
            AgentError::Unreachable(why) => write!(f, "cannot reach the coordinator: {why}"),
        }
    }
}

/// What an agent sends to its coordinator, through the client it is given.
#[derive(Clone)]
pub struct AgentClient {
    client: HttpsClient,
}

impl AgentClient {
    pub fn new(client: HttpsClient) -> AgentClient {
        AgentClient { client }
    }

    pub fn url(&self) -> String {
        self.client.url().to_string()
    }

    fn post(&self, path: &str, body: &[u8]) -> Result<Vec<u8>, AgentError> {
        let (status, answer) = self
            .client
            .request("POST", path, Some(body))
            .map_err(AgentError::Unreachable)?;
        let words = || String::from_utf8_lossy(&answer).trim().to_owned();
        match status {
            200 | 204 => Ok(answer),
            403 | 409 => Err(AgentError::Refused(words())),
            410 => Err(AgentError::Forgotten),
            other => Err(AgentError::Unreachable(format!(
                "it answered with status {other}: {}",
                words()
            ))),
        }
    }

    /// Posts a body as JSON.
    fn post_json(&self, path: &str, body: &impl Serialize) -> Result<Vec<u8>, AgentError> {
        let body = serde_json::to_vec(body).map_err(|e| AgentError::Unreachable(e.to_string()))?;
        self.post(path, &body)
    }

    /// Asks for a challenge and joins with its proof.
    pub fn join(
        &self,
        secret: &AgentSecret,
        build: &str,
        max_servers: usize,
        ports: Option<String>,
        host: Option<String>,
    ) -> Result<AgentJoined, AgentError> {
        let odd = |error: serde_json::Error| {
            AgentError::Unreachable(format!("the coordinator's answer does not read: {error}"))
        };
        let answer = self.post(CHALLENGE, b"")?;
        let Challenge { challenge } = serde_json::from_slice(&answer).map_err(odd)?;
        let bytes = from_hex(&challenge)
            .ok_or_else(|| AgentError::Unreachable("the challenge is not hex".to_owned()))?;
        let join = AgentJoin {
            build: build.to_owned(),
            challenge,
            proof: hex(&secret.prove(&bytes)),
            max_servers,
            ports,
            host,
        };
        let answer = self.post_json(JOIN, &join)?;
        serde_json::from_slice(&answer).map_err(odd)
    }

    /// Asks for the orders not yet taken; the coordinator holds the ask a moment
    /// when it has none.
    pub fn orders(&self, token: &str, taken_through: u64) -> Result<Vec<Order>, AgentError> {
        let ask = OrdersAsk {
            token: token.to_owned(),
            taken_through,
        };
        let answer = self.post_json(ORDERS, &ask)?;
        let orders: Orders = serde_json::from_slice(&answer).map_err(|error| {
            AgentError::Unreachable(format!("the coordinator's orders do not read: {error}"))
        })?;
        Ok(orders.orders)
    }

    /// Tells the coordinator its news.
    pub fn tell(&self, news: &News) -> Result<(), AgentError> {
        self.post_json(NEWS, news).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use placewright_roles::{GameId, ServerId};

    use super::*;

    #[test]
    fn an_exit_is_told_and_read_back() {
        for exit in [
            Exit::Stopped,
            Exit::Finished,
            Exit::Failed("no room".to_owned()),
        ] {
            let told = Event::exited(ServerReport {
                game: GameId(1),
                server: ServerId(2),
                exit: exit.clone(),
            });
            let Event::Exited {
                game: 1,
                server: 2,
                exit: word,
                why,
            } = told
            else {
                panic!("{told:?}");
            };
            assert_eq!(exit_told(word, why), exit);
        }
        let unknown = exit_told("melted".to_owned(), None);
        assert_eq!(unknown, Exit::Failed("melted".to_owned()));
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "placewright-agent-secret-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_secret_is_made_once_and_kept() {
        let dir = folder("kept");
        let path = dir.join(SECRET_FILE);
        let (made, new) = AgentSecret::load_or_make(&path).unwrap();
        assert!(new);
        let (kept, new) = AgentSecret::load_or_make(&path).unwrap();
        assert!(!new);
        let challenge = new_challenge().unwrap();
        assert!(kept.proves(&challenge, &made.prove(&challenge)));
        assert_eq!(format!("{made:?}"), "AgentSecret(..)");
        std::fs::write(&path, "not hex").unwrap();
        assert!(AgentSecret::read(&path)
            .unwrap_err()
            .contains("64 hex digits"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_proof_holds_for_its_own_challenge_and_secret_alone() {
        let ours = AgentSecret::from_bytes(&[1; SECRET_LEN]);
        let theirs = AgentSecret::from_bytes(&[2; SECRET_LEN]);
        let challenge = [7; CHALLENGE_LEN];
        let proof = ours.prove(&challenge);
        assert_eq!(proof.len(), 32);
        assert!(ours.proves(&challenge, &proof));
        assert!(!ours.proves(&[8; CHALLENGE_LEN], &proof));
        assert!(!ours.proves(&challenge, &theirs.prove(&challenge)));
        assert!(!ours.proves(&challenge, &proof[..31]));
    }

    #[test]
    fn orders_and_news_cross_as_json() {
        let orders = Orders {
            orders: vec![Order {
                number: 1,
                order: Do::Stop { game: 0, server: 2 },
            }],
        };
        let text = serde_json::to_string(&orders).unwrap();
        assert_eq!(
            text,
            r#"{"orders":[{"number":1,"order":{"stop":{"game":0,"server":2}}}]}"#
        );
        let event = Event::Started {
            server: 3,
            address: "quic://x".to_owned(),
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"started":{"server":3,"address":"quic://x"}}"#
        );
        assert_eq!(from_hex(&hex(&[0, 255, 16])), Some(vec![0, 255, 16]));
        assert_eq!(from_hex("abc"), None);
    }
}
