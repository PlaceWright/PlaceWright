//! The place in `fixtures/places/18-purchases`, played alone by players who subscribe to what it
//! sells through the developer's relay. The relay is a stand-in, as is PayPal behind it, and the
//! clock of the player's machine is apart from theirs.

use std::cell::Cell;
use std::rc::Rc;

use placewright_pack::MemoryFetch;
use placewright_payments::relay::stand_in as relays;
use placewright_payments::stand_in::StandIn;
use placewright_payments::{Alone, Renewals};
use placewright_roles::{
    erase_user, Checkout, DataReply, Platform, Standing, Subscription, SubscriptionId, UserId,
};

use super::purchases_place::{
    label, message, pack, playing_as, press, prompt, text, until, Shared, A_WHILE, PANEL,
};
use super::purchases_subscriptions::{
    at, cancel_in_the_menu, club_of, go_to_agree, guest, has, listed, see, told, CHANGED, CLUB,
    ENDS, NOT_JOINED, OWN, PAGE, RENEWS,
};
use super::*;

const BY_HAND: &str = "at paypal.com, under Settings, Payments, Automatic payments";

/// A save, the machine it is on, and the relay with PayPal behind it.
struct World {
    pack: MemoryFetch,
    save: Shared,
    relay: relays::StandIn,
    paypal: StandIn,
    /// What the clock of the player's machine says.
    now: Rc<Cell<u64>>,
}

impl World {
    fn new() -> World {
        let relay = relays::StandIn::new(&[
            ("subscription/2718281828", "4.99"),
            ("subscription/3141592653", "9.99"),
        ]);
        let world = World {
            pack: pack(),
            save: Shared::new(),
            paypal: relay.bank(),
            relay,
            now: Rc::default(),
        };
        world.pass_to("2027-01-31T10:00");
        world
    }

    fn set_clock(&self, time: &str) {
        self.now.set(at(time));
    }

    fn pass_to(&self, time: &str) {
        self.set_clock(time);
        self.paypal.pass_to(at(time));
    }

    fn enter_as(&self, user: &User) -> Pair {
        let now = self.now.clone();
        let relay = self.relay.relay();
        let checkout: Box<dyn Checkout> =
            Box::new(relay.open(Box::new(self.relay.clone())).unwrap());
        let clock = Box::new(move || now.get());
        let mut pair = playing_as(&self.pack, &self.save, checkout, None, clock, user);
        pair.fed_frames(60);
        pair
    }

    /// The game is started.
    fn enter(&self) -> Pair {
        self.enter_as(&user())
    }

    fn join_club(&self, pair: &mut Pair) -> String {
        prompt(pair, "JoinClub");
        let name = go_to_agree(pair);
        self.paypal.agree(&name);
        until(pair, "the player is told", |pair| {
            message(pair).contains("You have it now")
        });
        press(pair, "Close");
        until(pair, "it is had", |pair| label(pair, "Club") == RENEWS);
        name
    }

    fn stands(&self, name: &str) -> &'static str {
        let all = self.paypal.subscriptions();
        let found = all.into_iter().find(|(one, _)| one == name);
        found.expect("PayPal has it").1
    }

    fn charged(&self) -> usize {
        self.paypal.charged().len()
    }

    /// Changes the record in the save, as somebody who knows how could.
    fn change(&self, change: impl FnOnce(&mut Subscription)) {
        let id = club(user().user_id);
        let DataReply::Got(entry) = self.save.ask(id.get()).unwrap() else {
            panic!("there is no record");
        };
        let (record, version) = SubscriptionId::found(entry.as_ref());
        let mut record = record.unwrap();
        change(&mut record);
        let write = record.request(&id, version, self.now.get());
        self.save.ask(write).unwrap();
    }
}

fn club(user: i64) -> SubscriptionId {
    SubscriptionId {
        game: GAME,
        user,
        item: 2_718_281_828,
    }
}

