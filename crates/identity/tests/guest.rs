//! Guest login: the identity role's challenges, the check of a guest's proof, the
//! user records it keeps in a SQLite file, and the whole request and answer as bytes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use placewright_identity::{Clock, GuestIdentity, CHALLENGE_LIFETIME_MS, MAX_WAITING};
use placewright_login::wire::refusal;
use placewright_login::{
    challenge_request, join_request, read_challenge, read_joined, serve, FromCoordinator, GuestKey,
    ToCoordinator, LOGIN_PURPOSE,
};
use placewright_roles::{
    Challenge, Coordinator, GameId, GuestProof, GuestPublicKey, Identity, InProcessCoordinator,
    InProcessLauncher, Login, LoginError, LoginRefusal, MemoryUserRecords, PlaceId, RunningServer,
    ServerAddress, UserId, UserRecords, BUILD_ID,
};
use placewright_store::SqliteUserRecords;
use placewright_ticket::TicketSigner;
use placewright_transport::{decode, encode};

const GAME: GameId = GameId(12);
const PLACE: PlaceId = PlaceId(1);

/// A clock the test moves, and a way to make readers of it.
fn clock() -> (Arc<AtomicU64>, impl Fn() -> Clock) {
    let time = Arc::new(AtomicU64::new(1_000_000));
    let reads = Arc::clone(&time);
    let make = move || -> Clock {
        let time = Arc::clone(&reads);
        Box::new(move || time.load(Ordering::Relaxed))
    };
    (time, make)
}

fn key(byte: u8) -> GuestKey {
    GuestKey::from_seed(&[byte; 32])
}

/// A folder of its own under the target folder, empty.
fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("identity")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn identity_on(records: impl UserRecords + 'static) -> GuestIdentity {
    let (_, make) = clock();
    GuestIdentity::new(Box::new(records), make())
}

/// Logs the key in to the game: a challenge, then its proof.
fn log_in(identity: &mut GuestIdentity, key: &GuestKey) -> Result<UserId, LoginError> {
    let challenge = identity.challenge(GAME)?;
    let user = identity.login(&key.login(GAME, &challenge))?;
    Ok(user.user)
}

#[test]
fn the_same_key_is_the_same_user_after_a_restart_and_another_key_is_not() {
    let folder = folder("restart");
    let (ada, bob) = (key(1), key(2));
    let (first, other) = {
        let mut identity = identity_on(SqliteUserRecords::open_in(&folder).unwrap());
        let first = log_in(&mut identity, &ada).unwrap();
        let other = log_in(&mut identity, &bob).unwrap();
        assert_eq!(log_in(&mut identity, &ada).unwrap(), first);
        (first, other)
    };
    assert_ne!(first, other);
    assert!(first.0 > 0 && other.0 > 0, "user ids are positive");

    // The service starts again on the same file.
    let mut identity = identity_on(SqliteUserRecords::open_in(&folder).unwrap());
    assert_eq!(log_in(&mut identity, &bob).unwrap(), other);
    let challenge = identity.challenge(GAME).unwrap();
    let record = identity.login(&ada.login(GAME, &challenge)).unwrap();
    assert_eq!(record.user, first);
    assert_eq!(record.name, format!("Guest{first}"));
    assert_eq!(record.display_name, record.name);
}

#[test]
fn ids_are_never_given_twice() {
    let folder = folder("many");
    let mut records = SqliteUserRecords::open_in(&folder).unwrap();
    let mut memory = MemoryUserRecords::new();
    let credential = |n: u32| {
        let mut bytes = [0; 32];
        bytes[..4].copy_from_slice(&n.to_le_bytes());
        placewright_roles::Credential::GuestKey(GuestPublicKey(bytes))
    };
    for n in 0..300 {
        let user = records.user_for(&credential(n)).unwrap().user;
        assert_eq!(user, UserId(i64::from(n) + 1));
        assert_eq!(memory.user_for(&credential(n)).unwrap().user, user);
    }
    drop(records);
    let mut records = SqliteUserRecords::open_in(&folder).unwrap();
    assert_eq!(records.user_for(&credential(7)).unwrap().user, UserId(8));
    assert_eq!(
        records.user_for(&credential(300)).unwrap().user,
        UserId(301)
    );
}

