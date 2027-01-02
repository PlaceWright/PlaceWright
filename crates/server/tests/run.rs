//! The `run` command's own checks; clients that join one are in the player's tests.

mod support;

use std::path::Path;
use std::process::Stdio;

use placewright_http::{CoordinatorUrl, GamePublicKey, HttpsClient};
use placewright_native::worker::ask_and_wait;
use placewright_roles::{
    DataReply, GameId, JoinAnswer, Money, Standing, Subscription, SubscriptionId,
};
use placewright_store::SqliteDataStore;
use placewright_testkit::process::{free_ports, kill};
use support::{folder, place, server, Coordinator, Process};

#[test]
fn plain_http_on_an_address_other_than_this_machines_is_refused() {
    let dir = folder("run", "plain");
    let place = place(&dir);
    let save = dir.join("save");
    let output = server()
        .args([
            "run",
            &place,
            "--plain-http",
            "--listen",
            "0.0.0.0:0",
            "--save",
        ])
        .arg(&save)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let err = String::from_utf8(output.stderr).unwrap();
    assert!(
        err.contains("plain HTTP is served only on this machine"),
        "{err}"
    );
    assert!(err.contains("--allow-plain-http-on-network"), "{err}");
    assert!(output.stdout.is_empty(), "it never listened");
}

