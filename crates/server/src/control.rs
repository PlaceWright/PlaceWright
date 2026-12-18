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
//!
//! The launcher writes `stop` on the child's standard input to ask it to stop, and
//! the child stops too when its input ends, so a launcher that dies takes its
//! servers with it. The pipes are the two processes' own, so nothing else can speak
//! on them.

use placewright_roles::{GameId, ServerId, ServerNotice, UserId};

/// The words of each line.
pub const ADDRESS: &str = "address";
pub const TAKEN: &str = "taken";
pub const LEFT: &str = "left";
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
        #[allow(unreachable_patterns)]
        _ => None,
    }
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
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
