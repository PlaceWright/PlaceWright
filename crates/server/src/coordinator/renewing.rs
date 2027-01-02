//! Looks after the subscriptions of a game on a thread of its own, for as long as its game
//! servers run on this machine, whether the players who pay for them are here or not.
//!
//! Every machine that runs game servers does it: whoever is first has a record, and the
//! others leave it alone. A game played alone whose players log in does it too, for those whose
//! account was deleted. The design is in `.claude/docs/design/subscriptions.md`.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use placewright_native::worker::ask_and_wait;
use placewright_payments::{Renewals, Tellers};
use placewright_roles::{DataStore, GameId};
use placewright_ticket::unix_ms;

use super::erasing::Opens;

/// The thread, which ends after what it is on once this is dropped.
pub struct Renewing(#[expect(dead_code, reason = "dropping it ends the thread")] mpsc::Sender<()>);

/// Starts the thread; nothing where `open` gives nobody to ask, as where none of the providers
/// sells subscriptions. It is looked each `every` what is due, and the provider is asked only
/// about that.
pub fn start(
    open: impl Fn() -> Tellers + Send + 'static,
    every: Duration,
    game: GameId,
    data: Opens<dyn DataStore>,
) -> Result<Option<Renewing>, String> {
    if open().is_empty() {
        return Ok(None);
    }
    let (ends, ended) = mpsc::channel();
    std::thread::Builder::new()
        .name("placewright-renewing".to_owned())
        .spawn(move || {
            let mut renewals = Renewals::new(game, open());
            let mut store = None;
            let mut warned = false;
            while ended.recv_timeout(every) == Err(RecvTimeoutError::Timeout) {
                match turn(&mut renewals, &data, &mut store) {
                    Ok(lines) => {
                        for line in lines {
                            eprintln!("{line}");
                        }
                        warned = false;
                    }
                    Err(why) => {
                        store = None;
                        if !std::mem::replace(&mut warned, true) {
                            eprintln!(
                                "warning: the subscriptions cannot be looked after now, and are \
                                 again later: {why}"
                            );
                        }
                    }
                }
            }
        })
        .map_err(|error| format!("cannot start the thread for subscriptions: {error}"))?;
    Ok(Some(Renewing(ends)))
}

fn turn(
    renewals: &mut Renewals,
    opens: &Opens<dyn DataStore>,
    store: &mut Option<Box<dyn DataStore>>,
) -> Result<Vec<String>, String> {
    let store = match store {
        Some(store) => store,
        none => none.insert(opens()?),
    };
    let mut ask = |request| ask_and_wait(&mut **store, request);
    let lines = renewals.turn(&mut ask, &unix_ms);
    lines.map_err(|error| error.to_string())
}
