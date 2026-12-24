//! Clients that join a `placewright-server run` process through its HTTPS API and
//! play on the game server it starts as a process of its own, over QUIC. Everything
//! is on 127.0.0.1, at ports the system chooses, or one drawn for a test of
//! `--server-ports`.
//!
//! The server executable is the one built beside this test, as `cargo test
//! --workspace` builds it.

use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use placewright_http::api::Health;
use placewright_http::{CoordinatorUrl, GameKey, GamePublicKey, HttpsClient, PUBLIC_FILE};
use placewright_replication::close;
use placewright_roles::{JoinAnswer, UserRecord, BUILD_ID};
use placewright_testkit::process::{build_folder, folder, free_ports, kill, Process, PATIENCE};
use placewright_testkit::remotes;

use super::*;
use crate::session::roles::{self, Roles};

/// A floor, a spawn location on it, and the players.
pub(super) const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="RBX1">
      <Properties>
        <string name="Name">Floor</string>
        <bool name="Anchored">true</bool>
        <CoordinateFrame name="CFrame">
          <X>0</X><Y>-8</Y><Z>0</Z>
          <R00>1</R00><R01>0</R01><R02>0</R02>
          <R10>0</R10><R11>1</R11><R12>0</R12>
          <R20>0</R20><R21>0</R21><R22>1</R22>
        </CoordinateFrame>
        <Vector3 name="size"><X>512</X><Y>16</Y><Z>512</Z></Vector3>
      </Properties>
    </Item>
    <Item class="SpawnLocation" referent="RBX2">
      <Properties>
        <string name="Name">SpawnLocation</string>
        <bool name="Anchored">true</bool>
        <CoordinateFrame name="CFrame">
          <X>0</X><Y>0.5</Y><Z>0</Z>
          <R00>1</R00><R01>0</R01><R02>0</R02>
          <R10>0</R10><R11>1</R11><R12>0</R12>
          <R20>0</R20><R21>0</R21><R22>1</R22>
        </CoordinateFrame>
        <Vector3 name="size"><X>12</X><Y>1</Y><Z>12</Z></Vector3>
      </Properties>
    </Item>
  </Item>
  <Item class="Players" referent="RBX3">
    <Properties><string name="Name">Players</string></Properties>
  </Item>
</roblox>
"#;

pub(super) fn server_program() -> PathBuf {
    let program = build_folder().join(format!(
        "placewright-server{}",
        std::env::consts::EXE_SUFFIX
    ));
    assert!(
        program.is_file(),
        "`{}` is missing: build it with `cargo build -p placewright-server`",
        program.display()
    );
    program
}

/// A `run` process, and how to reach it.
struct Run {
    /// The test's folder: the place, the coordinator's save folder and the guests'.
    folder: PathBuf,
    process: Process,
    url: String,
    key: Option<GamePublicKey>,
}

impl Run {
    /// Starts one in a fresh folder for the test.
    fn start(name: &str, extra: &[&str]) -> Run {
        let folder = folder(build_folder(), "test-files/network", name);
        std::fs::write(folder.join("place.rbxlx"), PLACE).unwrap();
        Run::start_in(&folder, extra)
    }

    /// Starts one on what is in `folder`, as a restart does.
    fn start_in(folder: &std::path::Path, extra: &[&str]) -> Run {
        let save = folder.join("save");
        let mut process = Process::start(
            Command::new(server_program())
                .arg("run")
                .arg(folder.join("place.rbxlx"))
                .arg("--save")
                .arg(&save)
                .args(extra),
        );
        let url = process.coordinator_address();
        let key = std::fs::read_to_string(save.join(PUBLIC_FILE))
            .ok()
            .and_then(|text| GamePublicKey::from_hex(&text));
        Run {
            folder: folder.to_owned(),
            process,
            url,
            key,
        }
    }

    fn client(&self) -> HttpsClient {
        HttpsClient::new(CoordinatorUrl::parse(&self.url).unwrap(), self.key.clone()).unwrap()
    }

    fn health(&self) -> Health {
        let (status, body) = self.client().request("GET", "/v1/health", None).unwrap();
        assert_eq!(status, 200);
        serde_json::from_slice(&body).unwrap()
    }

