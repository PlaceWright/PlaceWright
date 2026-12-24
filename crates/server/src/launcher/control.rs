//! What a launcher and a game server it started say to each other, over the child's
//! standard input and output, a line each.
//!
//! The child writes, on standard output and nothing else there:
//!
//! - `address <address>` when it listens: where clients reach it. It says it again
//!   whenever that changes, as a QUIC server's does with each new certificate.
//! - `taken <address>` in its place, when another program holds the address it was
//!   told to listen on; it then exits, and its launcher may try another port.
//! - `left <game> <server> <user>` when a user's connection has closed, the
//!   coordinator's [`ServerNotice::Left`].
//! - `asked <game> <server> <number> <question>` when it asks something of the
//!   coordinator, such as to teleport players: [`ServerNotice::Asked`], the question as
//!   [`ask_word`] writes it.
//!
//! The launcher writes, on the child's standard input, `answer <number> <answer>` with
//! what the coordinator answers the question of that number, as [`reply_word`] writes
//! it, and `stop` to ask it to stop;
//! the child stops too when its input ends, so a launcher that dies takes its
//! servers with it. The pipes are the two processes' own, so nothing else can speak
//! on them.

use placewright_login::servers::{ask_word, read_ask, read_reply, reply_word};
use placewright_roles::{GameId, ServerId, ServerNotice, ServerReply, UserId};

/// The words of each line.
pub const ADDRESS: &str = "address";
pub const TAKEN: &str = "taken";
pub const LEFT: &str = "left";
pub const ASKED: &str = "asked";
pub const ANSWER: &str = "answer";
pub const STOP: &str = "stop";

/// A line a launched server writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Address(String),
    /// Another program holds the address it was told to listen on.
    Taken(String),
    Notice(ServerNotice),
}

/// The line that tells a notice, or `None` for one this protocol does not carry.
pub fn notice_line(notice: &ServerNotice) -> Option<String> {
    match notice {
        ServerNotice::Left { game, server, user } => Some(format!("{LEFT} {game} {server} {user}")),
        ServerNotice::Asked {
            game,
            server,
            number,
            ask,
        } => Some(format!(
            "{ASKED} {game} {server} {number} {}",
            ask_word(ask)
        )),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

/// The line that hands a server the coordinator's answer.
pub fn answer_line(number: u64, reply: &ServerReply) -> String {
    format!("{ANSWER} {number} {}", reply_word(reply))
}

/// Reads [`answer_line`], as the server does.
pub fn parse_answer(line: &str) -> Option<(u64, ServerReply)> {
    let mut words = line.trim_end().strip_prefix(ANSWER)?.split(' ').skip(1);
    let number = words.next()?.parse().ok()?;
    let reply = read_reply(words.next()?)?;
    words.next().is_none().then_some((number, reply))
}

/// Reads a line a launched server wrote.
pub fn parse(line: &str) -> Option<Said> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (word, rest) = line.split_once(' ')?;
    match word {
        ADDRESS if !rest.is_empty() && !rest.contains(' ') => Some(Said::Address(rest.to_owned())),
        TAKEN if !rest.is_empty() && !rest.contains(' ') => Some(Said::Taken(rest.to_owned())),
        LEFT => {
            let mut parts = rest.split(' ');
            let game = parts.next()?.parse().ok()?;
            let server = parts.next()?.parse().ok()?;
            let user = parts.next()?.parse().ok()?;
            if parts.next().is_some() {
                return None;
            }
            Some(Said::Notice(ServerNotice::Left {
                game: GameId(game),
                server: ServerId(server),
                user: UserId(user),
            }))
        }
        ASKED => {
            let mut parts = rest.split(' ');
            let game = parts.next()?.parse().ok()?;
            let server = parts.next()?.parse().ok()?;
            let number = parts.next()?.parse().ok()?;
            let ask = read_ask(parts.next()?)?;
            if parts.next().is_some() {
                return None;
            }
            Some(Said::Notice(ServerNotice::Asked {
                game: GameId(game),
                server: ServerId(server),
                number,
                ask,
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_roles::{PlaceId, ServerAsk};

    #[test]
    fn lines_read_back() {
        let notice = ServerNotice::Left {
            game: GameId(1),
            server: ServerId(2),
            user: UserId(-3),
        };
        let line = notice_line(&notice).unwrap();
        assert_eq!(line, "left 1 2 -3");
        assert_eq!(parse(&format!("{line}\r\n")), Some(Said::Notice(notice)));
        assert_eq!(
            parse("address quic://127.0.0.1:5/sha256:ab"),
            Some(Said::Address("quic://127.0.0.1:5/sha256:ab".to_owned()))
        );
        assert_eq!(parse("left 1 2"), None);
        assert_eq!(parse("left 1 2 3 4"), None);
        assert_eq!(parse("address "), None);
        assert_eq!(
            parse("taken 127.0.0.1:5"),
            Some(Said::Taken("127.0.0.1:5".to_owned()))
        );
        assert_eq!(parse("taken "), None);
        assert_eq!(parse("hello world"), None);
    }

    #[test]
    fn a_question_and_its_answer_read_back() {
        let notice = ServerNotice::Asked {
            game: GameId(1),
            server: ServerId(2),
            number: 3,
            ask: ServerAsk::Find { user: UserId(4) },
        };
        let line = notice_line(&notice).unwrap();
        assert!(line.starts_with("asked 1 2 3 "), "{line}");
        assert_eq!(parse(&line), Some(Said::Notice(notice)));
        assert_eq!(parse("asked 1 2 3 zz"), None);

        let reply = ServerReply::Found {
            place: PlaceId(5),
            job: "a job".to_owned(),
        };
        let line = answer_line(3, &reply);
        assert_eq!(parse_answer(&format!("{line}\r\n")), Some((3, reply)));
        assert_eq!(parse_answer("answer 3"), None);
        assert_eq!(parse_answer("stop"), None);
    }
}
