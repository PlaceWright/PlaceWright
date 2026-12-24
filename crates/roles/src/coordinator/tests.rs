//! Checks of the coordinator over launchers that run nothing.

use super::*;
use crate::coordinator::launcher::fake::{self, Started};
use crate::coordinator::ticket::fake::Issuer;
use crate::{Seat, ServerReply};

fn user(id: i64) -> UserRecord {
    UserRecord {
        user: UserId(id),
        name: format!("User{id}"),
        display_name: format!("User {id}"),
    }
}

const GAME: GameId = GameId(7);
const PLACE: PlaceId = PlaceId(1);

fn coordinator(max_players: usize) -> (InProcessCoordinator, Started) {
    let (launcher, started) = fake::launcher();
    let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
    coordinator.add_launcher(Box::new(launcher));
    coordinator.add_place(GAME, PLACE, max_players);
    (coordinator, started)
}

fn join(coordinator: &mut InProcessCoordinator, user: i64) -> JoinAnswer {
    let request = JoinRequest {
        game: GAME,
        place: PLACE,
        user: self::user(user),
    };
    coordinator.join(&request).unwrap()
}

#[test]
fn a_server_with_room_is_used_again_and_a_full_one_is_not() {
    let (mut coordinator, started) = coordinator(2);
    let first = join(&mut coordinator, 1);
    assert_eq!(started.specs().len(), 1);
    assert_eq!(started.specs()[0].game, GAME);
    assert_eq!(first.address, ServerAddress("fake:1".to_owned()));

    let second = join(&mut coordinator, 2);
    assert_eq!(
        (&second.server, &second.address),
        (&first.server, &first.address)
    );
    assert_eq!(started.specs().len(), 1);

    let third = join(&mut coordinator, 3);
    assert_ne!(third.server, first.server);
    assert_eq!(started.specs().len(), 2);

    let servers = coordinator.servers(GAME);
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0].players, [UserId(1), UserId(2)]);
    assert_eq!(servers[1].players, [UserId(3)]);
}

#[test]
fn a_server_that_moves_is_given_out_where_it_is_now() {
    let (mut coordinator, started) = coordinator(2);
    let first = join(&mut coordinator, 1);
    started.move_to(first.server, "fake:moved");
    let second = join(&mut coordinator, 2);
    assert_eq!(second.server, first.server);
    assert_eq!(second.address, ServerAddress("fake:moved".to_owned()));
    assert_eq!(coordinator.servers(GAME)[0].address, second.address);
}

#[test]
fn every_answer_carries_a_ticket_for_that_user_and_the_server_gets_the_key() {
    let (mut coordinator, started) = coordinator(2);
    let first = join(&mut coordinator, 1);
    let second = join(&mut coordinator, 2);
    assert_eq!(first.ticket, Issuer.issue(&seat(first.server, 1)));
    assert_eq!(second.ticket, Issuer.issue(&seat(first.server, 2)));
    assert_eq!(started.specs()[0].ticket_key, Issuer.key());
}

fn seat(server: ServerId, id: i64) -> Seat {
    let user = user(id);
    Seat {
        game: GAME,
        place: PLACE,
        server,
        user: user.user,
        name: user.name,
        display_name: user.display_name,
        arrival: None,
    }
}

#[test]
fn a_user_who_joins_again_keeps_the_same_seat() {
    let (mut coordinator, started) = coordinator(1);
    let first = join(&mut coordinator, 1);
    assert_eq!(join(&mut coordinator, 1), first);
    assert_eq!(started.specs().len(), 1);
    assert_eq!(coordinator.servers(GAME)[0].players, [UserId(1)]);
}

#[test]
fn a_place_must_be_known_under_the_game_that_asks() {
    let (mut coordinator, started) = coordinator(2);
    let request = JoinRequest {
        game: GameId(8),
        place: PLACE,
        user: user(1),
    };
    assert_eq!(coordinator.join(&request), Err(JoinError::UnknownPlace));
    assert!(started.specs().is_empty());
}

#[test]
fn games_do_not_share_servers_or_see_each_others() {
    let (mut coordinator, started) = coordinator(2);
    coordinator.add_place(GameId(8), PLACE, 2);
    let mine = join(&mut coordinator, 1);
    let request = JoinRequest {
        game: GameId(8),
        place: PLACE,
        user: user(2),
    };
    let theirs = coordinator.join(&request).unwrap();
    assert_ne!(mine.server, theirs.server);
    assert_eq!(started.specs().len(), 2);
    assert_eq!(coordinator.servers(GAME).len(), 1);
    assert_eq!(coordinator.servers(GameId(8))[0].server, theirs.server);
    assert!(coordinator.servers(GameId(9)).is_empty());
}

