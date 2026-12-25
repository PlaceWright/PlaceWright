//! The `coordinator` and `agent` commands: a coordinator alone, and agents that join
//! it and host its game servers. Every process runs on this machine over loopback.

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use placewright_testkit::process::PATIENCE;
use support::{folder, place, server, Coordinator, Process};

/// A coordinator alone, with the flags given.
fn coordinator(dir: &Path, extra: &[&str]) -> Coordinator {
    let mut args = vec!["coordinator"];
    args.extend(extra);
    Coordinator::start(&args, dir.join("coordinator"))
}

/// Starts an agent of the coordinator with the secret in `secret`.
fn agent(of: &Coordinator, dir: &Path, name: &str, secret: &Path, extra: &[&str]) -> Process {
    let place = place(dir);
    let url = of.url.to_string();
    let key = of.save.join(placewright_http::PUBLIC_FILE);
    let mut args = vec![
        "agent",
        &place,
        "--coordinator",
        &url,
        "--game-key",
        key.to_str().unwrap(),
        "--agent-secret",
        secret.to_str().unwrap(),
    ];
    args.extend(extra);
    Process::start(server().args(&args).arg("--save").arg(dir.join(name)))
}

/// Where the coordinator keeps the agents' secret.
fn secret(coordinator: &Coordinator) -> PathBuf {
    coordinator.save.join("agent-secret")
}

#[test]
fn a_coordinator_alone_takes_logins_and_says_no_machine_can_host_yet() {
    let dir = folder("agents", "alone");
    let coordinator = coordinator(&dir, &[]);
    coordinator
        .process
        .wait_for("the agents' secret is made in");
    assert!(
        !coordinator.process.said().contains(
            std::fs::read_to_string(secret(&coordinator))
                .unwrap()
                .trim()
        ),
        "the secret is never logged"
    );
    let why = coordinator.join(1).unwrap_err();
    assert!(why.contains("no machine can host"), "{why}");
    // The guest logged in before the join was refused: the user is named.
    coordinator
        .process
        .wait_for("cannot join: no machine can host");
    assert_eq!(coordinator.servers(), 0);
    coordinator.process.stop();
}

#[test]
fn an_agent_with_the_wrong_secret_is_refused() {
    let dir = folder("agents", "wrong-secret");
    let coordinator = coordinator(&dir, &[]);
    let wrong = dir.join("wrong-secret");
    std::fs::write(&wrong, format!("{}\n", "ab".repeat(32))).unwrap();
    let mut agent = agent(&coordinator, &dir, "agent", &wrong, &[]);
    let status = agent.exit();
    assert_eq!(status.code(), Some(1), "{}", agent.said());
    assert!(
        agent
            .said()
            .contains("the coordinator refused this agent: it does not hold"),
        "{}",
        agent.said()
    );
    coordinator
        .process
        .wait_for("an agent was refused: it does not hold the agents' secret");
    assert!(coordinator
        .join(1)
        .unwrap_err()
        .contains("no machine can host"));
    coordinator.process.stop();
}

/// The number of the agent a coordinator line names, from `agent <n> joined`.
fn joined(coordinator: &Coordinator, number: u32) {
    coordinator
        .process
        .wait_for(&format!("agent {number} joined"));
}

#[test]
fn players_are_placed_on_servers_of_both_agents_and_a_dead_agents_are_dropped() {
    let dir = folder("agents", "placement");
    let coordinator = coordinator(&dir, &["--max-players", "1", "--agent-timeout", "3"]);
    let secret = secret(&coordinator);
    let first = agent(
        &coordinator,
        &dir,
        "first",
        &secret,
        &["--max-servers", "2"],
    );
    joined(&coordinator, 1);
    first.wait_for("joined the coordinator as agent 1");
    let mut second = agent(
        &coordinator,
        &dir,
        "second",
        &secret,
        &["--max-servers", "2"],
    );
    joined(&coordinator, 2);
    second.wait_for("joined the coordinator as agent 2");

    // A join starts a server on an agent's machine.
    let ada = coordinator.join(1).unwrap();
    first.wait_for(&format!("started game server {} (process", ada.server));
    assert!(
        ada.address.0.starts_with("quic://127.0.0.1:"),
        "{}",
        ada.address
    );
    // The same player is given the same server again.
    assert_eq!(coordinator.join(1).unwrap().server, ada.server);
    // One player to a server: the next goes to a second server, on the agent running
    // the fewest.
    let bob = coordinator.join(2).unwrap();
    assert_ne!(bob.server, ada.server);
    second.wait_for(&format!("started game server {} (process", bob.server));
    // Then the first agent again, as both run one.
    let cid = coordinator.join(3).unwrap();
    first.wait_for(&format!("started game server {} (process", cid.server));
    assert_eq!(coordinator.servers(), 3);

    // The second agent is killed: the coordinator stops hearing from it and drops
    // its server; its server, whose input has ended, stops by itself.
    second.kill();
    coordinator
        .process
        .wait_for("agent 2 has not been heard from in 3 seconds");
    assert_eq!(coordinator.servers(), 2);
    // A new player goes to the agent that is left, which has room for one more.
    // Both its servers are full, so it says the game is full for now.
    let why = coordinator.join(4).unwrap_err();
    assert!(why.contains("the game is full for now"), "{why}");

    // An agent that is stopped stops its servers and tells the coordinator.
    first.stop();
    let started = Instant::now();
    while coordinator.servers() != 0 {
        assert!(
            started.elapsed() < PATIENCE,
            "{}",
            coordinator.process.said()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    coordinator.process.stop();
}
