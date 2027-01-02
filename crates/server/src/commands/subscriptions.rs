//! The `subscriptions` command: cancels every subscription of a game, for a developer who
//! closes it or takes its payment provider out of it. It reads the data store and the payment
//! settings that the game's servers do, and may be used beside them. The design is in
//! `.claude/docs/design/subscriptions.md`.

use placewright_native::worker::ask_and_wait;
use placewright_payments::{Chargeable, Internet, Left, Renewals};
use placewright_ticket::unix_ms;

use crate::commands::{flags, run};

/// What changes anything only when it is given.
const YES: &str = "--yes";

/// How many are gone through between two lines that say so.
const SAY_EACH: usize = 50;

/// What the command was asked for.
pub struct Asked {
    /// Where the game's data and payments are, as `run` is told.
    of_the_game: Vec<String>,
    config: Option<String>,
    is_sure: bool,
}

pub fn parse(args: &[String]) -> Result<Asked, String> {
    let (act, rest) = args
        .split_first()
        .ok_or("`subscriptions` needs `cancel-all`")?;
    if act != "cancel-all" {
        return Err(format!("`subscriptions` does not know `{act}`"));
    }
    let mut asked = Asked {
        of_the_game: Vec::new(),
        config: None,
        is_sure: false,
    };
    let mut place = None;
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        let what = match arg.as_str() {
            YES => {
                asked.is_sure = true;
                continue;
            }
            "--config" => "a file",
            "--payments" => "a file",
            "--save" => "a folder",
            "--data-url" => "a URL",
            "--game-id" => "a number",
            other => {
                flags::place(&mut place, other)?;
                continue;
            }
        };
        let value = flags::value(&mut rest, arg, what)?;
        if arg == "--config" {
            asked.config = Some(value.clone());
        }
        asked.of_the_game.extend([arg.clone(), value]);
    }
    asked.of_the_game.extend(place);
    Ok(asked)
}

pub fn run(asked: &Asked) -> Result<(), String> {
    let game = run::sold(asked.config.as_deref(), &asked.of_the_game)?;
    let mut store = (game.data)()?;
    let mut ask = |request| ask_and_wait(&mut *store, request);
    let tellers = game.till.renewers(|_| Box::<Internet>::default());
    let mut renewals = Renewals::new(game.id, tellers);
    let stopped = |error: placewright_roles::DataError| {
        format!("{error}. What is not cancelled yet is when you give this command again")
    };
    let count = renewals.chargeable(&mut ask, &unix_ms).map_err(stopped)?;
    eprintln!("In {}, {}.", game.kept_in, counted(count));
    if count.unreadable > 0 {
        eprintln!(
            "{} more cannot be read, by this version of the program at least.",
            count.unreadable
        );
    }
    if !asked.is_sure {
        if count.subscriptions > 0 {
            eprintln!("{BEFORE}");
        }
        return Ok(());
    }
    let done = renewals
        .cancel_all(&mut ask, &unix_ms, &mut |done, of| {
            if done % SAY_EACH == 0 && done < of {
                eprintln!("{done} of {of} gone through");
            }
        })
        .map_err(stopped)?;
    eprintln!(
        "Cancelled: {}. Not cancelled yet: {}.",
        done.cancelled,
        done.left.len()
    );
    if done.cancelled > 0 {
        eprintln!("Their players keep what they paid for to the end of the month.");
    }
    if done.left.is_empty() {
        eprintln!("{AFTER}");
        return Ok(());
    }
    for left in &done.left {
        eprintln!("  {}", told(left));
    }
    Err(format!(
        "{} subscriptions may still be charged for. Give this command again later, or cancel \
         them with the payment provider. Servers of the game that run with its payment settings \
         go on trying too",
        done.left.len()
    ))
}

const BEFORE: &str = "\
Nothing is changed. To cancel them all, give the same command with --yes.
  Each player keeps what they paid for to the end of the month, and nothing is refunded.
  It cannot be undone: a player would have to subscribe again.
  Stop selling subscriptions first, or players go on beginning new ones: take their prices out \
of the game's project, build it and start the new servers, with the payment settings still in \
server.toml.";

const AFTER: &str = "\
None is left that may be charged for. If the game still sells subscriptions, players may begin \
new ones: give this command again once it does not.";

fn counted(count: Chargeable) -> String {
    let some = |count: usize, one: &str| match count {
        1 => format!("1 {one}"),
        count => format!("{count} {one}s"),
    };
    format!(
        "{} of {} may still be charged for",
        some(count.subscriptions, "subscription"),
        some(count.players, "player")
    )
}

fn told(left: &Left) -> String {
    let name = left.name.as_deref().unwrap_or("?");
    let begun = left.begun.as_deref().unwrap_or("no name there");
    format!(
        "{name} (subscription {}) of user {}, at the provider {begun}: {}",
        left.item, left.user, left.why
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Asked, String> {
        let args: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
        parse(&args)
    }

    #[test]
    fn nothing_is_sure_without_the_flag() {
        let asked = read("cancel-all game.rbxlx --save there --payments pay.toml").unwrap();
        assert!(!asked.is_sure);
        let given = ["--save", "there", "--payments", "pay.toml", "game.rbxlx"];
        assert_eq!(asked.of_the_game, given);
        let asked = read("cancel-all --yes --config server.toml").unwrap();
        assert!(asked.is_sure);
        assert_eq!(asked.config.as_deref(), Some("server.toml"));
        for wrong in ["", "cancel", "cancel-all --listen 1", "cancel-all --save"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn what_is_counted_is_said_in_words() {
        let mut count = Chargeable {
            subscriptions: 1,
            players: 1,
            unreadable: 0,
        };
        let one = "1 subscription of 1 player may still be charged for";
        assert_eq!(counted(count), one);
        count.subscriptions = 12;
        let many = "12 subscriptions of 1 player may still be charged for";
        assert_eq!(counted(count), many);
    }
}