#[test]
fn a_replayed_answer_is_refused() {
    let mut identity = identity_on(MemoryUserRecords::new());
    let challenge = identity.challenge(GAME).unwrap();
    let login = key(1).login(GAME, &challenge);
    assert!(identity.login(&login).is_ok());
    assert_eq!(
        identity.login(&login),
        Err(LoginError::Refused(LoginRefusal::UnknownChallenge))
    );
    // A challenge nobody gave out is refused the same way.
    let made_up = key(1).login(GAME, &Challenge([9; 32]));
    assert_eq!(
        identity.login(&made_up),
        Err(LoginError::Refused(LoginRefusal::UnknownChallenge))
    );
}

#[test]
fn an_expired_challenge_is_refused() {
    let (time, make) = clock();
    let mut identity = GuestIdentity::new(Box::new(MemoryUserRecords::new()), make());
    let late = identity.challenge(GAME).unwrap();
    let in_time = identity.challenge(GAME).unwrap();
    time.fetch_add(CHALLENGE_LIFETIME_MS - 1, Ordering::Relaxed);
    assert!(identity.login(&key(1).login(GAME, &in_time)).is_ok());
    time.fetch_add(1, Ordering::Relaxed);
    assert_eq!(
        identity.login(&key(1).login(GAME, &late)),
        Err(LoginError::Refused(LoginRefusal::ChallengeExpired))
    );
    // Expired challenges are forgotten when the next is given out.
    identity.challenge(GAME).unwrap();
    assert_eq!(identity.waiting(), 1);
}

#[test]
fn a_signature_for_another_game_or_purpose_is_refused() {
    let mut identity = identity_on(MemoryUserRecords::new());
    let ada = key(1);
    let challenge = identity.challenge(GAME).unwrap();
    assert_eq!(
        identity.login(&ada.login(GameId(13), &challenge)),
        Err(LoginError::Refused(LoginRefusal::WrongGame))
    );
    // The proof names the right game but the signature is of another.
    let challenge = identity.challenge(GAME).unwrap();
    let signed_elsewhere = GuestProof {
        game: GAME,
        ..ada.prove(GameId(13), &challenge)
    };
    assert_eq!(
        identity.login(&Login::Guest(signed_elsewhere)),
        Err(LoginError::Refused(LoginRefusal::BadSignature))
    );
    let challenge = identity.challenge(GAME).unwrap();
    let other_purpose = ada.prove_for("placewright something else 1", GAME, &challenge);
    assert_ne!(LOGIN_PURPOSE, "placewright something else 1");
    assert_eq!(
        identity.login(&Login::Guest(other_purpose)),
        Err(LoginError::Refused(LoginRefusal::BadSignature))
    );
}

#[test]
fn an_answer_signed_by_another_key_is_refused() {
    let mut identity = identity_on(MemoryUserRecords::new());
    let challenge = identity.challenge(GAME).unwrap();
    let mallory = key(2).prove(GAME, &challenge);
    // Mallory signs, but claims Ada's key.
    let claimed = GuestProof {
        key: key(1).public(),
        ..mallory
    };
    assert_eq!(
        identity.login(&Login::Guest(claimed)),
        Err(LoginError::Refused(LoginRefusal::BadSignature))
    );
}

