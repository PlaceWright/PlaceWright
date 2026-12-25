//! The join the loading screen shows, step by step, with no window: its steps, its
//! faults in words, trying again, and cancelling it by dropping it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use placewright_client::limits;
use placewright_roles::{
    CoordinatorLink, JoinAnswer, Joined as Answer, ServerAddress, Ticket, UserRecord,
};
use placewright_transport::{Connection, ConnectionState, LoopbackNetwork};
use placewright_view::join::Step;

use super::join::files;
use super::quiet;
use crate::client::Client;
use crate::session::join::{Fault, Join, Progress};
use crate::session::roles::{self, Roles, ServerSetup};

/// A coordinator that gives the answers it is handed, one to each ask, when they
/// are due.
#[derive(Default)]
struct Scripted {
    asked: usize,
    answers: VecDeque<Answer>,
    /// Whether answers are held back.
    silent: bool,
}

impl CoordinatorLink for Scripted {
    fn ask_join(&mut self, _: placewright_roles::GameId, _: placewright_roles::PlaceId) {
        self.asked += 1;
    }

    fn poll_join(&mut self) -> Option<Answer> {
        if self.silent {
            return None;
        }
        self.answers.pop_front()
    }

    fn poll_left(
        &mut self,
        _: placewright_roles::GameId,
        _: placewright_roles::ServerId,
        _: placewright_roles::UserId,
    ) -> bool {
        true
    }
}

fn answer(address: &str) -> Answer {
    Ok((
        JoinAnswer {
            server: placewright_roles::ServerId(1),
            address: ServerAddress(address.to_owned()),
            ticket: Ticket(vec![1, 2, 3]),
        },
        UserRecord {
            user: placewright_roles::UserId(5),
            name: "Ada".to_owned(),
            display_name: "Ada".to_owned(),
        },
    ))
}

fn client(connection: Box<dyn Connection>) -> Result<Client, String> {
    Client::new(connection, quiet, || 0.0)
}

fn failed(progress: Progress) -> String {
    match progress {
        Progress::Failed(words) => words,
        Progress::Going(step) => panic!("still going, on {step:?}"),
        Progress::Joined(_) => panic!("joined"),
    }
}

fn step(progress: Progress) -> Step {
    match progress {
        Progress::Going(step) => step,
        Progress::Failed(words) => panic!("failed: {words}"),
        Progress::Joined(_) => panic!("joined"),
    }
}

#[test]
fn a_slow_answer_says_a_server_is_starting_and_no_answer_is_a_fault() {
    let network = LoopbackNetwork::new();
    let mut connector = network.connector();
    let mut coordinator = Scripted {
        silent: true,
        ..Default::default()
    };
    let mut join = Join::start(&mut coordinator, roles::GAME, roles::PLACE, 10.0);
    assert_eq!(coordinator.asked, 1);
    let mut poll = |join: &mut Join, coordinator: &mut Scripted, now: f64| {
        join.poll(coordinator, &mut connector, &mut client, now)
    };
    assert_eq!(step(poll(&mut join, &mut coordinator, 10.0)), Step::Joining);
    let slow = 10.0 + limits::SLOW_ANSWER.as_secs_f64() + 0.1;
    assert_eq!(
        step(poll(&mut join, &mut coordinator, slow)),
        Step::StartingServer
    );
    let late = 10.0 + limits::JOIN_ANSWER_LIMIT.as_secs_f64() + 0.1;
    assert_eq!(
        failed(poll(&mut join, &mut coordinator, late)),
        limits::NO_ANSWER
    );
}

#[test]
fn a_coordinator_that_cannot_be_reached_is_a_fault_in_the_browsers_words() {
    let network = LoopbackNetwork::new();
    let mut connector = network.connector();
    let why = "cannot connect to http://127.0.0.1:1: refused (os error 10061)";
    let mut coordinator = Scripted::default();
    coordinator
        .answers
        .push_back(Err(format!("Cannot reach the game's server: {why}")));
    let mut join = Join::start(&mut coordinator, roles::GAME, roles::PLACE, 0.0);
    let words = failed(join.poll(&mut coordinator, &mut connector, &mut client, 0.1));
    assert_eq!(words, limits::cannot_reach(why));
    // Polled again, a failed join stays failed.
    assert!(matches!(
        join.poll(&mut coordinator, &mut connector, &mut client, 0.2),
        Progress::Failed(_)
    ));
}