/// Goes on for a while, so that what is asked after in the end is.
fn hours(pair: &mut Pair, hours: usize) {
    for _ in 0..hours * 62 {
        pair.server.pump_steps(3600);
    }
    pair.fed_frames(A_WHILE);
}

#[test]
fn a_player_is_told_what_a_lost_save_costs_before_they_can_pay() {
    let world = World::new();
    // Nobody needs to log in.
    for user in [user(), guest()] {
        let mut pair = world.enter_as(&user);
        let before = world.relay.asked();
        prompt(&mut pair, "JoinClub");
        // What is on the screen with the button that goes on to pay.
        assert!(has(&pair, &format!("{PANEL}.Buy")));
        assert_eq!(text(&pair, &format!("{PANEL}.Price")), "$4.99 each month");
        assert_eq!(
            message(&pair),
            format!(
                "You pay $4.99 now, and again each month by itself until you cancel. To cancel, \
                 open this again, or cancel it {BY_HAND}. What you get is kept only in this \
                 game's save on this device. If you lose the save, you lose the subscription \
                 here, nobody can restore it, and PayPal goes on charging you until you cancel \
                 it there. You agree to it on a page that opens in your browser."
            )
        );
        let model = pair.client.runtime.model().borrow();
        let says = find(&model, &format!("{PANEL}.Message")).unwrap();
        assert_eq!(model.get(says, "TextFits"), Ok(Value::Bool(true)));
        drop(model);
        assert_eq!(world.relay.asked(), before, "nothing is asked for yet");
        assert!(pair.client.take_shop_page().is_none());
        press(&mut pair, "Close");
        world.join_club(&mut pair);
    }
    assert_eq!(world.charged(), 2);
}

#[test]
fn one_renews_while_the_game_is_played_and_while_it_is_not() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    assert_eq!(told(&pair, CHANGED), 1);
    world.pass_to("2027-02-28T10:02");
    until(&mut pair, "it is asked whether it goes on", |_| {
        world.charged() == 2
    });
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), RENEWS);
    see(&mut pair);
    let says = ["The club", "$4.99 each month", "Renews on 28 March 2027."];
    assert_eq!(listed(&pair, CLUB), says);
    drop(pair);
    // Two months pass, and the game is started.
    world.pass_to("2027-05-10T10:00");
    let mut pair = world.enter();
    until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS);
    assert_eq!(world.charged(), 4);
}

#[test]
fn offline_it_lasts_to_the_end_of_the_paid_month_and_no_longer() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    drop(pair);
    world.relay.break_down(true);
    world.pass_to("2027-02-28T09:58");
    let mut pair = world.enter();
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), RENEWS);
    world.pass_to("2027-02-28T10:00");
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
    hours(&mut pair, 1);
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "", "it cannot be begun twice");
    for words in ["You had this until 28 February 2027", "PayPal", "online"] {
        assert!(says.contains(words), "{words} is not in {says}");
    }
    press(&mut pair, "Close");
    see(&mut pair);
    let [_, _, stands] = listed(&pair, CLUB);
    assert!(stands.contains("Go online"), "{stands}");
    drop(pair);

    // The clock is set back, and it stays over.
    world.set_clock("2027-02-10T10:00");
    let mut pair = world.enter();
    hours(&mut pair, 1);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);

    // Back online, the month that was paid meanwhile is had, by PayPal's time.
    world.relay.break_down(false);
    until(&mut pair, "it is had again", |pair| {
        label(pair, "Club") == RENEWS
    });
    drop(pair);
    world.pass_to("2027-03-02T10:00");
    assert_eq!(club_of(world.enter()), RENEWS);
    assert_eq!(world.charged(), 2);
}

#[test]
fn online_a_payment_that_is_late_is_waited_for() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    // The month is over here, and by PayPal's clock not yet.
    world.set_clock("2027-02-28T10:30");
    world.paypal.pass_to(at("2027-02-28T09:59"));
    until(&mut pair, "it is asked", |pair| {
        label(pair, "Club") == RENEWS
    });
    assert_eq!(world.charged(), 1);
    world.relay.break_down(true);
    // Nobody vouches for it any more.
    world.set_clock("2027-02-28T12:00");
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
}