#[test]
fn a_malformed_key_or_signature_is_refused_without_a_panic() {
    let mut identity = identity_on(MemoryUserRecords::new());
    let mut bad_point = [0; 32];
    bad_point[0] = 2;
    let mut weak = [0; 32];
    weak[0] = 1;
    for public in [bad_point, weak, [0xff; 32]] {
        let challenge = identity.challenge(GAME).unwrap();
        let proof = GuestProof {
            key: GuestPublicKey(public),
            ..key(1).prove(GAME, &challenge)
        };
        let refused = identity.login(&Login::Guest(proof));
        assert!(
            matches!(
                refused,
                Err(LoginError::Refused(
                    LoginRefusal::BadKey | LoginRefusal::BadSignature
                ))
            ),
            "{refused:?}"
        );
    }
    for signature in [[0; 64], [0xff; 64]] {
        let challenge = identity.challenge(GAME).unwrap();
        let proof = GuestProof {
            signature,
            ..key(1).prove(GAME, &challenge)
        };
        assert_eq!(
            identity.login(&Login::Guest(proof)),
            Err(LoginError::Refused(LoginRefusal::BadSignature))
        );
    }
}

#[test]
fn a_local_login_is_not_taken_and_waiting_challenges_are_bounded() {
    let mut identity = identity_on(MemoryUserRecords::new());
    assert_eq!(identity.login(&Login::Local), Err(LoginError::Unsupported));
    for _ in 0..MAX_WAITING {
        identity.challenge(GAME).unwrap();
    }
    assert_eq!(
        identity.challenge(GAME),
        Err(LoginError::Refused(LoginRefusal::Busy))
    );
}

/// A server that runs until it is stopped and is never connected to.
struct Idle(ServerAddress, bool);

impl RunningServer for Idle {
    fn address(&self) -> ServerAddress {
        self.0.clone()
    }
    fn stop(&mut self) {
        self.1 = true;
    }
    fn exited(&mut self) -> Option<Result<(), String>> {
        self.1.then_some(Ok(()))
    }
}

/// A coordinator with one place and a launcher whose servers do nothing, counting
/// how many it starts.
fn coordinator() -> (InProcessCoordinator, Arc<AtomicU64>) {
    let (_, make) = clock();
    let signer = TicketSigner::from_seed([4; 32], make());
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    let started = Arc::new(AtomicU64::new(0));
    let count = Arc::clone(&started);
    coordinator.add_launcher(Box::new(InProcessLauncher::new(move |spec| {
        count.fetch_add(1, Ordering::Relaxed);
        let address = ServerAddress(format!("idle:{}", spec.server));
        Ok(Box::new(Idle(address, false)) as Box<dyn RunningServer>)
    })));
    coordinator.add_place(GAME, PLACE, 10);
    (coordinator, started)
}

/// The client's side as bytes, the coordinator's as [`serve`]: what an HTTPS request
/// and its answer carry.
fn join_over_bytes(
    identity: &mut GuestIdentity,
    coordinator: &mut InProcessCoordinator,
    key: &GuestKey,
) -> Result<UserId, String> {
    let answer = serve(identity, coordinator, &challenge_request(GAME));
    let challenge = read_challenge(&answer)?;
    let answer = serve(
        identity,
        coordinator,
        &join_request(key, GAME, PLACE, &challenge),
    );
    let (joined, user) = read_joined(&answer)?;
    assert!(!joined.ticket.0.is_empty());
    assert_eq!(coordinator.servers(GAME)[0].server, joined.server);
    Ok(user.user)
}

#[test]
fn a_guest_joins_through_the_bytes_and_is_the_same_user_after_a_restart() {
    let folder = folder("over-bytes");
    let ada = key(1);
    let first = {
        let mut identity = identity_on(SqliteUserRecords::open_in(&folder).unwrap());
        let (mut coordinator, started) = coordinator();
        let first = join_over_bytes(&mut identity, &mut coordinator, &ada).unwrap();
        assert_eq!(started.load(Ordering::Relaxed), 1);
        let other = join_over_bytes(&mut identity, &mut coordinator, &key(2)).unwrap();
        assert_ne!(other, first);
        first
    };
    let mut identity = identity_on(SqliteUserRecords::open_in(&folder).unwrap());
    let (mut coordinator, _) = coordinator();
    assert_eq!(
        join_over_bytes(&mut identity, &mut coordinator, &ada).unwrap(),
        first
    );
}