#[test]
fn a_server_that_cannot_be_reached_is_a_fault_and_trying_again_starts_over() {
    let network = LoopbackNetwork::new();
    let mut connector = network.connector();
    let mut coordinator = Scripted::default();
    coordinator.answers.push_back(answer("nobody"));
    let mut join = Join::start(&mut coordinator, roles::GAME, roles::PLACE, 0.0);
    let words = failed(join.poll(&mut coordinator, &mut connector, &mut client, 0.0));
    assert!(
        words.starts_with("Cannot connect to the game server."),
        "{words}"
    );

    // Trying again asks the coordinator again, from the first step.
    let mut listener = network.listen("game").unwrap();
    coordinator.answers.push_back(answer("game"));
    let mut join = Join::start(&mut coordinator, roles::GAME, roles::PLACE, 1.0);
    assert_eq!(coordinator.asked, 2);
    assert_eq!(
        step(join.poll(&mut coordinator, &mut connector, &mut client, 1.0)),
        Step::Connecting
    );
    let server_end = listener.accept_loopback().expect("the client connected");
    assert_eq!(
        step(join.poll(&mut coordinator, &mut connector, &mut client, 1.1)),
        Step::LoadingWorld
    );

    // Cancelling the join, as closing the window does, closes its connection.
    drop(join);
    assert!(matches!(server_end.state(), ConnectionState::Closed(_)));
}

/// The whole of a join, through the roles of a place file played here: the steps,
/// then the player let in.
#[test]
fn a_join_goes_through_its_steps_to_the_player_let_in() {
    let (place, save) = files("loading-join");
    let failed = Arc::new(AtomicBool::new(false));
    let setup = ServerSetup {
        places: roles::Places::of(None),
        place: roles::PlaceFrom::File(place),
        scripts: Vec::new(),
        outside: Default::default(),
        failed: Arc::clone(&failed),
    };
    let mut roles = Roles::single_player(setup, &save).unwrap();
    let started = Instant::now();
    let now = || started.elapsed().as_secs_f64();
    let mut join = Join::start(&mut *roles.coordinator, roles::GAME, roles::PLACE, now());
    let mut steps = Vec::new();
    let joined = loop {
        match join.poll(
            &mut *roles.coordinator,
            &mut *roles.connector,
            &mut client,
            now(),
        ) {
            Progress::Going(step) => {
                if steps.last() != Some(&step) {
                    steps.push(step);
                }
            }
            Progress::Joined(joined) => break joined,
            Progress::Failed(words) => panic!("{words}"),
        }
        assert!(started.elapsed() < Duration::from_secs(10), "{steps:?}");
        std::thread::sleep(Duration::from_millis(2));
    };
    assert!(joined.client.local_player().is_some());
    assert!(steps.contains(&Step::Connecting), "{steps:?}");
    assert!(!steps.contains(&Step::StartingServer), "{steps:?}");
    let crate::session::join::Joined {
        client,
        server,
        user,
    } = *joined;
    drop(client);
    crate::session::leave::leave(&mut *roles.coordinator, roles::GAME, server, user).unwrap();
    drop(roles);
    assert!(!failed.load(Ordering::Relaxed));
    let _ = std::fs::remove_dir_all(save.parent().unwrap());
}

/// A coordinator whose join is answered only once the test lets it, as one that
/// starts a game server loading a large place.
struct Held {
    release: std::sync::mpsc::Receiver<()>,
    answered: bool,
}

impl CoordinatorLink for Held {
    fn ask_join(&mut self, _: placewright_roles::GameId, _: placewright_roles::PlaceId) {
        // The work of the ask, done where it is asked.
        let _ = self.release.recv_timeout(Duration::from_secs(10));
        self.answered = true;
    }

