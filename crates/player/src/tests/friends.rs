//! A player taking in friends on the local network: the host's coordinator and game
//! server run in this process, on real sockets at 127.0.0.1 and ports the system
//! chooses; the host joins as any friend does, and friends join by the code it
//! shows.

use std::time::Instant;

use placewright_http::{GameKey, HttpsClient, JoinCode, KeyPin};
use placewright_roles::{JoinAnswer, UserRecord, BUILD_ID};
use placewright_testkit::process::{build_folder, folder, PATIENCE};

use super::*;
use crate::server::SHUT_DOWN_REASON;
use crate::session::roles::{self, Hosting, JoinWays, PlaceFrom, Roles, ServerSetup};

/// A fresh save folder for one test and one player.
pub(super) fn save(test: &str, player: &str) -> std::path::PathBuf {
    let friends = build_folder().join("test-files/friends");
    folder(friends, test, player)
}

/// Starts taking in friends on 127.0.0.1, the place baked as a pack gives it, and returns the host's roles.
fn host(test: &str) -> (Roles, Hosting) {
    let setup = ServerSetup {
        places: roles::Places::of(None),
        place: PlaceFrom::Baked {
            name: "friends".to_owned(),
            bytes: Arc::new(super::packaged::baked(super::network::PLACE)),
        },
        scripts: Vec::new(),
        sells: Default::default(),
        outside: Default::default(),
        failed: Arc::new(AtomicBool::new(false)),
        lag: Duration::ZERO,
    };
    let localhost = std::net::IpAddr::from([127, 0, 0, 1]);
    Roles::hosting(setup, &save(test, "host"), localhost).unwrap()
}

/// Asks to join through `roles` and waits for the answer.
fn ask(roles: &mut Roles) -> Result<(JoinAnswer, UserRecord), String> {
    roles.coordinator.ask_join(roles::GAME, roles::PLACE);
    let started = Instant::now();
    loop {
        if let Some(answer) = roles.coordinator.poll_join() {
            return answer;
        }
        assert!(started.elapsed() < PATIENCE, "no answer to the join");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Joins the server the answer names, and waits to be let in.
fn enter(roles: &mut Roles, answer: &JoinAnswer) -> Client {
    let connection = roles.connector.connect(&answer.address.0).unwrap();
    let started = Instant::now();
    let mut client =
        Client::new(connection, quiet, move || started.elapsed().as_secs_f64()).unwrap();
    client.join(&answer.ticket).unwrap();
    while client.local_player().is_none() {
        client.receive().unwrap();
        assert!(started.elapsed() < PATIENCE, "not let in");
        std::thread::sleep(Duration::from_millis(5));
    }
    client.start_scripts(Wanted::ALL).unwrap();
    client
}

fn frame(clients: &mut [&mut Client]) -> Result<(), String> {
    for client in clients.iter_mut() {
        client.receive()?;
        client.runtime.step(Pace::step_length());
        client.send()?;
    }
    std::thread::sleep(Duration::from_millis(16));
    Ok(())
}

fn sees(client: &Client, name: &str) -> bool {
    let model = client.runtime.model().borrow();
    find(&model, &format!("Players.{name}"))
        .is_some_and(|player| root_position(&model, player).is_some())
}

#[test]
fn a_friend_joins_by_the_hosts_code_each_sees_the_other_and_the_host_quitting_ends_it() {
    let (mut host_roles, hosting) = host("play");
    let code = hosting.code.to_string();
    assert!(code.starts_with("127.0.0.1:"), "{code}");

    // The host plays through its own coordinator, as a guest of it.
    let (answer, host_user) = ask(&mut host_roles).unwrap();
    assert!(
        answer.address.0.starts_with("quic://127.0.0.1:"),
        "{answer:?}"
    );
    let mut host_client = enter(&mut host_roles, &answer);

    // A friend has only the code.
    let mut friend_roles = Roles::joining_code(
        &JoinCode::parse(&code).unwrap(),
        &save("play", "friend"),
        JoinWays::default(),
    )
    .unwrap();
    let (friend_answer, friend_user) = ask(&mut friend_roles).unwrap();
    assert_eq!(friend_answer.server, answer.server, "one server for both");
    assert_ne!(friend_user.user, host_user.user);
    let mut friend = enter(&mut friend_roles, &friend_answer);

    let started = Instant::now();
    while !(sees(&host_client, &friend_user.name) && sees(&friend, &host_user.name)) {
        frame(&mut [&mut host_client, &mut friend]).unwrap();
        assert!(started.elapsed() < PATIENCE, "they do not see each other");
    }

    // The host quits: the friend is told the game has ended.
    drop(host_client);
    drop(host_roles);
    drop(hosting);
    let started = Instant::now();
    let why = loop {
        if let Err(why) = frame(&mut [&mut friend]) {
            break why;
        }
        assert!(started.elapsed() < PATIENCE, "the friend was not told");
    };
    assert_eq!(why, SHUT_DOWN_REASON);
}

#[test]
fn a_wrong_code_and_another_build_are_refused() {
    let (_host_roles, hosting) = host("refused");
    // A code with another key's fingerprint: whoever answers there is not trusted.
    let wrong = JoinCode {
        url: hosting.code.url.clone(),
        fingerprint: GameKey::generate().unwrap().public().fingerprint(),
    };
    let mut roles =
        Roles::joining_code(&wrong, &save("refused", "friend"), JoinWays::default()).unwrap();
    let why = ask(&mut roles).expect_err("a coordinator with another key was trusted");
    assert!(why.contains("does not hold this game's key"), "{why}");
    // Nor is a code that does not read.
    assert!(JoinCode::parse("127.0.0.1:1/not-a-code").is_err());

    // Another build is refused in words.
    let client = HttpsClient::pinned(
        hosting.code.url.clone(),
        Some(KeyPin::Fingerprint(hosting.code.fingerprint)),
    )
    .unwrap();
    let other = placewright_transport::encode(&placewright_login::ToCoordinator::Challenge {
        build: "another-build".to_owned(),
        game: roles::GAME,
    });
    let answer = client.exchange(&other.unwrap()).unwrap();
    let why = placewright_login::wire::read_answer(&answer).unwrap_err();
    assert!(
        why.contains("another-build") && why.contains(BUILD_ID),
        "{why}"
    );
}