/// Sends a request as bytes and expects a refusal with the code.
fn refused(
    identity: &mut GuestIdentity,
    coordinator: &mut InProcessCoordinator,
    request: &[u8],
    code: u32,
) -> String {
    let answer = serve(identity, coordinator, request);
    match decode::<FromCoordinator>(&answer).unwrap() {
        FromCoordinator::Refused {
            code: found,
            message,
        } => {
            assert_eq!(found, code, "{message}");
            message
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn another_build_is_refused_before_a_login_or_a_server() {
    let mut identity = identity_on(MemoryUserRecords::new());
    let (mut coordinator, started) = coordinator();
    let challenge = ToCoordinator::Challenge {
        build: "old-build".to_owned(),
        game: GAME,
    };
    let message = refused(
        &mut identity,
        &mut coordinator,
        &encode(&challenge).unwrap(),
        refusal::WRONG_BUILD,
    );
    assert!(message.contains("build old-build"), "{message}");
    assert!(message.contains(&format!("build {BUILD_ID}")), "{message}");
    assert!(message.contains("Get the current version"), "{message}");
    assert_eq!(identity.waiting(), 0, "no challenge was given out");

    let good = identity.challenge(GAME).unwrap();
    let join = ToCoordinator::Join {
        build: "old-build".to_owned(),
        game: GAME,
        place: PLACE,
        proof: key(1).prove(GAME, &good),
    };
    let message = refused(
        &mut identity,
        &mut coordinator,
        &encode(&join).unwrap(),
        refusal::WRONG_BUILD,
    );
    assert!(message.contains("Get the current version"), "{message}");
    assert_eq!(started.load(Ordering::Relaxed), 0, "no server was started");
    assert_eq!(identity.waiting(), 1, "the challenge was not spent");
    // The client turns the answer into the same words.
    let answer = serve(&mut identity, &mut coordinator, &encode(&join).unwrap());
    assert_eq!(read_joined(&answer).unwrap_err(), message);
}

#[test]
fn a_request_this_build_cannot_read_is_refused_as_another_build() {
    let mut identity = identity_on(MemoryUserRecords::new());
    let (mut coordinator, started) = coordinator();
    let good = encode(&ToCoordinator::Challenge {
        build: BUILD_ID.to_owned(),
        game: GAME,
    })
    .unwrap();
    // An older layout: a join with the game and place but no build id in front.
    let mut older = vec![1u8, 2];
    let payload = [GAME.0.to_le_bytes(), PLACE.0.to_le_bytes()].concat();
    older.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    older.extend_from_slice(&payload);
    let checksum = crc32(&older);
    older.extend_from_slice(&checksum.to_le_bytes());
    let mut other_version = good.clone();
    other_version[0] = 9;
    for request in [older, other_version, vec![], b"GET / HTTP/1.1".to_vec()] {
        let message = refused(
            &mut identity,
            &mut coordinator,
            &request,
            refusal::WRONG_BUILD,
        );
        assert!(message.contains("different version"), "{message}");
    }
    assert_eq!(started.load(Ordering::Relaxed), 0);
    // And a good request is still answered.
    let answer = serve(&mut identity, &mut coordinator, &good);
    assert!(read_challenge(&answer).is_ok());
}

#[test]
fn a_bad_login_is_refused_with_the_login_code() {
    let mut identity = identity_on(MemoryUserRecords::new());
    let (mut coordinator, started) = coordinator();
    let request = join_request(&key(1), GAME, PLACE, &Challenge([3; 32]));
    let message = refused(&mut identity, &mut coordinator, &request, refusal::LOGIN);
    assert!(message.contains("challenge"), "{message}");
    // A place the coordinator does not know is the join's refusal.
    let challenge = identity.challenge(GAME).unwrap();
    let request = join_request(&key(1), GAME, PlaceId(99), &challenge);
    refused(&mut identity, &mut coordinator, &request, refusal::JOIN);
    assert_eq!(started.load(Ordering::Relaxed), 0);
}

/// CRC-32 (IEEE), as the frame's checksum is.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