    fn poll_join(&mut self) -> Option<Answer> {
        std::mem::take(&mut self.answered).then(|| answer("local:1"))
    }

    fn poll_left(
        &mut self,
        _: placewright_roles::GameId,
        _: placewright_roles::ServerId,
        _: placewright_roles::UserId,
    ) -> bool {
        true
    }
}

/// A coordinator on a thread of its own answers on that thread: an ask that takes
/// long holds up nothing on the window's, which goes on polling the join.
#[test]
fn a_coordinator_on_its_own_thread_never_holds_up_the_window() {
    let (release, released) = std::sync::mpsc::channel();
    let mut link = roles::LinkThread::start(move || {
        Ok(Box::new(Held {
            release: released,
            answered: false,
        }) as Box<dyn CoordinatorLink>)
    })
    .unwrap();
    let mut join = Join::start(&mut link, roles::GAME, roles::PLACE, 0.0);
    let network = LoopbackNetwork::new();
    let mut connector = network.connector();
    for turn in 0..5 {
        assert_eq!(
            step(join.poll(
                &mut link,
                &mut connector,
                &mut client,
                f64::from(turn) * 0.1
            )),
            Step::Joining
        );
    }
    release.send(()).unwrap();
    let started = Instant::now();
    while link.poll_join().is_none() {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(link.poll_left(
        roles::GAME,
        placewright_roles::ServerId(1),
        placewright_roles::UserId(1)
    ));
}

#[test]
fn the_loading_screens_own_steps_have_words() {
    assert_eq!(Step::LoadingFiles.words(), "Loading the game's files…");
    assert_eq!(Step::BuildingTerrain.words(), "Building the terrain…");
}

#[test]
fn every_step_has_the_browsers_words() {
    assert_eq!(Step::Joining.words(), "Joining the game…");
    assert_eq!(
        Step::StartingServer.words(),
        "Starting the game's server… The first player in waits a little longer."
    );
    assert_eq!(Step::Connecting.words(), "Connecting to the game server…");
    assert_eq!(Step::LoadingWorld.words(), "Loading the world…");
    assert_eq!(Step::PreparingGraphics.words(), "Preparing the graphics…");
}

#[test]
fn a_faults_words_become_a_heading_what_to_do_and_the_detail() {
    let reach = Fault::from_words(&limits::cannot_reach(
        "cannot connect to http://127.0.0.1:50000: refused (os error 10061)",
    ));
    assert_eq!(reach.heading, "Can't reach the game's server");
    assert_eq!(
        reach.advice,
        "Check your internet connection and try again; if it keeps happening, the \
         server may be down."
    );
    assert_eq!(
        reach.detail,
        "cannot connect to http://127.0.0.1:50000: refused (os error 10061)"
    );

    let connect = Fault::from_words(&limits::cannot_connect("timed out"));
    assert_eq!(connect.heading, "Can't connect to the game server");
    assert!(connect.advice.contains("firewall"), "{connect:?}");
    assert_eq!(connect.detail, "timed out");

    let lost = Fault::from_words(&limits::lost("the server stopped (code 4)"));
    assert_eq!(lost.heading, "Lost the connection to the game");
    assert_eq!(lost.advice, "Join again to keep playing.");
    assert_eq!(lost.detail, "the server stopped (code 4)");

    let build = placewright_roles::build::wrong_build("a", "b");
    let other = Fault::from_words(&build);
    assert_eq!(other.heading, "A different version of the game");
    assert_eq!(other.advice, build);

    let late = Fault::from_words(limits::NO_ANSWER);
    assert_eq!(late.heading, "The game's server took too long to answer");
    assert!(late.advice.starts_with("Try again in a minute"), "{late:?}");

    let refused = Fault::from_words(
        "the game server refused the join: the game is full (code 9). Try joining again.",
    );
    assert_eq!(refused.heading, "The game server refused the join");
    assert_eq!(refused.advice, "Try joining again.");
    assert_eq!(refused.detail, "the game is full (code 9)");

    let plain = Fault::from_words("the game has ended: its server shut down");
    assert_eq!(plain.heading, "The game has ended");
    assert_eq!(plain.detail, "its server shut down");
}
