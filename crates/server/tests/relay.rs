//! Players carried to a game server over a WebSocket through the coordinator: with
//! `run`, with an agent, over HTTPS, over plain HTTP as behind a proxy, and those who are
//! turned away.

mod support;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use placewright_http::HttpsClient;
use placewright_quic::QuicConnector;
use placewright_replication::ToServer;
use placewright_roles::{JoinAnswer, BUILD_ID};
use placewright_testkit::process::{free_ports, PATIENCE};
use placewright_transport::address::{split_relay, PLAY_PATH};
use placewright_transport::{encode, Channel, Connection, ConnectionState, Connector};
use placewright_websocket::WebSocketConnector;
use support::{folder, place, server, Coordinator, Process};

/// The `run` command on an empty place, with the flags given.
fn run(dir: &Path, extra: &[&str]) -> Coordinator {
    let place = place(dir);
    let mut args = vec!["run", &place];
    args.extend(extra);
    Coordinator::start(&args, dir.join("save"))
}

/// Opens a player's WebSocket to the server they were given, trusted as `client` trusts.
fn socket(client: &HttpsClient, answer: &JoinAnswer) -> Box<dyn Connection> {
    let url = client.url();
    let mut connector = WebSocketConnector::new(&url.host, url.port, client.tls());
    connector.connect(&answer.address.0).unwrap()
}