#[test]
fn one_that_is_cancelled_in_the_game_or_at_paypal_lasts_to_the_end_of_its_month() {
    for in_the_game in [true, false] {
        let world = World::new();
        let mut pair = world.enter();
        let name = world.join_club(&mut pair);
        if in_the_game {
            see(&mut pair);
            cancel_in_the_menu(&mut pair);
            assert_eq!(
                listed(&pair, CLUB)[2],
                "Cancelled. You have it until 28 February 2027."
            );
            pair.click(&format!("{OWN}.Close"));
        } else {
            world.paypal.cancel_there(&name);
            hours(&mut pair, 1);
        }
        until(&mut pair, "it ends", |pair| label(pair, "Club") == ENDS);
        assert_eq!(world.stands(&name), "CANCELLED");
        drop(pair);
        world.relay.break_down(true);
        world.pass_to("2027-02-28T09:59");
        assert_eq!(club_of(world.enter()), ENDS, "offline too");
        world.pass_to("2027-02-28T10:01");
        assert_eq!(club_of(world.enter()), NOT_JOINED);
        world.relay.break_down(false);
        let mut pair = world.enter();
        world.join_club(&mut pair);
        assert_eq!(world.charged(), 2);
    }
}

#[test]
fn one_cancelled_with_no_network_is_tried_again_and_the_player_told_how_to() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    world.relay.break_down(true);
    prompt(&mut pair, "LeaveClub");
    press(&mut pair, "Buy");
    let left = format!(
        "This game could not tell PayPal yet to cancel it, and tries again whenever you play. \
         Until then you can still be charged: to be sure, cancel it {BY_HAND}."
    );
    until(&mut pair, "the player is told", |pair| {
        message(pair) == format!("{left} You keep it until 28 February 2027.")
    });
    {
        let model = pair.client.runtime.model().borrow();
        let says = find(&model, &format!("{PANEL}.Message")).unwrap();
        assert_eq!(model.get(says, "TextFits"), Ok(Value::Bool(true)));
    }
    press(&mut pair, "Close");
    drop(pair);

    // The next start has no network either, and says so again.
    let mut pair = world.enter();
    let [_, _, says] = prompt(&mut pair, "JoinClub");
    assert!(says.contains(&left), "{says}");
    press(&mut pair, "Close");
    see(&mut pair);
    let [_, _, stands] = listed(&pair, CLUB);
    assert_eq!(
        stands,
        format!("Not cancelled yet: this game tries whenever you play. Or cancel it {BY_HAND}.")
    );
    assert_eq!(world.stands(&name), "ACTIVE");
    drop(pair);
    world.relay.break_down(false);
    let mut pair = world.enter();
    until(&mut pair, "it is cancelled", |_| {
        world.stands(&name) == "CANCELLED"
    });
    until(&mut pair, "it ends", |pair| label(pair, "Club") == ENDS);
    world.pass_to("2027-04-01T10:00");
    assert_eq!(world.charged(), 1);
}

#[test]
fn a_renewal_that_fails_ends_it_and_a_refund_does_at_once() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    world.paypal.refuse_payments(true);
    world.pass_to("2027-02-28T10:05");
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
    hours(&mut pair, 1);
    let [_, _, says] = prompt(&mut pair, "JoinClub");
    assert!(says.contains("did not go through"), "{says}");
    press(&mut pair, "Close");
    drop(pair);
    // PayPal tries again, and it goes through.
    world.paypal.refuse_payments(false);
    world.pass_to("2027-03-06T10:00");
    let mut pair = world.enter();
    until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS);

    let name = world.paypal.subscriptions()[0].0.clone();
    let before = world.relay.last_receipt();
    world.paypal.refund_last(&name);
    world.paypal.cancel_there(&name);
    world.set_clock("2027-03-06T11:30");
    world.paypal.pass_to(at("2027-03-06T11:30"));
    drop(pair);
    let mut pair = world.enter();
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
    drop(pair);
    // The receipt of before is shown again in place of each answer: it answers another question.
    world.relay.answer_receipts(Some(before));
    world.set_clock("2027-03-06T12:30");
    let mut pair = world.enter();
    hours(&mut pair, 1);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
}

