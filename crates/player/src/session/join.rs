//! A join, one step at a time: the coordinator is asked, its answer awaited, the game
//! server it names connected to, and the player let in. Nothing here waits: each frame
//! polls it once, so the window stays responsive while it goes on, and dropping it
//! at any step drops its connection, which cancels it.

use placewright_client::limits;
use placewright_client::{Client, Departure};
use placewright_roles::{CoordinatorLink, GameId, PlaceId, ServerAddress, ServerId, UserId};
use placewright_transport::{Connection, Connector};
use placewright_view::join::{AnswerWait, Step};

/// A join that is done: the client, let in, and whose seat it holds.
pub struct Joined {
    pub client: Client,
    pub server: ServerId,
    pub user: UserId,
}

/// What a poll of a join found.
pub enum Progress {
    /// Still going, on this step.
    Going(Step),
    Joined(Box<Joined>),
    /// It failed, for this reason in words for the player.
    Failed(String),
}

enum State {
    /// The coordinator was asked, and its answer is waited for.
    Asked(AnswerWait),
    /// A teleport named the game server to connect to.
    Told {
        departure: Box<Departure>,
        user: UserId,
    },
    /// The game server is connected to, and the join sent.
    Connected {
        client: Box<Client>,
        server: ServerId,
        user: UserId,
    },
    /// Done, or failed.
    Over,
}

pub struct Join {
    state: State,
}

impl Join {
    /// Asks `coordinator` to join `place` of `game`, at `now` seconds on the caller's
    /// clock.
    pub fn start(
        coordinator: &mut dyn CoordinatorLink,
        game: GameId,
        place: PlaceId,
        now: f64,
    ) -> Join {
        coordinator.ask_join(game, place);
        Join {
            state: State::Asked(AnswerWait::from(now)),
        }
    }

    /// The join of a user who was teleported from another game server, which gave the
    /// coordinator's answer along.
    pub fn follow(departure: Departure, user: UserId) -> Join {
        Join {
            state: State::Told {
                departure: Box::new(departure),
                user,
            },
        }
    }

    /// Takes the join one step on if it can, at `now` seconds. `client` makes the
    /// client on a new connection to the game server.
    pub fn poll(
        &mut self,
        coordinator: &mut dyn CoordinatorLink,
        connector: &mut dyn Connector,
        client: &mut dyn FnMut(Box<dyn Connection>) -> Result<Client, String>,
        now: f64,
    ) -> Progress {
        match self.step(coordinator, connector, client, now) {
            Ok(progress) => progress,
            Err(error) => {
                self.state = State::Over;
                Progress::Failed(error)
            }
        }
    }

    fn step(
        &mut self,
        coordinator: &mut dyn CoordinatorLink,
        connector: &mut dyn Connector,
        make: &mut dyn FnMut(Box<dyn Connection>) -> Result<Client, String>,
        now: f64,
    ) -> Result<Progress, String> {
        let mut connect = |address: &ServerAddress| {
            let connection = connector
                .connect(&address.0)
                .map_err(|error| limits::cannot_connect(&error.to_string()))?;
            make(connection)
        };
        match &mut self.state {
            State::Told { departure, .. } => {
                let mut client = connect(&departure.answer.address)?;
                let State::Told { departure, user } =
                    std::mem::replace(&mut self.state, State::Over)
                else {
                    unreachable!("the state was matched above")
                };
                let server = departure.answer.server;
                client.join_from(*departure)?;
                self.state = State::Connected {
                    client: Box::new(client),
                    server,
                    user,
                };
                Ok(Progress::Going(Step::Connecting))
            }
            State::Asked(wait) => {
                let Some(answer) = coordinator.poll_join() else {
                    return wait.look(now, None).map(Progress::Going);
                };
                let (answer, user) = answer.map_err(|error| reach_words(&error))?;
                let mut client = connect(&answer.address)?;
                client.join(&answer.ticket)?;
                self.state = State::Connected {
                    client: Box::new(client),
                    server: answer.server,
                    user: user.user,
                };
                Ok(Progress::Going(Step::Connecting))
            }
            State::Connected { client, .. } => {
                // The client holds the let-in limit and its words.
                client.receive()?;
                if client.local_player().is_none() {
                    return Ok(Progress::Going(if client.connected() {
                        Step::LoadingWorld
                    } else {
                        Step::Connecting
                    }));
                }
                match std::mem::replace(&mut self.state, State::Over) {
                    State::Connected {
                        client,
                        server,
                        user,
                    } => Ok(Progress::Joined(Box::new(Joined {
                        client: *client,
                        server,
                        user,
                    }))),
                    _ => unreachable!("the state was matched above"),
                }
            }
            State::Over => Err("the join is over".to_owned()),
        }
    }
}

/// The coordinator's words for a failed join, with a coordinator that could not be
/// reached at all given the words the browser gives it.
fn reach_words(error: &str) -> String {
    match error.strip_prefix("Cannot reach the game's server: ") {
        Some(why) => limits::cannot_reach(why),
        None => error.to_owned(),
    }
}

/// A fault as the window shows it: a heading, what the player can do, and the
/// technical detail, each in words. Made from the fault's words, which stay whole on
/// standard error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub heading: String,
    pub advice: String,
    pub detail: String,
}

/// A heading longer than this is not one: the words are shown under a plain heading.
const LONGEST_HEADING: usize = 60;

impl Fault {
    pub fn from_words(words: &str) -> Fault {
        let words = words.trim();
        // The detail is what the words end with in brackets, if they do.
        let (body, detail) = match trailing_brackets(words) {
            Some(open) => (
                words[..open].trim_end(),
                words[open + 1..words.len() - 1].trim(),
            ),
            None => (words, ""),
        };
        let lost = "Lost the connection to the game: ";
        if let Some(rest) = words.strip_prefix(lost) {
            let (why, advice) = rest.rsplit_once(". ").unwrap_or((rest, ""));
            return Fault {
                heading: "Lost the connection to the game".to_owned(),
                advice: advice.to_owned(),
                detail: why.to_owned(),
            };
        }
        if words.contains("different version") || words.contains("cannot talk to the server") {
            return Fault {
                heading: "A different version of the game".to_owned(),
                advice: words.to_owned(),
                detail: String::new(),
            };
        }
        // The first sentence is the heading, the rest what to do. One that says what
        // failed after a colon keeps that as the detail.
        let (first, advice) = match body.split_once(". ") {
            Some((first, rest)) => (first, rest.trim()),
            None => (body.trim_end_matches('.'), ""),
        };
        let (heading, said) = match first.split_once(": ") {
            Some((heading, said)) => (heading, said),
            None => (first, ""),
        };
        let detail = [said, detail]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(": ");
        if heading.chars().count() > LONGEST_HEADING {
            return Fault {
                heading: "Cannot join the game".to_owned(),
                advice: body.to_owned(),
                detail,
            };
        }
        let mut heading = heading.replacen("Cannot ", "Can't ", 1);
        if let Some(first) = heading.get(..1) {
            heading = first.to_uppercase() + &heading[1..];
        }
        Fault {
            heading,
            advice: advice.to_owned(),
            detail,
        }
    }
}

/// Where the bracket opens that the words end in, if they end in one.
fn trailing_brackets(words: &str) -> Option<usize> {
    if !words.ends_with(')') {
        return None;
    }
    let mut depth = 0;
    for (at, c) in words.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}
