//! Joining with a ticket, leaving, and the game server on a thread of its own.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use placewright_replication::{close, ToServer};
use placewright_roles::{
    Exit, InProcessLauncher, Launcher, ServerAddress, ServerNotice, ServerReport, ServerSpec,
    TicketKey,
};
use placewright_testkit::links::{CountReceived, Counts};
use placewright_ticket::TICKET_LIFETIME_MS;
use placewright_transport::MessageConnection;

use super::*;
use crate::host::{ServerThread, Turns};
use crate::session::roles::{self, Roles, ServerSetup};

/// The next player told of as gone, past those told of as come.
pub(super) fn next_left(told: &mpsc::Receiver<ServerNotice>) -> Option<ServerNotice> {
    told.try_iter()
        .find(|notice| !matches!(notice, ServerNotice::Joined { .. }))
}

/// A server with a [`door`] whose word of who came and left goes to the returned channel, and
/// a client connected to it.
fn connected() -> (GameServer, Client, mpsc::Receiver<ServerNotice>) {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let (tell, told) = mpsc::channel();
    let door = Door {
        max_players: None,
        // A test may not listen.
        notices: Box::new(move |notice| drop(tell.send(notice.clone()))),
        ..door()
    };
    let server =
        GameServer::start(place(), Box::new(listener), door, stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    (server, client, told)
}

/// Joins with the ticket and gives the server a turn. Returns what the client made of
/// the answer.
fn join_with(server: &mut GameServer, client: &mut Client, ticket: &Ticket) -> Result<(), String> {
    client.join(ticket).unwrap();
    server.pump_steps(0);
    client.receive()
}

/// Joins with the ticket and expects the server to refuse it with the code.
fn refused(ticket: &Ticket, code: u32) -> String {
    let (mut server, mut client, _) = connected();
    let error = join_with(&mut server, &mut client, ticket).unwrap_err();
    assert!(client.local_player().is_none());
    assert!(error.contains("refused the join"), "{error}");
    assert!(error.contains(&format!("(code {code})")), "{error}");
    let model = server.runtime().model().borrow();
    let players = model.children(model.service("Players").unwrap()).unwrap();
    assert!(players.is_empty(), "nobody was let in");
    error
}

#[test]
fn a_good_ticket_admits_the_user_it_names() {
    let (mut server, mut client, _) = connected();
    let ada = user();
    join_with(&mut server, &mut client, &ticket(&ada)).unwrap();
    let player = client.local_player().expect("the server named a player");
    let model = client.runtime.model().borrow();
    assert_eq!(model.get(player, "Name"), Ok(Value::string("Ada")));
    assert_eq!(model.get(player, "DisplayName"), Ok(Value::string("Ada L")));
    assert_eq!(model.get(player, "UserId"), Ok(Value::Int(42)));
}

#[test]
fn a_missing_ticket_is_refused() {
    let error = refused(&Ticket::default(), close::TICKET_MISSING);
    assert!(error.contains("no ticket"), "{error}");
}

#[test]
fn an_unreadable_ticket_is_refused() {
    refused(&Ticket(vec![1, 2, 3]), close::TICKET_MALFORMED);
}

#[test]
fn an_altered_ticket_is_refused() {
    let mut altered = ticket(&user());
    // The user id: the ticket now names someone else.
    altered.0[1 + 3 * 8] ^= 0x01;
    let error = refused(&altered, close::TICKET_ALTERED);
    assert!(error.contains("signature"), "{error}");
}

#[test]
fn an_expired_ticket_is_refused() {
    let mut early = TicketSigner::from_seed(SEED, clock_at(NOW - TICKET_LIFETIME_MS));
    let error = refused(&early.issue(&seat(&user())), close::TICKET_EXPIRED);
    assert!(error.contains("expired"), "{error}");
    // One a moment younger still admits.
    let mut later = TicketSigner::from_seed(SEED, clock_at(NOW - TICKET_LIFETIME_MS + 1));
    let (mut server, mut client, _) = connected();
    join_with(&mut server, &mut client, &later.issue(&seat(&user()))).unwrap();
    assert!(client.local_player().is_some());
}

#[test]
fn a_ticket_for_another_game_place_or_server_is_refused() {
    for elsewhere in [
        Seat {
            game: GameId(1),
            ..seat(&user())
        },
        Seat {
            place: PlaceId(1),
            ..seat(&user())
        },
        Seat {
            server: ServerId(1),
            ..seat(&user())
        },
    ] {
        let ticket = SIGNER.with(|signer| signer.borrow_mut().issue(&elsewhere));
        refused(&ticket, close::TICKET_ELSEWHERE);
    }
}

#[test]
fn a_ticket_from_another_coordinator_is_refused() {
    let mut stranger = TicketSigner::from_seed([6; 32], clock_at(NOW));
    refused(&stranger.issue(&seat(&user())), close::TICKET_ALTERED);
}

#[test]
fn a_ticket_admits_one_connection() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place(), Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let once = ticket(&user());
    let mut clients = Vec::new();
    for _ in 0..2 {
        let connection = network.connect("game").unwrap();
        let client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
        clients.push(client);
    }
    join_with(&mut server, &mut clients[0], &once).unwrap();
    let error = join_with(&mut server, &mut clients[1], &once).unwrap_err();
    assert!(
        error.contains(&format!("(code {})", close::TICKET_USED)),
        "{error}"
    );
    assert!(clients[0].local_player().is_some());
    // The first is still in.
    server.pump_steps(1);
    clients[0].receive().unwrap();
}