#[test]
fn a_first_payment_that_is_refused_gives_nothing_and_leaves_nothing_to_charge() {
    let world = World::new();
    let mut pair = world.enter();
    world.paypal.refuse_payments(true);
    prompt(&mut pair, "JoinClub");
    let name = go_to_agree(&mut pair);
    world.paypal.agree(&name);
    until(&mut pair, "it is cancelled", |_| {
        world.stands(&name) == "CANCELLED"
    });
    world.paypal.refuse_payments(false);
    world.pass_to("2027-03-10T10:00");
    assert_eq!(world.charged(), 0);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
}

#[test]
fn a_game_closed_at_any_step_goes_on_at_the_next_start_and_charges_once() {
    // The save fails after so many changes, which is where the game then closes.
    for changes in 0..6 {
        let world = World::new();
        let mut pair = world.enter();
        world.save.end_after(Some(changes));
        prompt(&mut pair, "JoinClub");
        press(&mut pair, "Buy");
        until(&mut pair, "it has begun or not", |pair| {
            let says = message(pair);
            says.contains("Agree on the page") || says.contains("You have not been charged")
        });
        let page = pair.client.take_shop_page();
        if let Some(page) = &page {
            world.paypal.agree(page.strip_prefix(PAGE).unwrap());
        }
        pair.fed_frames(A_WHILE);
        drop(pair);
        world.save.end_after(None);
        let mut pair = world.enter();
        match &page {
            Some(_) => until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS),
            None => pair.fed_frames(A_WHILE),
        }
        let charged = usize::from(page.is_some());
        assert_eq!(world.charged(), charged, "after {changes} changes");
    }
}

#[test]
fn an_answer_that_is_lost_between_the_relay_and_paypal_charges_nobody_twice() {
    for lost in ["/billing/subscriptions", "/activate", "/cancel"] {
        let world = World::new();
        let mut pair = world.enter();
        world.paypal.lose_next(lost);
        prompt(&mut pair, "JoinClub");
        press(&mut pair, "Buy");
        until(&mut pair, "it has begun or not", |pair| {
            let says = message(pair);
            says.contains("Agree on the page") || says.contains("You have not been charged")
        });
        let name = match pair.client.take_shop_page() {
            Some(page) => page.strip_prefix(PAGE).unwrap().to_owned(),
            None => {
                press(&mut pair, "Close");
                prompt(&mut pair, "JoinClub");
                go_to_agree(&mut pair)
            }
        };
        world.paypal.agree(&name);
        until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS);
        press(&mut pair, "Close");
        prompt(&mut pair, "LeaveClub");
        press(&mut pair, "Buy");
        until(&mut pair, "it is cancelled", |_| {
            world.stands(&name) == "CANCELLED"
        });
        assert_eq!(world.charged(), 1, "{lost}");
    }
}

#[test]
fn a_relay_from_before_subscriptions_sells_none_and_the_log_says_why() {
    let world = World::new();
    world.relay.age(true);
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "it is refused", |pair| {
        message(pair)
            == "Subscriptions cannot be bought in this game now. You have not been charged."
    });
    assert_eq!(told(&pair, "has to deploy it again"), 1);
    press(&mut pair, "Close");

    // One that is there when an old relay takes the new one's place is not lost over it.
    world.relay.age(false);
    let name = world.join_club(&mut pair);
    world.relay.age(true);
    drop(pair);
    world.pass_to("2027-02-10T10:00");
    let mut pair = world.enter();
    hours(&mut pair, 1);
    assert_eq!(label(&pair, "Club"), RENEWS);
    assert_eq!(world.stands(&name), "ACTIVE");
}