#[test]
fn a_server_that_has_exited_is_forgotten_and_not_given_out() {
    let (mut coordinator, started) = coordinator(2);
    let first = join(&mut coordinator, 1);
    started.end(first.server, Err("it fell over".to_owned()));
    coordinator.poll();
    assert!(coordinator.servers(GAME).is_empty());

    let second = join(&mut coordinator, 2);
    started.end(second.server, Ok(()));
    // No poll: the join looks for itself.
    let third = join(&mut coordinator, 3);
    assert_ne!(third.server, second.server);
    assert_eq!(coordinator.servers(GAME).len(), 1);
}

#[test]
fn word_of_an_exit_is_taken_once_however_often_it_is_told() {
    let (mut coordinator, _started) = coordinator(2);
    let first = join(&mut coordinator, 1);
    let other = join(&mut coordinator, 2);
    assert_eq!(first.server, other.server);
    let report = ServerReport {
        game: GAME,
        server: first.server,
        exit: crate::Exit::Finished,
    };
    coordinator.report(&report);
    assert!(coordinator.servers(GAME).is_empty());
    let next = join(&mut coordinator, 1);
    coordinator.report(&report);
    assert_eq!(coordinator.servers(GAME)[0].server, next.server);
    // Another game's server with the same id is not touched.
    coordinator.report(&ServerReport {
        game: GameId(8),
        ..report
    });
    assert_eq!(coordinator.servers(GAME).len(), 1);
}

#[test]
fn the_servers_of_a_launcher_that_does_not_answer_are_forgotten() {
    /// Answers its first look, and none after.
    struct Dead(bool);
    impl Launcher for Dead {
        fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError> {
            Ok(ServerAddress(format!("dead:{}", spec.server)))
        }
        fn stop(&mut self, _: GameId, _: ServerId) -> Result<(), LaunchError> {
            Ok(())
        }
        fn tell(&mut self, _: GameId, _: ServerId, _: u64, _: &ServerReply) {}
        fn servers(&self) -> Vec<crate::ServerStatus> {
            Vec::new()
        }
        fn report_to(&mut self, _: crate::ReportSink) {}
        fn watch(&mut self) {}
        fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable> {
            let answered = std::mem::replace(&mut self.0, false);
            answered.then(Vec::new).ok_or(Unreachable)
        }
    }
    let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
    coordinator.add_launcher(Box::new(Dead(true)));
    coordinator.add_place(GAME, PLACE, 2);
    let request = JoinRequest {
        game: GAME,
        place: PLACE,
        user: user(1),
    };
    coordinator.join(&request).unwrap();
    assert_eq!(coordinator.servers(GAME).len(), 1);
    coordinator.poll();
    assert!(coordinator.servers(GAME).is_empty());
    // It is forgotten too: no machine can host the next.
    assert_eq!(coordinator.join(&request), Err(JoinError::NoLauncher));
}

#[test]
fn a_place_can_keep_its_empty_servers() {
    let (mut coordinator, started) = coordinator(2);
    coordinator.set_when_empty(GAME, PLACE, WhenEmpty::Keep);
    let first = join(&mut coordinator, 1);
    coordinator.leave(GAME, first.server, UserId(1));
    let record = &coordinator.servers(GAME)[0];
    assert!(record.players.is_empty() && !record.closing);
    // The next player is given the server that was kept.
    assert_eq!(join(&mut coordinator, 2).server, first.server);
    assert_eq!(started.specs().len(), 1);
}

#[test]
fn a_place_can_keep_one_server_ready() {
    let (mut coordinator, started) = coordinator(1);
    coordinator.set_when_empty(GAME, PLACE, WhenEmpty::KeepOne);
    let ready = coordinator.start_ready(GAME, PLACE).unwrap().unwrap();
    assert!(coordinator.servers(GAME)[0].players.is_empty());
    // One is running, so no other is started.
    assert_eq!(coordinator.start_ready(GAME, PLACE), Ok(None));
    // The first player is given the ready server and waits for none to start.
    assert_eq!(join(&mut coordinator, 1).server, ready);
    let second = join(&mut coordinator, 2).server;
    assert_eq!(started.specs().len(), 2);
    // A server that empties while another takes players stops; the last is kept.
    coordinator.leave(GAME, ready, UserId(1));
    assert!(coordinator.servers(GAME)[0].closing);
    coordinator.leave(GAME, second, UserId(2));
    let kept = &coordinator.servers(GAME)[1];
    assert!(kept.server == second && !kept.closing);
    assert_eq!(
        coordinator.start_ready(GAME, PlaceId(9)),
        Err(JoinError::UnknownPlace)
    );
}