    /// Waits until the coordinator runs `count` servers.
    fn wait_for_servers(&self, count: usize) -> Health {
        let started = Instant::now();
        loop {
            let health = self.health();
            if health.servers.len() == count {
                return health;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "{health:?}, {}",
                self.process.said()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Run {
    /// The save folder of a guest of this test, where the player keeps its guest key.
    fn guest(&self, name: &str) -> PathBuf {
        self.folder.join("guests").join(name)
    }
}

/// Asks the coordinator at `url` to join, as the player does with its save folder
/// `save`, and waits for the answer.
fn ask(
    url: &str,
    key: Option<GamePublicKey>,
    save: &std::path::Path,
) -> (Roles, Result<(JoinAnswer, UserRecord), String>) {
    let mut roles = Roles::joining(url, key, save).unwrap();
    roles.coordinator.ask_join(roles::GAME, roles::PLACE);
    let started = Instant::now();
    loop {
        if let Some(answer) = roles.coordinator.poll_join() {
            return (roles, answer);
        }
        assert!(
            started.elapsed() < PATIENCE,
            "the coordinator did not answer"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A client given only the coordinator's address and the game key, joined to the
/// server the coordinator answered with, its scripts started.
struct Joined {
    client: Client,
    answer: JoinAnswer,
    /// Who the login proved.
    user: UserRecord,
}

/// Joins as the guest whose key is kept in `guest`, a save folder.
fn join(run: &Run, guest: &str) -> Joined {
    let (mut roles, answer) = ask(&run.url, run.key.clone(), &run.guest(guest));
    let (answer, user) = answer.unwrap();
    assert!(
        answer.address.0.starts_with("quic://127.0.0.1:"),
        "{answer:?}"
    );
    let connection = roles.connector.connect(&answer.address.0).unwrap();
    let started = Instant::now();
    let mut client =
        Client::new(connection, quiet, move || started.elapsed().as_secs_f64()).unwrap();
    client.join(&answer.ticket).unwrap();
    while client.local_player().is_none() {
        client.receive().unwrap();
        assert!(
            started.elapsed() < PATIENCE,
            "the server did not let the client in"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    client.start_scripts(Wanted::ALL).unwrap();
    Joined {
        client,
        answer,
        user,
    }
}

/// Plays every client for this long, a frame each 16 milliseconds.
fn play(clients: &mut [&mut Joined], seconds: f64) {
    let started = Instant::now();
    while started.elapsed().as_secs_f64() < seconds {
        for joined in clients.iter_mut() {
            let client = &mut joined.client;
            client.receive().unwrap();
            client.runtime.step(Pace::step_length());
            client.send().unwrap();
            client.runtime.render_step(Pace::step_length());
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Where a client has the named player's character.
fn seen(joined: &Joined, name: &str) -> Option<[f32; 3]> {
    let model = joined.client.runtime.model().borrow();
    let player = find(&model, &format!("Players.{name}"))?;
    root_position(&model, player)
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

#[test]
fn clients_given_only_the_coordinator_join_see_each_other_walk_and_leave() {
    let run = Run::start("two-clients", &[]);
    assert!(run.url.starts_with("https://127.0.0.1:"), "{}", run.url);
    assert!(run.key.is_some(), "the game key's public half is kept");
    assert!(run.health().servers.is_empty(), "no server before a join");

    let mut ada = join(&run, "Ada");
    // The coordinator started a server process for the join.
    run.process.wait_for("started game server 1 (process");
    assert_eq!(run.health().servers[0].players, 1);
    assert!(ada.client.replicated() > 3);
    assert!(find(&ada.client.runtime.model().borrow(), "Workspace.Floor").is_some());

    let mut bob = join(&run, "Bob");
    assert_eq!(
        bob.answer.server, ada.answer.server,
        "both are on one server"
    );
    play(&mut [&mut ada, &mut bob], 1.5);
    let health = run.health();
    assert_eq!((health.servers.len(), health.servers[0].players), (1, 2));
    // Each logged in as a guest of their own.
    assert_ne!(ada.user.user, bob.user.user);
    assert_eq!(ada.user.name, format!("Guest{}", ada.user.user));
    let (ada_name, bob_name) = (ada.user.name.clone(), bob.user.name.clone());
    let ada_seen_by_bob = seen(&bob, &ada_name).expect("Bob sees Ada's character");
    assert!(seen(&ada, &bob_name).is_some(), "Ada sees Bob's character");

    // Ada walks; she moves on her own side, and Bob sees her go.
    let ada_before = seen(&ada, &ada_name).unwrap();
    ada.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    play(&mut [&mut ada, &mut bob], 1.5);
    ada.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    play(&mut [&mut ada, &mut bob], 1.0);
    let ada_after = seen(&ada, &ada_name).unwrap();
    assert!(
        apart(ada_before, ada_after) > 5.0,
        "{ada_before:?} {ada_after:?}"
    );
    let ada_later_seen_by_bob = seen(&bob, &ada_name).unwrap();
    assert!(
        apart(ada_seen_by_bob, ada_later_seen_by_bob) > 5.0,
        "Bob saw Ada walk: {ada_seen_by_bob:?} {ada_later_seen_by_bob:?}"
    );
    assert!(
        apart(ada_after, ada_later_seen_by_bob) < 1.0,
        "Bob sees Ada where she stopped: {ada_after:?} {ada_later_seen_by_bob:?}"
    );

    // Ada leaves: Bob sees her go, and the server plays on for him.
    drop(ada);
    let started = Instant::now();
    while seen(&bob, &ada_name).is_some() {
        play(&mut [&mut bob], 0.05);
        assert!(started.elapsed() < PATIENCE, "Bob still sees Ada");
    }
    assert_eq!(run.wait_for_servers(1).servers[0].players, 1);

    // The last one leaves: the empty server is stopped, and a new join starts a
    // fresh one.
    drop(bob);
    run.wait_for_servers(0);
    run.process.wait_for("game server 1 exited");
    let cid = join(&run, "Cid");
    assert_ne!(cid.answer.server, ServerId(1), "a fresh server");
    run.process.wait_for("started game server 2 (process");

    // Stopping the coordinator stops its server too, cleanly.
    let said = run.process.stop().join("\n");
    drop(cid);
    assert!(
        said.contains("stopped after"),
        "the server stopped by itself: {said}"
    );
    assert!(said.contains("placewright-server: stopped"), "{said}");
    assert!(!said.contains("error"), "{said}");
}

#[test]
fn a_coordinator_without_the_game_key_is_not_trusted() {
    let run = Run::start("wrong-key", &[]);
    let other = GameKey::generate().unwrap().public().clone();
    let (_, answer) = ask(&run.url, Some(other), &run.guest("Ada"));
    let why = answer.expect_err("a coordinator without the game key was trusted");
    assert!(why.contains("does not hold this game's key"), "{why}");
    assert!(run.health().servers.is_empty(), "no server was started");
    // No key at all for an https:// coordinator is not a way round it.
    assert!(Roles::joining(&run.url, None, &run.guest("Ada")).is_err());
}

/// Joins as the guest kept in `guest` and goes at once; returns who it was.
fn who(run: &Run, guest: &str) -> UserRecord {
    let (_, answer) = ask(&run.url, run.key.clone(), &run.guest(guest));
    answer.unwrap().1
}

#[test]
fn a_guest_is_the_same_user_after_a_restart_and_another_key_is_another_user() {
    let run = Run::start("guests", &[]);
    let folder = run.folder.clone();
    let first = who(&run, "Ada");
    let other = who(&run, "Bob");
    assert_ne!(first.user, other.user, "another key is another user");
    run.process.stop();

    // The coordinator starts again on the same folder; Ada's client keeps its key.
    let run = Run::start_in(&folder, &[]);
    let again = who(&run, "Ada");
    assert_eq!(
        again, first,
        "the same key is the same user after a restart"
    );
    let new = who(&run, "Cid");
    assert!(new.user != first.user && new.user != other.user, "{new:?}");
}

#[test]
fn a_client_of_another_build_is_refused_in_words() {
    let run = Run::start("build", &[]);
    let client = run.client();
    let other = placewright_transport::encode(&placewright_login::ToCoordinator::Challenge {
        build: "another-build".to_owned(),
        game: roles::GAME,
    });
    let answer = client.exchange(&other.unwrap()).unwrap();
    let why = placewright_login::wire::read_answer(&answer).unwrap_err();
    assert!(why.contains("different version"), "{why}");
    assert!(
        why.contains("another-build") && why.contains(BUILD_ID),
        "{why}"
    );
    // Bytes that are no request at all are refused the same way.
    let answer = client.exchange(b"hello").unwrap();
    let why = placewright_login::wire::read_answer(&answer).unwrap_err();
    assert!(why.contains(BUILD_ID), "{why}");

    // The game server refuses another build too, before the ticket.
    let (mut roles, answer) = ask(&run.url, run.key.clone(), &run.guest("Ada"));
    let (answer, _) = answer.unwrap();
    let connection = roles.connector.connect(&answer.address.0).unwrap();
    let mut client = Client::new(connection, quiet, || 0.0).unwrap();
    client
        .join_as_build("another-build", &answer.ticket)
        .unwrap();
    let started = Instant::now();
    let why = loop {
        if let Err(why) = client.receive() {
            break why;
        }
        assert!(started.elapsed() < PATIENCE, "the other build was let in");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(why.contains("different version"), "{why}");
    assert!(why.contains("another-build"), "{why}");
}

/// Joins with the answer's ticket changed by `change`, and returns why the server
/// refused it.
fn refused(run: &Run, guest: &str, change: impl FnOnce(&mut Ticket)) -> String {
    let (mut roles, answer) = ask(&run.url, run.key.clone(), &run.guest(guest));
    let (mut answer, _) = answer.unwrap();
    change(&mut answer.ticket);
    let connection = roles.connector.connect(&answer.address.0).unwrap();
    let mut client = Client::new(connection, quiet, || 0.0).unwrap();
    client.join(&answer.ticket).unwrap();
    let started = Instant::now();
    loop {
        if let Err(why) = client.receive() {
            assert!(client.local_player().is_none());
            return why;
        }
        assert!(started.elapsed() < PATIENCE, "the ticket was not refused");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_missing_or_altered_ticket_is_refused_by_the_server_process() {
    let run = Run::start("tickets", &[]);
    let missing = refused(&run, "Ada", |ticket| *ticket = Ticket::default());
    assert!(
        missing.contains(&format!("(code {})", close::TICKET_MISSING)),
        "{missing}"
    );
    let altered = refused(&run, "Bob", |ticket| {
        let last = ticket.0.len() - 1;
        ticket.0[last] ^= 1;
    });
    assert!(
        altered.contains(&format!("(code {})", close::TICKET_ALTERED)),
        "{altered}"
    );
    // The good ticket still lets its holder in.
    let mut cid = join(&run, "Cid");
    play(&mut [&mut cid], 0.2);
}

#[test]
fn a_server_process_that_is_killed_is_reported_and_replaced() {
    // Plain HTTP, which is served on this machine alone.
    let run = Run::start("killed", &["--plain-http"]);
    assert!(run.url.starts_with("http://127.0.0.1:"), "{}", run.url);
    let mut ada = join(&run, "Ada");
    play(&mut [&mut ada], 0.2);
    kill(&run.process.game_server(1));

    run.process.wait_for("game server 1 failed");
    run.wait_for_servers(0);
    drop(ada);
    let bob = join(&run, "Bob");
    assert_eq!(bob.answer.server, ServerId(2), "a new server");
}

#[test]
fn a_port_from_the_range_is_bound_again_at_once_when_its_server_has_stopped() {
    let (port, held) = free_ports(1);
    drop(held);
    let run = Run::start("ports", &["--server-ports", &port.to_string()]);
    let mut ada = join(&run, "Ada");
    let at = format!("quic://127.0.0.1:{port}/");
    assert!(ada.answer.address.0.starts_with(&at), "{:?}", ada.answer);
    play(&mut [&mut ada], 0.2);

    // Ada leaves; her server stops cleanly, and the next server has its port.
    drop(ada);
    run.process.wait_for("game server 1 exited");
    let bob = join(&run, "Bob");
    assert_eq!(bob.answer.server, ServerId(2), "a new server");
    assert!(bob.answer.address.0.starts_with(&at), "{:?}", bob.answer);
}

/// Every kind of remote, a loose part given to the player and a kick, between the server's
/// process and a client over QUIC.
#[test]
fn remotes_and_a_players_parts_cross_between_two_processes() {
    let folder = folder(build_folder(), "test-files/network", "remotes");
    std::fs::write(folder.join("place.rbxlx"), remotes::place()).unwrap();
    let run = Run::start_in(&folder, &[]);
    let mut ada = join(&run, "Ada");
    let started = Instant::now();
    while !run.process.said().contains(remotes::CHECKS[5]) {
        play(&mut [&mut ada], 0.05);
        assert!(started.elapsed() < PATIENCE, "{}", run.process.said());
    }
    let said = run.process.said();
    for check in remotes::CHECKS {
        assert!(said.contains(check), "no `{check}` in {said}");
    }

    ada.client.runtime.run_source("kick", remotes::KICK_ME);
    let why = loop {
        let client = &mut ada.client;
        client.runtime.step(Pace::step_length());
        if let Err(why) = client.receive().and_then(|()| client.send()) {
            break why;
        }
        assert!(started.elapsed() < PATIENCE, "{}", run.process.said());
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(why.contains(remotes::KICKED_WITH), "{why}");
    run.process
        .wait_for("check: gone Enum.PlayerExitReason.CreatorKick");
    // The empty server is stopped, and its scripts have the time to save.
    run.process.wait_for(remotes::CLOSED);
}