/// Waits until a connection is open, or is closed: then why.
fn settled(connection: &mut dyn Connection) -> Result<(), String> {
    let started = Instant::now();
    loop {
        match connection.state() {
            ConnectionState::Open => return Ok(()),
            ConnectionState::Closed(why) => return Err(why.reason),
            _ => {}
        }
        assert!(started.elapsed() < PATIENCE, "it neither opened nor closed");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Presents the ticket, and waits for what a player let in is sent.
fn enter(connection: &mut dyn Connection, answer: &JoinAnswer) {
    let join = ToServer::Join {
        build_id: BUILD_ID.to_owned(),
        ticket: answer.ticket.0.clone(),
        data: Vec::new(),
        locale: "en-us".to_owned(),
        platform: 0,
    };
    connection
        .send(Channel::Reliable, &encode(&join).unwrap())
        .unwrap();
    let started = Instant::now();
    while connection.recv(Channel::Reliable).is_none() {
        assert!(!connection.is_closed(), "{:?}", connection.state());
        assert!(started.elapsed() < PATIENCE, "the server said nothing");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A player let in over a WebSocket.
fn play(run: &Coordinator, seed: u8) -> (JoinAnswer, Box<dyn Connection>) {
    let answer = run.join(seed).unwrap();
    let mut connection = socket(&run.client(), &answer);
    settled(&mut *connection).unwrap();
    enter(&mut *connection, &answer);
    (answer, connection)
}

/// The status a request for a WebSocket at `path` is answered with, over plain HTTP.
fn status(run: &Coordinator, path: &str, headers: &[(&str, &str)]) -> u16 {
    let mut stream = TcpStream::connect((run.url.host.as_str(), run.url.port)).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut head = format!(
        "GET {path} HTTP/1.1\r\nHost: {}:{}\r\n",
        run.url.host, run.url.port
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    stream.write_all(format!("{head}\r\n").as_bytes()).unwrap();
    let mut answer = [0; 12];
    stream.read_exact(&mut answer).unwrap();
    std::str::from_utf8(&answer[9..]).unwrap().parse().unwrap()
}

/// The headers that ask for a WebSocket.
const UPGRADE: [(&str, &str); 4] = [
    ("Connection", "keep-alive, Upgrade"),
    ("Upgrade", "websocket"),
    ("Sec-WebSocket-Version", "13"),
    ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
];

fn path_of(answer: &JoinAnswer) -> String {
    let (_, pass) = split_relay(&answer.address.0);
    format!("{PLAY_PATH}{}", pass.expect("the answer offers a relay"))
}

#[test]
fn a_player_is_carried_over_https_and_the_log_says_which_way_each_came() {
    let dir = folder("relay", "run");
    let run = run(&dir, &[]);
    let (answer, mut ada) = play(&run, 1);
    let line = format!("joined game server {} over WebSocket", answer.server);
    let said = run.process.wait_for(&line);
    let (_, pass) = split_relay(&answer.address.0);
    assert!(
        !run.process.said().contains(pass.unwrap()),
        "the pass is never logged"
    );
    assert!(said.contains("user 1 "), "{said}");

    // A player who comes over QUIC is told apart.
    let answer = run.join(2).unwrap();
    let mut bob = QuicConnector::new().connect(&answer.address.0).unwrap();
    settled(&mut *bob).unwrap();
    enter(&mut *bob, &answer);
    let line = format!("user 2 joined game server {} over QUIC", answer.server);
    run.process.wait_for(&line);

    // One who leaves is gone from the server at once, not when a silence is noticed.
    ada.close(0, "bye");
    run.process.wait_for("user 1 left game server");
    // One who is carried hears why the server stops.
    let (_, mut cid) = play(&run, 3);
    let mut process = run.process;
    process.ask_to_stop();
    let why = settled(&mut *cid);
    let why = match why {
        Ok(()) => {
            let started = Instant::now();
            loop {
                if let ConnectionState::Closed(why) = cid.state() {
                    break why.reason;
                }
                assert!(started.elapsed() < PATIENCE);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Err(why) => why,
    };
    assert!(why.contains("shut"), "{why}");
}

#[test]
fn a_pass_is_used_once_and_nobody_without_one_is_carried() {
    let dir = folder("relay", "refused");
    let run = run(
        &dir,
        &[
            "--plain-http",
            "--allow-origin",
            "https://store.example.com",
        ],
    );
    // A pass that was never given, for as long as one is.
    let made_up = format!("{PLAY_PATH}{}", "0".repeat(32));
    assert_eq!(status(&run, &made_up, &UPGRADE), 403);
    assert_eq!(status(&run, PLAY_PATH, &UPGRADE), 404);
    // Nor does an address do for one.
    let address = format!("{PLAY_PATH}127.0.0.1:22");
    assert_eq!(status(&run, &address, &UPGRADE), 403);

    let answer = run.join(1).unwrap();
    let path = path_of(&answer);
    // What is not a WebSocket is told so, and does not use the pass up.
    assert_eq!(status(&run, &path, &UPGRADE[..0]), 426);
    assert_eq!(status(&run, &path, &UPGRADE[..3]), 426);
    // Nor does a page of another origin.
    let from = |origin| [&UPGRADE[..], &[("Origin", origin)]].concat();
    assert_eq!(status(&run, &path, &from("https://evil.example")), 403);
    assert_eq!(status(&run, &path, &from("null")), 403);
    assert_eq!(status(&run, &path, &from("https://store.example.com")), 101);
    assert_eq!(status(&run, &path, &UPGRADE), 403, "it was used");
    // The coordinator's own page may.
    let path = path_of(&run.join(1).unwrap());
    let own = format!("http://{}:{}", run.url.host, run.url.port);
    assert_eq!(status(&run, &path, &from(&own)), 101);
    run.process.stop();
}

/// The coordinator's page behind a proxy: plain HTTP on this machine, asked for by a
/// name that the proxy passes on.
#[test]
fn a_page_behind_a_proxy_plays_over_plain_http() {
    let dir = folder("relay", "plain");
    let run = run(&dir, &["--plain-http"]);
    let (answer, _ada) = play(&run, 1);
    run.process.wait_for(&format!(
        "user 1 joined game server {} over WebSocket",
        answer.server
    ));
    let path = path_of(&run.join(2).unwrap());
    let proxied = [
        &UPGRADE[..],
        &[
            ("Origin", "https://play.example.com"),
            ("X-Forwarded-Host", "play.example.com"),
        ],
    ]
    .concat();
    assert_eq!(status(&run, &path, &proxied), 101);
    run.process.stop();
}

/// An agent's server is reached over the network by the coordinator, and the agent is
/// told nothing of it.
#[test]
fn a_player_is_carried_to_an_agents_server() {
    let dir = folder("relay", "agent");
    let coordinator = Coordinator::start(&["coordinator"], dir.join("coordinator"));
    let place = place(&dir);
    let (first, held) = free_ports(3);
    drop(held);
    let ports = format!("{first}-{}", first + 2);
    let agent = Process::start(
        server()
            .args(["agent", &place, "--coordinator"])
            .arg(coordinator.url.to_string())
            .arg("--game-key")
            .arg(coordinator.save.join(placewright_http::PUBLIC_FILE))
            .arg("--agent-secret")
            .arg(coordinator.save.join("agent-secret"))
            .args(["--server-ports", &ports])
            .arg("--save")
            .arg(dir.join("agent")),
    );
    coordinator.process.wait_for("agent 1 joined");
    // Three players who all came by WebSocket are a pattern: the host is told, once, and
    // which machine's ports to open.
    let playing: Vec<_> = (1..=4).map(|seed| play(&coordinator, seed)).collect();
    let warned = coordinator
        .process
        .wait_for("QUIC is not getting through to the game servers on agent 1's machine");
    assert!(
        warned.contains(&format!("open UDP ports {ports} on the firewall")),
        "{warned}"
    );
    coordinator.process.wait_for("user 4 joined game server");
    let said = coordinator.process.said();
    assert_eq!(said.matches("is not getting through").count(), 1, "{said}");
    drop(playing);
    agent.stop();
    coordinator.process.stop();
}

#[test]
fn the_warning_is_turned_off_where_the_host_expects_it() {
    let dir = folder("relay", "quiet");
    let run = run(&dir, &["--no-quic-warning"]);
    let playing: Vec<_> = (1..=4).map(|seed| play(&run, seed)).collect();
    run.process.wait_for("user 4 joined game server");
    let said = run.process.said();
    assert!(!said.contains("is not getting through"), "{said}");
    drop(playing);
    run.process.stop();
}

/// A coordinator with a public authority's certificate, here one of the test's own, and
/// a client that takes it for the coordinator's name: its requests and its WebSocket are
/// trusted alike. One that is locked down gets neither.
#[test]
fn a_public_certificate_serves_the_requests_and_the_websocket_alike() {
    let dir = folder("relay", "public");
    let place = place(&dir);
    let new_key = || rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let mut authority = rcgen::CertificateParams::new(Vec::new()).unwrap();
    authority.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let (authority_key, key) = (new_key(), new_key());
    let mut roots = rustls::RootCertStore::empty();
    let root = authority.self_signed(&authority_key).unwrap();
    roots.add(root.der().clone()).unwrap();
    let certificate = rcgen::CertificateParams::new(vec!["localhost".to_owned()])
        .unwrap()
        .signed_by(&key, &rcgen::Issuer::new(authority, authority_key))
        .unwrap();
    std::fs::write(dir.join("cert.pem"), certificate.pem()).unwrap();
    std::fs::write(dir.join("key.pem"), key.serialize_pem()).unwrap();
    let mut process = Process::start(
        server()
            .args(["run", &place, "--certificate"])
            .arg(dir.join("cert.pem"))
            .arg("--private-key")
            .arg(dir.join("key.pem"))
            .arg("--save")
            .arg(dir.join("save")),
    );
    let mut url = placewright_http::CoordinatorUrl::parse(&process.coordinator_address()).unwrap();
    url.host = "localhost".to_owned();
    // The game's own key, which this coordinator does not hold.
    let game =
        placewright_http::GamePublicKey(rcgen::PublicKeyData::subject_public_key_info(&new_key()));
    let client = HttpsClient::with_authorities(url.clone(), Some(game.clone()), roots).unwrap();
    let guest = placewright_login::GuestKey::from_seed(&[1; 32]);
    let ids = (placewright_roles::GameId(0), placewright_roles::PlaceId(0));
    let entry = placewright_roles::EnterAs::Guest;
    let joined = client.join(&guest, &entry, ids.0, ids.1);
    let (answer, _) = joined.map_err(|no| no.why).unwrap();

    let pin = placewright_http::KeyPin::Key(game);
    let locked = HttpsClient::pinned(url, Some(pin)).unwrap();
    let refused = locked.request("GET", "/v1/health", None).unwrap_err();
    assert!(
        refused.contains("does not hold this game's key"),
        "{refused}"
    );
    // Its WebSocket is refused before the pass is sent, so the pass is still good.
    let why = settled(&mut *socket(&locked, &answer)).unwrap_err();
    assert!(why.contains("does not hold this game's key"), "{why}");

    let mut connection = socket(&client, &answer);
    settled(&mut *connection).unwrap();
    enter(&mut *connection, &answer);
    process.wait_for("user 1 joined game server 1 over WebSocket");
    process.stop();
}

/// Against the server as it is run: a client that floods it with what cannot be read is let
/// go, has a few lines of the log, and is no bother to the player beside it.
#[test]
fn a_client_that_sends_rubbish_is_let_go_and_does_not_fill_the_log() {
    let dir = folder("relay", "rubbish");
    let run = run(&dir, &[]);
    let (_, mut ada) = play(&run, 1);
    let answer = run.join(2).unwrap();
    let (direct, _) = split_relay(&answer.address.0);
    let mut greedy = QuicConnector::new().connect(direct).unwrap();
    settled(&mut *greedy).unwrap();
    enter(&mut *greedy, &answer);
    for _ in 0..5000 {
        if greedy.send(Channel::Reliable, &[1, 2, 3]).is_err() {
            break;
        }
    }
    let started = Instant::now();
    while !greedy.is_closed() {
        assert!(started.elapsed() < PATIENCE, "it is still here");
        std::thread::sleep(Duration::from_millis(5));
    }
    let ConnectionState::Closed(why) = greedy.state() else {
        unreachable!("it is closed");
    };
    assert_eq!(why.code, placewright_transport::close::PROTOCOL);
    run.process.wait_for("left game server");
    while ada.recv(Channel::Reliable).is_some() {}
    assert!(!ada.is_closed());
    let said = run.process.said();
    assert_eq!(said.matches("was dropped: ").count(), 5, "{said}");
    // How many more there were is said when the minute is over, or the server stops.
    let said = run.process.stop().join("\n");
    let more = "28 more messages that could not be read, of user ";
    assert!(said.contains(more), "{said}");
}