#[test]
fn a_server_that_empties_is_stopped() {
    let (mut coordinator, started) = coordinator(2);
    let first = join(&mut coordinator, 1);
    join(&mut coordinator, 2);
    coordinator.leave(GAME, first.server, UserId(1));
    assert!(!coordinator.servers(GAME)[0].closing);
    // Another game's word about this server is not taken.
    coordinator.leave(GameId(8), first.server, UserId(2));
    assert_eq!(coordinator.servers(GAME)[0].players, [UserId(2)]);
    coordinator.leave(GAME, first.server, UserId(2));
    assert!(coordinator.servers(GAME)[0].closing);

    // A closing server takes nobody; the fake one has exited by the next look.
    let next = join(&mut coordinator, 3);
    assert_ne!(next.server, first.server);
    assert_eq!(started.specs().len(), 2);
    assert_eq!(coordinator.servers(GAME).len(), 1);
}

#[test]
fn a_join_fails_when_no_server_can_be_started() {
    let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
    coordinator.add_place(GAME, PLACE, 2);
    let request = JoinRequest {
        game: GAME,
        place: PLACE,
        user: user(1),
    };
    assert_eq!(coordinator.join(&request), Err(JoinError::NoLauncher));
    coordinator.add_launcher(Box::new(crate::InProcessLauncher::new(|_| {
        Err("no place".to_owned().into())
    })));
    assert_eq!(
        coordinator.join(&request),
        Err(JoinError::Launch(LaunchError::Failed(
            "no place".to_owned()
        )))
    );
    assert!(coordinator.servers(GAME).is_empty());
}

#[test]
fn a_full_launcher_is_passed_over_and_one_that_does_not_answer_is_forgotten() {
    /// A launcher that refuses every start in the same way.
    struct Refuses(LaunchError);
    impl Launcher for Refuses {
        fn start(&mut self, _: &ServerSpec) -> Result<ServerAddress, LaunchError> {
            Err(self.0.clone())
        }
        fn stop(&mut self, _: GameId, _: ServerId) -> Result<(), LaunchError> {
            Err(LaunchError::UnknownServer)
        }
        fn tell(&mut self, _: GameId, _: ServerId, _: u64, _: &ServerReply) {}
        fn servers(&self) -> Vec<crate::ServerStatus> {
            Vec::new()
        }
        fn report_to(&mut self, _: crate::ReportSink) {}
        fn watch(&mut self) {}
        fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable> {
            match self.0 {
                LaunchError::Unreachable => Err(Unreachable),
                _ => Ok(Vec::new()),
            }
        }
    }
    let request = |id| JoinRequest {
        game: GAME,
        place: PLACE,
        user: user(id),
    };
    let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
    coordinator.add_place(GAME, PLACE, 1);
    assert_eq!(coordinator.join(&request(1)), Err(JoinError::NoLauncher));
    assert!(JoinError::NoLauncher
        .to_string()
        .contains("no machine can host"));
    coordinator.add_launcher(Box::new(Refuses(LaunchError::Full)));
    assert_eq!(
        coordinator.join(&request(1)),
        Err(JoinError::Launch(LaunchError::Full))
    );
    let (launcher, started) = fake::launcher();
    coordinator.add_launcher(Box::new(launcher));
    // The full one runs fewer, and is asked first; the next one starts it.
    coordinator.join(&request(1)).unwrap();
    assert_eq!(started.specs().len(), 1);
    coordinator.add_launcher(Box::new(Refuses(LaunchError::Unreachable)));
    // The quiet one is forgotten at the next look, before it is asked.
    let second = coordinator.join(&request(2)).unwrap();
    assert_eq!(started.specs().len(), 2);
    assert_eq!(coordinator.launchers.len(), 2);
    // Ids are never given twice.
    assert_eq!(second.server, ServerId(2));
}

#[test]
fn a_new_server_goes_to_the_launcher_running_fewest() {
    let (first, started_first) = fake::launcher();
    let (second, started_second) = fake::launcher();
    let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
    coordinator.add_launcher(Box::new(first));
    coordinator.add_launcher(Box::new(second));
    coordinator.add_place(GAME, PLACE, 1);
    for user in 1..=3 {
        join(&mut coordinator, user);
    }
    assert_eq!(started_first.specs().len(), 2);
    assert_eq!(started_second.specs().len(), 1);
}