#[test]
fn a_client_that_goes_is_told_to_the_coordinator_once() {
    let (mut server, mut client, told) = connected();
    join_with(&mut server, &mut client, &ticket(&user())).unwrap();
    let came = ServerNotice::Joined {
        game: GAME,
        server: SERVER,
        user: UserId(42),
    };
    assert_eq!(told.try_iter().collect::<Vec<_>>(), [came]);
    drop(client);
    server.pump_steps(1);
    assert_eq!(
        next_left(&told),
        Some(ServerNotice::Left {
            game: GAME,
            server: SERVER,
            user: UserId(42),
        })
    );
    server.pump_steps(1);
    assert_eq!(next_left(&told), None);
    let model = server.runtime().model().borrow();
    let players = model.children(model.service("Players").unwrap()).unwrap();
    assert!(players.is_empty());
}

#[test]
fn a_user_who_joins_again_takes_the_place_of_the_first_connection() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let (tell, told) = mpsc::channel();
    let door = Door {
        max_players: None,
        notices: Box::new(move |notice| tell.send(notice.clone()).unwrap()),
        ..door()
    };
    let mut server =
        GameServer::start(place(), Box::new(listener), door, stores(), quiet, || 0.0).unwrap();
    let mut join = || {
        let connection = network.connect("game").unwrap();
        let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
        join_with(&mut server, &mut client, &ticket(&user())).unwrap();
        client
    };
    let mut first = join();
    let mut second = join();

    // The first is told why, in words for the player alone.
    let error = first.receive().unwrap_err();
    assert_eq!(error, crate::server::JOINED_ELSEWHERE_REASON);
    drop(first);
    server.pump_steps(1);
    second.receive().unwrap();
    {
        let model = server.runtime().model().borrow();
        let players = model.children(model.service("Players").unwrap()).unwrap();
        assert_eq!(players.len(), 1, "the user is in the server once");
    }
    // The user still has the seat, so the coordinator hears nothing until the second
    // goes.
    assert_eq!(next_left(&told), None);
    drop(second);
    server.pump_steps(1);
    assert_eq!(
        next_left(&told),
        Some(ServerNotice::Left {
            game: GAME,
            server: SERVER,
            user: UserId(42),
        })
    );
    assert_eq!(next_left(&told), None);
}

#[test]
fn a_refused_client_is_not_told_as_leaving() {
    let (mut server, mut client, told) = connected();
    join_with(&mut server, &mut client, &Ticket::default()).unwrap_err();
    drop(client);
    server.pump_steps(1);
    assert_eq!(next_left(&told), None);
}

/// A server thread's turns, for the launcher's view of them.
struct Panics {
    turns: u32,
}

impl Turns for Panics {
    fn turn(&mut self) -> f64 {
        self.turns += 1;
        assert!(self.turns < 3, "the server fell over");
        0.001
    }
}

