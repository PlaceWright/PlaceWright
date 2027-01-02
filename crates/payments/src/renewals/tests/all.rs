use super::*;

impl World {
    fn cancel_all(&self) -> CancelledAll {
        self.cancel_all_while(|request| self.ask(request))
    }

    fn cancel_all_while(&self, mut ask: impl FnMut(DataRequest) -> DataResult) -> CancelledAll {
        let now = || self.now.get();
        self.host()
            .cancel_all(&mut ask, &now, &mut |_, _| {})
            .unwrap()
    }

    fn chargeable(&self) -> Chargeable {
        let now = || self.now.get();
        self.host()
            .chargeable(&mut |request| self.ask(request), &now)
            .unwrap()
    }

    /// Changes a record as a server does.
    fn change(&self, id: &SubscriptionId, change: impl FnOnce(&mut Subscription)) {
        let DataReply::Got(Some(entry)) = self.ask(id.get()).unwrap() else {
            panic!("it is not there");
        };
        let mut record = self.record(id).unwrap();
        change(&mut record);
        self.ask(record.request(id, Some(entry.version), self.now.get()))
            .unwrap();
    }

    fn stand(&self) -> Vec<String> {
        let all = self.paypal.subscriptions().into_iter();
        all.map(|one| one.1.to_string()).collect()
    }
}

fn is_write(request: &DataRequest) -> bool {
    matches!(request, DataRequest::WriteIf { key, .. }
        if key.store == placewright_roles::SUBSCRIPTIONS)
}

#[test]
fn all_of_them_are_cancelled_however_many_pages_they_fill() {
    let world = World::new("2027-01-10");
    let ids: Vec<_> = (1..=130)
        .map(|user| world.subscribe(user, &format!("u{user}")))
        .collect();
    while world.stand().iter().any(|stands| stands != "ACTIVE") {
        world.turn();
    }
    // Counting changes nothing, and asks the provider nothing.
    let asked = world.paypal.asked().len();
    let before: Vec<_> = ids.iter().map(|id| world.ask(id.get()).unwrap()).collect();
    let count = Chargeable {
        subscriptions: 130,
        players: 130,
        unreadable: 0,
    };
    assert_eq!(world.chargeable(), count);
    let after: Vec<_> = ids.iter().map(|id| world.ask(id.get()).unwrap()).collect();
    assert_eq!(before, after);
    assert_eq!(world.paypal.asked().len(), asked);

    let all = world.cancel_all();
    assert_eq!((all.cancelled, all.left), (130, Vec::new()));
    assert!(world.stand().iter().all(|stands| stands == "CANCELLED"));
    assert_eq!(world.chargeable(), Chargeable::default());
    // What is paid is kept, and nothing more is taken.
    let now = world.now.get();
    assert!(ids
        .iter()
        .all(|id| world.record(id).unwrap().is_subscribed(now)));
    world.pass_to("2027-03-01");
    world.turn();
    assert_eq!(world.sales().len(), 50);
    assert_eq!(world.paypal.charged().len(), 130);
    assert_eq!(world.cancel_all(), CancelledAll::default());
}

#[test]
fn a_provider_that_goes_away_midway_leaves_the_rest_to_another_run() {
    let world = World::new("2027-01-10");
    let ids: Vec<_> = (1..=60)
        .map(|user| world.subscribe(user, &format!("u{user}")))
        .collect();
    world.turn();
    world.turn();
    // It goes after twenty, and each question from then on takes half a minute.
    let asked_before = Cell::new(0);
    let mut host = world.host();
    let all = host
        .cancel_all(
            &mut |request| world.ask(request),
            &|| world.now.get(),
            &mut |done, _| {
                if done == 20 {
                    world.paypal.break_down(true);
                    asked_before.set(world.paypal.asked().len());
                }
                if done >= 20 {
                    world.now.set(world.now.get() + 30_000);
                }
            },
        )
        .unwrap();
    assert_eq!((all.cancelled, all.left.len()), (20, 40));
    // It soon gave up, and had written all of them down.
    let asked = world.paypal.asked().len();
    assert!(asked - asked_before.get() < 10, "{asked}");
    for left in &all.left {
        let record = world.record(&ids[left.user as usize - 1]).unwrap();
        assert!(record.to_cancel && !left.why.is_empty());
        assert_eq!(left.begun, record.begun);
    }
    world.paypal.break_down(false);
    let again = world.cancel_all();
    assert_eq!((again.cancelled, again.left.len()), (40, 0));
    assert!(world.stand().iter().all(|stands| stands == "CANCELLED"));
}