#[test]
fn a_save_that_was_changed_or_a_receipt_of_another_gives_nothing() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    drop(pair);
    world.relay.break_down(true);
    let honest = world.relay.last_receipt();

    // By hand it is paid for ten years.
    world.change(|record| record.payments[0].until_ms = at("2037-01-31T10:00"));
    assert_eq!(club_of(world.enter()), RENEWS);
    world.pass_to("2027-03-01T10:00");
    assert_eq!(club_of(world.enter()), NOT_JOINED);

    // The receipt of it is put beside a subscription nobody paid for.
    world.set_clock("2027-02-10T10:00");
    world.change(|record| {
        record.unique = "cd".repeat(16);
        record.seen_ms = 0;
        record.token = Some(honest.clone());
        record.standing = Standing::Active;
    });
    let mut pair = world.enter();
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    drop(pair);
    // Online the relay does not know it either.
    world.relay.break_down(false);
    let mut pair = world.enter();
    hours(&mut pair, 1);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
}

#[test]
fn a_receipt_that_is_not_the_relays_for_this_question_is_not_believed() {
    let world = World::new();
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    let name = go_to_agree(&mut pair);
    world.paypal.agree(&name);
    let theirs = {
        let world = World::new();
        let mut pair = world.enter();
        world.join_club(&mut pair);
        world.relay.last_receipt()
    };
    let cut = theirs.replace('.', "A.");
    for bad in [theirs, cut, String::new(), "a.b".to_owned()] {
        world.relay.answer_receipts(Some(bad));
        let asked = world.relay.asked();
        until(&mut pair, "it is looked at", |_| {
            world.relay.asked() > asked + 1
        });
        pair.fed_frames(20);
        assert_eq!(label(&pair, "Club"), NOT_JOINED);
    }
    world.relay.answer_receipts(None);
    until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS);
    assert_eq!(world.charged(), 1);
}

#[test]
fn one_counts_as_premium_offline_too() {
    let world = World::new();
    let mut pair = world.enter();
    prompt(&mut pair, "GetPremium");
    let name = go_to_agree(&mut pair);
    world.paypal.agree(&name);
    let is_member = |pair: &Pair| label(pair, "Member") == "Roblox Premium: Premium";
    until(&mut pair, "the player is a member", is_member);
    drop(pair);
    world.relay.break_down(true);
    world.pass_to("2027-02-20T10:00");
    assert!(is_member(&world.enter()));
    world.pass_to("2027-02-28T10:01");
    assert!(!is_member(&world.enter()));
}

#[test]
fn one_of_a_user_who_deletes_their_account_is_cancelled_once_the_relay_answers() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    drop(pair);
    let now = world.now.get();
    let mut ask = |request| world.save.ask(request);
    let user = UserId(user().user_id);
    assert_eq!(erase_user(&mut ask, GAME, user, &[], now).unwrap(), 1);

    let sells = Alone {
        relay: Some(world.relay.relay()),
        stores: Vec::new(),
    };
    let mut turn = || {
        let tellers = sells.renewers(|| Box::new(world.relay.clone())).unwrap();
        Renewals::new(GAME, tellers)
            .turn(&mut ask, &|| world.now.get())
            .unwrap()
    };
    world.relay.break_down(true);
    let said = turn().concat();
    assert!(said.contains("may be charged for"), "{said}");
    assert_eq!(world.stands(&name), "ACTIVE");
    world.relay.break_down(false);
    world.set_clock("2027-01-31T10:30");
    turn();
    assert_eq!(world.stands(&name), "CANCELLED");
    assert!(matches!(
        world.save.ask(club(user.0).get()),
        Ok(DataReply::Got(None))
    ));
}

#[test]
fn a_phone_is_told_that_it_is_not_sold_there() {
    let world = World::new();
    let relay = world.relay.relay();
    let checkout = relay.open(Box::new(world.relay.clone())).unwrap();
    let why = checkout.offer_subscription(Platform::Android, 7);
    assert!(why.unwrap_err().contains("cannot be bought"));
}