/// A certificate and its key given as files are served in place of the game key's,
/// and a client that trusts that certificate's key is answered.
#[test]
fn a_certificate_from_files_is_served() {
    let dir = folder("run", "certificate");
    let place = place(&dir);
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let certificate = rcgen::CertificateParams::new(vec!["localhost".to_owned()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    std::fs::write(dir.join("cert.pem"), certificate.pem()).unwrap();
    std::fs::write(dir.join("key.pem"), key.serialize_pem()).unwrap();
    let trusted = GamePublicKey(rcgen::PublicKeyData::subject_public_key_info(&key));

    let mut process = Process::start(
        server()
            .args(["run", &place, "--certificate"])
            .arg(dir.join("cert.pem"))
            .arg("--private-key")
            .arg(dir.join("key.pem"))
            .arg("--save")
            .arg(dir.join("save")),
    );
    let url = CoordinatorUrl::parse(&process.coordinator_address()).unwrap();
    let answered = HttpsClient::new(url.clone(), Some(trusted))
        .unwrap()
        .request("GET", "/v1/health", None);
    // The game key was not made: the certificate stands in for it.
    assert!(!dir.join("save").join("game-key.pem").exists());
    let other = GamePublicKey(vec![1, 2, 3]);
    let refused = HttpsClient::new(url, Some(other))
        .unwrap()
        .request("GET", "/v1/health", None);
    process.stop();
    let (status, body) = answered.unwrap();
    assert_eq!((status, body.as_slice()), (200, &br#"{"servers":[]}"#[..]));
    assert!(refused.is_err());
}

/// The `run` command on an empty place, with the flags given.
fn start(dir: &Path, extra: &[&str]) -> Coordinator {
    let place = place(dir);
    let mut args = vec!["run", &place];
    args.extend(extra);
    Coordinator::start(&args, dir.join("save"))
}

/// Kills the process of a game server, as a crash would end it, and waits until the
/// coordinator has seen it go.
fn kill_server(run: &Coordinator, server: u64) {
    kill(&run.process.game_server(server));
    run.process
        .wait_for(&format!("game server {server} failed"));
}

/// The port of a `quic://` address.
fn port_of(answer: &JoinAnswer) -> u16 {
    let address = &answer.address.0;
    let authority = address
        .strip_prefix("quic://")
        .and_then(|rest| rest.split('/').next())
        .unwrap_or_else(|| panic!("not a QUIC address: {address}"));
    authority.rsplit(':').next().unwrap().parse().unwrap()
}

#[test]
fn game_servers_take_the_lowest_free_ports_of_the_range_and_a_full_range_refuses_the_join() {
    let dir = folder("run", "ports-full");
    let (first, held) = free_ports(2);
    drop(held);
    let range = format!("{first}-{}", first + 1);
    let run = start(&dir, &["--server-ports", &range, "--max-players", "1"]);
    run.process
        .wait_for(&format!("game servers listen on UDP ports {range}"));

    let ada = run.join(1).unwrap();
    let bob = run.join(2).unwrap();
    assert_eq!((port_of(&ada), port_of(&bob)), (first, first + 1));

    // Every port is in use: the join is refused in words a player can be shown, and
    // the coordinator works on.
    let why = run.join(3).unwrap_err();
    assert!(why.contains("the game is full for now"), "{why}");
    assert_eq!(run.servers(), 2);
    assert!(
        run.process.said().contains("every port of"),
        "{}",
        run.process.said()
    );

    // A server that exits gives its port back, and it is bound again at once.
    kill_server(&run, ada.server.0);
    let cid = run.join(3).unwrap();
    assert_eq!(port_of(&cid), first);
    assert_eq!(run.servers(), 2);
    run.process.stop();
}

#[test]
fn a_port_of_the_range_held_by_another_program_is_skipped() {
    let dir = folder("run", "ports-taken");
    let (first, mut held) = free_ports(2);
    // This test holds the first port, as another program would; the second is let go.
    held.truncate(1);
    let range = format!("{first}-{}", first + 1);
    let run = start(&dir, &["--server-ports", &range, "--max-players", "1"]);

    let ada = run.join(1).unwrap();
    assert_eq!(port_of(&ada), first + 1);
    let skipped = run
        .process
        .wait_for(&format!("port {first} is held by another program"));
    assert!(skipped.contains("skipped"), "{skipped}");
    // The only other port is still held: the game is full.
    let why = run.join(2).unwrap_err();
    assert!(why.contains("the game is full for now"), "{why}");

    // Once the other program lets it go, the port set aside is tried again.
    drop(held);
    let bob = run.join(2).unwrap();
    assert_eq!(port_of(&bob), first);
    run.process.stop();
}

#[test]
fn a_range_that_is_malformed_empty_reversed_or_holds_port_0_is_refused_at_startup() {
    let dir = folder("run", "ports-wrong");
    let place = place(&dir);
    for (range, words) in [
        ("50010-50000", "is empty: its first port is above its last"),
        ("0-10", "cannot hold port 0"),
        ("ports", "needs a port or a range of ports"),
        ("", "needs a port or a range of ports"),
    ] {
        let output = server()
            .args(["run", &place, "--server-ports", range, "--save"])
            .arg(dir.join("save"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{range:?}");
        let err = String::from_utf8(output.stderr).unwrap();
        assert!(err.contains(words), "{range:?}: {err}");
        assert!(output.stdout.is_empty(), "it never listened");
    }
}

/// A launched server told to listen on a port another program holds says so to its
/// launcher, which then tries another port.
#[test]
fn a_launched_server_whose_port_is_taken_says_so() {
    let dir = folder("run", "taken");
    let place = place(&dir);
    let (port, _held) = free_ports(1);
    let address = format!("127.0.0.1:{port}");
    let output = server()
        .args([
            "place",
            &place,
            "--launched",
            "--listen",
            &address,
            "--save",
        ])
        .arg(dir.join("save"))
        .stdin(Stdio::piped())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let out = String::from_utf8(output.stdout).unwrap();
    assert_eq!(out.trim(), format!("taken {address}"));
}

/// Every subscription of a game is cancelled by command, beside the running game, only when
/// that is confirmed, and the command fails while one is left. PayPal is never asked: the
/// one left was begun for real money, which a sandbox's settings do not reach.
#[test]
fn all_subscriptions_are_cancelled_only_when_that_is_confirmed() {
    let dir = folder("run", "subscriptions");
    let place = place(&dir);
    let save = dir.join("save");
    let payments = dir.join("payments.toml");
    let text = "provider = \"paypal\"\n\n[paypal]\nmode = \"sandbox\"\nclient-id = \"a\"\n\
                secret = \"b\"\n";
    std::fs::write(&payments, text).unwrap();
    let cancel_all = |more: &[&str]| {
        let mut command = server();
        let command = command.args(["subscriptions", "cancel-all", &place, "--payments"]);
        let command = command.arg(&payments).arg("--save").arg(&save);
        let output = command.args(more).output().unwrap();
        let said = String::from_utf8(output.stderr).unwrap();
        (output.status.code(), said)
    };
    let (code, said) = cancel_all(&[]);
    assert_eq!(code, Some(1));
    assert!(said.contains("has saved nothing here"), "{said}");

    let _game = Coordinator::start(&["run", &place, "--plain-http"], save.clone());
    let now = placewright_ticket::unix_ms();
    let id = |user| SubscriptionId {
        game: GameId(0),
        user,
        item: 7,
    };
    let record = |standing, begun: &str| Subscription {
        unique: "ab".to_owned(),
        name: "Gold club".to_owned(),
        through: "paypal".to_owned(),
        robux: 0,
        amount: Money::new(499, "USD"),
        place: 0,
        made_ms: now,
        begun: Some(begun.to_owned()),
        terms: Some("P-1".to_owned()),
        token: None,
        standing,
        to_cancel: false,
        is_orphan: false,
        failed: false,
        was_paid: true,
        next_ms: None,
        lasts_ms: None,
        heard_ms: now,
        seen_ms: 0,
        payments: Vec::new(),
    };
    let mut store = SqliteDataStore::open_in(&save).unwrap();
    let mut ask = |request| ask_and_wait(&mut store, request).unwrap();
    ask(record(Standing::Active, "I-1").request(&id(42), None, now));
    ask(record(Standing::Pending, "I-2").request(&id(43), None, now));
    let mut stands = |user| match ask(id(user).get()) {
        DataReply::Got(entry) => SubscriptionId::found(entry.as_ref()),
        other => panic!("{other:?}"),
    };
    let before = (stands(42), stands(43));

    let (code, said) = cancel_all(&[]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("1 subscription of 1 player may"), "{said}");
    assert!(said.contains("Nothing is changed"), "{said}");
    assert!(said.contains("nothing is refunded"), "{said}");
    assert_eq!((stands(42), stands(43)), before);

    let (code, said) = cancel_all(&["--yes"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("Cancelled: 0. Not cancelled yet: 1"),
        "{said}"
    );
    assert!(said.contains("user 42, at the provider I-1"), "{said}");
    assert!(said.contains("begun for real money"), "{said}");
    let (left, version) = stands(42);
    let mut left = left.unwrap();
    assert!(left.to_cancel);
    assert_eq!(stands(43).0.unwrap().standing, Standing::Over);

    // It is cancelled on PayPal's own page, and a server has heard of it.
    left.standing = Standing::Cancelled;
    left.to_cancel = false;
    ask_and_wait(&mut store, left.request(&id(42), version, now)).unwrap();
    let (code, said) = cancel_all(&["--yes"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("None is left"), "{said}");
}