#[test]
fn the_servers_go_on_with_those_a_run_that_was_stopped_wrote_down() {
    let world = World::new("2027-01-10");
    let ids = [world.subscribe(42, "ab"), world.subscribe(43, "cd")];
    world.turn();
    // The store goes away as soon as both are written down.
    let mut writes = 0;
    let now = || world.now.get();
    let stopped = world.host().cancel_all(
        &mut |request| {
            writes += usize::from(is_write(&request));
            if writes > 2 {
                return Err(DataError::Failed("gone".to_owned()));
            }
            world.ask(request)
        },
        &now,
        &mut |_, _| {},
    );
    assert!(stopped.is_err());
    assert!(ids.iter().all(|id| world.record(id).unwrap().to_cancel));
    assert_eq!(world.stand(), ["ACTIVE", "ACTIVE"]);
    world.pass_to("2027-01-11");
    world.turn();
    assert_eq!(world.stand(), ["CANCELLED", "CANCELLED"]);
}

#[test]
fn one_a_server_changes_at_the_same_time_is_cancelled_all_the_same() {
    let world = World::new("2027-01-10");
    let id = world.subscribe(42, "ab");
    world.turn();
    // Before each of the first three writes, a server writes what it heard.
    let mut count = 0;
    let all = world.cancel_all_while(|request| {
        if is_write(&request) {
            count += 1;
            if count <= 3 {
                world.change(&id, |record| record.heard_ms += count);
            }
        }
        world.ask(request)
    });
    assert!(count > 3);
    assert_eq!((all.cancelled, all.left.len()), (1, 0));
    assert_eq!(world.stand(), ["CANCELLED"]);
    assert!(!world.record(&id).unwrap().may_charge());

    // Two runs at once: the other does all of it in the middle of this one.
    let id = world.subscribe(43, "cd");
    world.turn();
    let mut count = 0;
    let all = world.cancel_all_while(|request| {
        if is_write(&request) {
            count += 1;
            if count == 2 {
                world.cancel_all();
            }
        }
        world.ask(request)
    });
    assert_eq!((all.cancelled, all.left.len()), (1, 0));
    assert!(!world.record(&id).unwrap().may_charge());
}

#[test]
fn one_that_begins_while_it_runs_is_found_and_one_nobody_agreed_to_is_ended() {
    let world = World::new("2027-01-10");
    world.subscribe(42, "ab");
    world.turn();
    let waits = world.subscribe(43, "cd");
    world.change(&waits, |record| record.standing = Standing::Pending);
    assert_eq!(world.chargeable().subscriptions, 1);
    let mut is_new = false;
    let now = || world.now.get();
    let all = world
        .host()
        .cancel_all(&mut |request| world.ask(request), &now, &mut |_, _| {
            if !std::mem::replace(&mut is_new, true) {
                world.subscribe(44, "ef");
                world.turn();
            }
        })
        .unwrap();
    assert_eq!(world.record(&waits).unwrap().standing, Standing::Over);
    assert_eq!((all.cancelled, all.left.len()), (2, 0), "{all:?}");
    assert_eq!(world.stand(), ["CANCELLED", "APPROVED", "CANCELLED"]);
}

#[test]
fn one_that_is_just_beginning_is_told_as_left_and_cancelled_later() {
    let world = World::new("2027-01-10");
    let id = world.subscribe(42, "ab");
    let all = world.cancel_all();
    assert_eq!((all.cancelled, all.left.len()), (0, 1));
    assert!(all.left[0].why.contains("just agreed"), "{all:?}");
    // No server has it begin any more.
    world.pass_to("2027-01-12");
    world.turn();
    assert!(world.paypal.charged().is_empty());
    world.pass_to("2027-01-15");
    let all = world.cancel_all();
    assert_eq!((all.cancelled, all.left.len()), (1, 0));
    assert_eq!(world.record(&id).unwrap().standing, Standing::Over);
}

#[test]
fn one_that_cannot_be_read_or_whose_provider_has_no_settings_is_left() {
    let world = World::new("2027-01-10");
    let id = world.subscribe(42, "ab");
    world.turn();
    world.change(&id, |record| record.through = "other".to_owned());
    let bad = world.subscribe(43, "cd");
    let DataRequest::WriteIf {
        key,
        expected,
        mut write,
    } = world
        .record(&bad)
        .unwrap()
        .request(&bad, None, world.now.get())
    else {
        panic!("it is no write");
    };
    assert_eq!(expected, None);
    let DataReply::Got(Some(entry)) = world.ask(bad.get()).unwrap() else {
        panic!("it is not there");
    };
    write.value = b"2\tsomething newer".to_vec();
    world
        .ask(DataRequest::WriteIf {
            key,
            expected: Some(entry.version),
            write,
        })
        .unwrap();
    assert_eq!(world.chargeable().unreadable, 1);
    let all = world.cancel_all();
    let whys: Vec<_> = all.left.iter().map(|left| left.why.as_str()).collect();
    assert_eq!(all.cancelled, 0);
    assert!(whys[0].contains("no settings for `other`"), "{whys:?}");
    assert!(whys[1].contains("cannot be read"), "{whys:?}");
}