/// Where the answers go to a server that asks its coordinator nothing.
fn unanswered() -> mpsc::Sender<(u64, placewright_roles::ServerReply)> {
    mpsc::channel().0
}

struct Idles;

impl Turns for Idles {
    fn turn(&mut self) -> f64 {
        0.001
    }
}

fn spec() -> ServerSpec {
    ServerSpec {
        game: GAME,
        place: PLACE,
        server: SERVER,
        ticket_key: TicketKey([0; 32]),
        max_players: 50,
        job: "job".to_owned(),
        private_server: None,
    }
}

/// Polls the launcher until it reports an exit, for up to five seconds.
fn exit_of(launcher: &mut InProcessLauncher) -> Vec<ServerReport> {
    let started = Instant::now();
    while started.elapsed().as_secs() < 5 {
        let reports = launcher.poll().unwrap();
        if !reports.is_empty() {
            return reports;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the server thread did not exit");
}

#[test]
fn a_server_thread_that_panics_is_reported_as_failed() {
    let mut launcher = InProcessLauncher::new(|_| {
        let address = ServerAddress("panics".to_owned());
        let thread = ServerThread::spawn(address, unanswered(), || Ok(Panics { turns: 0 }))?;
        Ok(Box::new(thread))
    });
    launcher.start(&spec()).unwrap();
    let reports = exit_of(&mut launcher);
    let Exit::Failed(error) = &reports[0].exit else {
        panic!("{reports:?}");
    };
    assert!(error.contains("panicked: the server fell over"), "{error}");
}

#[test]
fn a_server_thread_that_cannot_start_or_panics_starting_is_an_error_of_start() {
    let error = ServerThread::spawn(ServerAddress("x".to_owned()), unanswered(), || {
        Err::<Idles, _>("no place".to_owned())
    })
    .err();
    assert_eq!(error.as_deref(), Some("no place"));
    let error = ServerThread::spawn(
        ServerAddress("x".to_owned()),
        unanswered(),
        || -> Result<Idles, String> { panic!("at once") },
    )
    .err()
    .unwrap();
    assert!(error.contains("panicked: at once"), "{error}");
}

#[test]
fn a_stopped_server_thread_is_reported_as_stopped() {
    let mut launcher = InProcessLauncher::new(|_| {
        let thread = ServerThread::spawn(ServerAddress("idles".to_owned()), unanswered(), || {
            Ok(Idles)
        })?;
        Ok(Box::new(thread))
    });
    launcher.start(&spec()).unwrap();
    assert!(launcher.poll().unwrap().is_empty());
    launcher.stop(GAME, SERVER).unwrap();
    assert_eq!(exit_of(&mut launcher)[0].exit, Exit::Stopped);
}

/// A place file of a few lines, and a save folder, under `target/`, for one test.
pub(super) fn files(name: &str) -> (String, PathBuf) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-files")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let place = folder.join("place.rbxlx");
    std::fs::write(
        &place,
        r#"<roblox version="4">
  <Item class="Workspace" referent="RBX1">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
  <Item class="Players" referent="RBX2">
    <Properties><string name="Name">Players</string></Properties>
  </Item>
</roblox>"#,
    )
    .unwrap();
    (place.to_string_lossy().into_owned(), folder.join("save"))
}

/// The whole path as the player takes it: the coordinator answers a join with a
/// ticket, the launcher starts the server on its own thread, the client is let in;
/// when the client goes, the server tells the coordinator, which has the launcher
/// stop the server, whose exit comes back to it.
#[test]
fn a_join_through_the_roles_and_a_clean_leave() {
    let (place, save) = files("join-and-leave");
    let failed = Arc::new(AtomicBool::new(false));
    let setup = ServerSetup {
        places: roles::Places::of(None),
        place: roles::PlaceFrom::Source(source(&place), None),
        scripts: vec![("hello".to_owned(), "print('hello')".to_owned())],
        sells: Default::default(),
        outside: Default::default(),
        failed: Arc::clone(&failed),
        lag: Duration::ZERO,
    };
    let mut roles = Roles::single_player(setup, &save).unwrap();
    roles.coordinator.ask_join(roles::GAME, roles::PLACE);
    // The coordinator answers on its own thread.
    let asked = Instant::now();
    let answered = loop {
        if let Some(answered) = roles.coordinator.poll_join() {
            break answered;
        }
        assert!(
            asked.elapsed().as_secs() < 10,
            "the join was never answered"
        );
        std::thread::sleep(Duration::from_millis(2));
    };
    let (answer, user) = answered.unwrap();
    assert_eq!(
        user.name, "Player",
        "alone, the player is the fixed local user"
    );
    assert!(
        save.join("data.sqlite").exists(),
        "the server opened its store"
    );

    // A connection with no ticket is turned away; the real ticket is let in.
    let mut stray = {
        let connection = roles.connector.connect(&answer.address.0).unwrap();
        Client::new(connection, quiet, || 0.0).unwrap()
    };
    stray.join(&Ticket::default()).unwrap();
    let connection = roles.connector.connect(&answer.address.0).unwrap();
    let mut client = Client::new(connection, quiet, || 0.0).unwrap();
    client.join(&answer.ticket).unwrap();
    let started = Instant::now();
    while client.local_player().is_none() && started.elapsed().as_secs() < 5 {
        client.receive().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
    let player = client.local_player().expect("the server let the player in");
    let name = client.runtime.model().borrow().get(player, "Name");
    assert_eq!(name, Ok(Value::string("Player")));
    let refusal = loop {
        if let Err(error) = stray.receive() {
            break error;
        }
        assert!(started.elapsed().as_secs() < 5, "the stray was not refused");
        std::thread::sleep(Duration::from_millis(2));
    };
    assert!(refusal.contains("no ticket"), "{refusal}");

    drop(client);
    let left = Instant::now();
    crate::session::leave::leave(
        &mut *roles.coordinator,
        roles::GAME,
        answer.server,
        user.user,
    )
    .expect("the server was stopped and its exit heard");
    assert!(left.elapsed().as_secs() < 2, "{:?}", left.elapsed());
    assert!(!failed.load(Ordering::Relaxed));
    drop(roles);
    let _ = std::fs::remove_dir_all(save.parent().unwrap());
}

/// A server, and a bare connection to it that sends what the test says.
fn bare() -> (GameServer, LoopbackConnection) {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let server =
        GameServer::start(place(), Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    (server, network.connect("game").unwrap())
}

/// The code and reason the server closed the connection with, after a turn.
fn closed_by(server: &mut GameServer, connection: &LoopbackConnection) -> (u32, String) {
    server.pump_steps(0);
    let ConnectionState::Closed(info) = connection.state() else {
        panic!("the server did not close the connection");
    };
    let model = server.runtime().model().borrow();
    let players = model.children(model.service("Players").unwrap()).unwrap();
    assert!(players.is_empty(), "nobody was let in");
    (info.code, info.reason)
}

#[test]
fn a_client_of_another_build_is_refused_with_words_for_the_player() {
    let (mut server, mut client, _) = connected();
    client.join_as_build("old-build", &ticket(&user())).unwrap();
    server.pump_steps(0);
    let error = client.receive().unwrap_err();
    assert!(client.local_player().is_none());
    assert_eq!(
        error,
        placewright_roles::build::wrong_build("old-build", placewright_roles::BUILD_ID)
    );
    assert!(error.contains("Get the current version"), "{error}");

    let (mut server, mut connection) = bare();
    let join = ToServer::Join {
        build_id: "old-build".to_owned(),
        ticket: ticket(&user()).0,
        data: Vec::new(),
        locale: String::new(),
        platform: 0,
    };
    connection.send_message(Channel::Reliable, &join).unwrap();
    let (code, reason) = closed_by(&mut server, &connection);
    assert_eq!(code, close::BUILD_MISMATCH);
    assert_eq!(reason, error);
}

/// `Join` as it was before it carried a build id: the ticket alone.
struct OldJoin(Vec<u8>);

impl placewright_transport::Message for OldJoin {
    fn kind(&self) -> u8 {
        1
    }
    fn encode_payload(&self, out: &mut placewright_transport::Writer) {
        out.bytes(&self.0);
    }
    fn decode_payload(
        _: u8,
        _: &mut placewright_transport::Reader<'_>,
    ) -> Result<Self, placewright_transport::FrameError> {
        unreachable!("only sent")
    }
}

#[test]
fn a_join_without_a_build_id_is_refused_and_not_misread() {
    for ticket in [ticket(&user()).0, Vec::new(), b"old-build".to_vec()] {
        let (mut server, mut connection) = bare();
        connection
            .send_message(Channel::Reliable, &OldJoin(ticket))
            .unwrap();
        let (code, reason) = closed_by(&mut server, &connection);
        assert_eq!(code, close::BUILD_MISMATCH);
        assert!(reason.contains("different version"), "{reason}");
    }
    // A frame of another protocol version is the same.
    let (mut server, mut connection) = bare();
    let mut frame = placewright_transport::encode(&ToServer::Join {
        build_id: placewright_roles::BUILD_ID.to_owned(),
        ticket: ticket(&user()).0,
        data: Vec::new(),
        locale: String::new(),
        platform: 0,
    })
    .unwrap();
    frame[0] = 2;
    connection.send(Channel::Reliable, &frame).unwrap();
    assert_eq!(closed_by(&mut server, &connection).0, close::BUILD_MISMATCH);
}

#[test]
fn an_unreadable_message_after_joining_is_only_dropped() {
    let (mut server, mut connection) = bare();
    let join = ToServer::Join {
        build_id: placewright_roles::BUILD_ID.to_owned(),
        ticket: ticket(&user()).0,
        data: Vec::new(),
        locale: String::new(),
        platform: 0,
    };
    connection.send_message(Channel::Reliable, &join).unwrap();
    server.pump_steps(0);
    connection.send(Channel::Reliable, &[1, 2, 3]).unwrap();
    server.pump_steps(0);
    assert!(
        !connection.is_closed(),
        "a joined client is not turned away"
    );
}

/// A join as the game's own client sends it, of a user.
fn join_of(user: &User) -> ToServer {
    ToServer::Join {
        build_id: placewright_roles::BUILD_ID.to_owned(),
        ticket: ticket(user).0,
        data: Vec::new(),
        locale: String::new(),
        platform: 0,
    }
}

#[test]
fn a_client_that_goes_on_sending_what_cannot_be_read_is_let_go() {
    let (mut server, mut connection) = bare();
    connection
        .send_message(Channel::Reliable, &join_of(&user()))
        .unwrap();
    for _ in 0..32 {
        connection.send(Channel::Unreliable, &[1, 2, 3]).unwrap();
    }
    server.pump_steps(0);
    server.pump_steps(0);
    assert!(!connection.is_closed(), "a few are only dropped");
    connection.send(Channel::Reliable, &[1, 2, 3]).unwrap();
    let (code, reason) = closed_by(&mut server, &connection);
    assert_eq!(code, placewright_transport::close::PROTOCOL);
    assert!(reason.contains("could not read"), "{reason}");
}

/// A place comes whole, and one that has no time to take it in at once does so over frames.
#[test]
fn a_place_is_taken_in_over_frames() {
    let everything = |client: &Client| -> Vec<String> {
        let model = client.runtime.model().borrow();
        let all = model.descendants(model.root()).unwrap();
        all.into_iter()
            .map(|id| model.full_name(id).unwrap())
            .collect()
    };
    let (_server, at_once) = joined(place());

    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let (mut server, _) = serve(place(), Box::new(listener), door());
    let connection = network.connect("game").unwrap();
    // A clock that moves on 5 ms each time it is read.
    let now = std::cell::Cell::new(0.0);
    let clock = move || {
        now.set(now.get() + 0.005);
        now.get()
    };
    let mut client = Client::new(Box::new(connection), quiet, clock).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    let mut frames = 0;
    let mut had = 0;
    while client.local_player().is_none() {
        client.receive().unwrap();
        let has = everything(&client).len();
        assert!(has >= had);
        had = has;
        frames += 1;
        assert!(frames < 10_000, "it is never let in");
    }
    assert!(frames > 3, "{frames}");
    client.receive().unwrap();
    assert_eq!(everything(&client), everything(&at_once));
}

/// A listener whose first connection counts what the server takes of it.
struct Counting {
    inner: placewright_transport::LoopbackListener,
    counts: Option<Counts>,
}

impl Listener for Counting {
    fn address(&self) -> &str {
        self.inner.address()
    }

    fn accept(&mut self) -> Option<Box<dyn Connection>> {
        let inner = self.inner.accept_loopback()?;
        Some(match self.counts.take() {
            Some(counts) => Box::new(CountReceived { inner, counts }),
            None => Box::new(inner),
        })
    }
}

#[test]
fn a_client_that_floods_has_its_share_of_a_turn_and_the_others_have_theirs() {
    let network = LoopbackNetwork::new();
    let counts = Counts::default();
    let listener = Counting {
        inner: network.listen("game").unwrap(),
        counts: Some(Rc::clone(&counts)),
    };
    let (mut server, _) = serve(place(), Box::new(listener), door());
    let mut flooding = network.connect("game").unwrap();
    let join = ToServer::Join {
        build_id: placewright_roles::BUILD_ID.to_owned(),
        ticket: ticket(&user()).0,
        data: Vec::new(),
        locale: String::new(),
        platform: 0,
    };
    flooding.send_message(Channel::Reliable, &join).unwrap();
    server.pump_steps(0);
    assert!(!flooding.is_closed());

    let message = ToServer::LowMemory(true);
    let size = placewright_transport::encode(&message).unwrap().len() as u64;
    *counts.borrow_mut() = (0, 0, 0);
    // A second join is passed over, whatever it has.
    let ignored = placewright_transport::encode(&ToServer::Join {
        build_id: String::new(),
        ticket: Vec::new(),
        data: vec![0; 1000],
        locale: String::new(),
        platform: 0,
    })
    .unwrap();
    for _ in 0..5000 {
        flooding.send_message(Channel::Reliable, &message).unwrap();
        flooding.send(Channel::Unreliable, &ignored).unwrap();
    }
    // Another is let in in the same turn.
    let (mut client, _) = visitor(Box::new(network.connect("game").unwrap()));
    let other = User {
        name: "Bea".to_owned(),
        user_id: 43,
        ..user()
    };
    let_in(&mut server, &mut client, &other);
    let taken = counts.borrow().2;
    assert!(taken < 3000 * size, "{} at once", taken / size);
    assert!(counts.borrow().1 <= 1024 * 1024);

    // It leaves, and what it said before is heard, over the turns that takes.
    flooding.close(0, "");
    for _ in 0..3 {
        server.pump_steps(0);
    }
    assert_eq!(counts.borrow().2, 5000 * size);
    client.receive().unwrap();
    let model = server.runtime().model().borrow();
    let players = model.children(model.service("Players").unwrap()).unwrap();
    assert_eq!(players.len(), 1, "it has left and the other plays");
}

#[test]
fn a_connection_nobody_joins_over_is_let_go() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let now = Rc::new(std::cell::Cell::new(0.0));
    let clock = {
        let now = Rc::clone(&now);
        move || now.get()
    };
    let mut server =
        GameServer::start(place(), Box::new(listener), door(), stores(), quiet, clock).unwrap();
    let (mut client, _) = visitor(Box::new(network.connect("game").unwrap()));
    let_in(&mut server, &mut client, &user());
    let mut silent = network.connect("game").unwrap();
    let mut late = network.connect("game").unwrap();
    server.pump_steps(0);
    now.set(19.0);
    server.pump_steps(0);
    assert!(!silent.is_closed());
    // A server that stood still hears a join that has come before it looks at the time.
    now.set(500.0);
    let other = User {
        user_id: 43,
        ..user()
    };
    let join = ToServer::Join {
        build_id: placewright_roles::BUILD_ID.to_owned(),
        ticket: ticket(&other).0,
        data: Vec::new(),
        locale: String::new(),
        platform: 0,
    };
    late.send_message(Channel::Reliable, &join).unwrap();
    server.pump_steps(0);
    let ConnectionState::Closed(why) = silent.state() else {
        panic!("it is still here");
    };
    assert_eq!(why.code, close::JOIN_FAILED);
    assert!(silent.send(Channel::Reliable, b"x").is_err());
    assert!(!late.is_closed());
    client.receive().unwrap();
}
