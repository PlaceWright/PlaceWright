//! The place in `fixtures/places/18-purchases`, hosted, whose players subscribe on their phones
//! through Google Play and on their computers through PayPal. Both are stand-ins, which go by
//! one clock with the game.

use std::cell::Cell;
use std::rc::Rc;

use placewright_pack::MemoryFetch;
use placewright_payments::fake_store::Goes;
use placewright_payments::google_play::stand_in::{key_file, settings, Google};
use placewright_payments::google_play::GooglePlay;
use placewright_payments::stand_in::{self, StandIn};
use placewright_payments::{Asks, Provider, Renewals, Till};
use placewright_roles::{erase_user, DeviceStore, Goods, Outcome, StoreSaid, StoreSale, UserId};

use super::purchases_google_play::{Cheat, ACCOUNT, APP, LICENCE};
use super::purchases_place::{
    is_open, label, message, pack, playing_as, press, prompt, text, until, Shared, A_WHILE, PANEL,
};
use super::purchases_subscriptions::*;
use super::*;
use crate::machine::store::tests::on_phone;

/// The stand-in's names for the first purchases.
const FIRST: &str = "monthly.1-of_play";
const SECOND: &str = "monthly.2-of_play";

const PRODUCT: &str = "subscription_2718281828";
const MINUTE_MS: u64 = 60_000;

struct World {
    pack: MemoryFetch,
    store: Shared,
    google: Google,
    paypal: StandIn,
    now: Rc<Cell<u64>>,
}

fn other() -> User {
    User {
        name: "Bob".to_owned(),
        display_name: "Bob".to_owned(),
        user_id: 43,
    }
}

impl World {
    fn new() -> World {
        let sign = |text: &[u8]| LICENCE.sign_sha1(text);
        let google = Google::new(&[APP], &ACCOUNT.public(), sign);
        google.prices(&[
            (PRODUCT, "4,99 €"),
            ("subscription_3141592653", "9,99 €"),
            ("product_3754210372", "3,49 €"),
        ]);
        google.goes(Goes::Bought);
        let world = World {
            pack: pack(),
            store: Shared::new(),
            google,
            paypal: StandIn::default(),
            now: Rc::default(),
        };
        world.pass_to("2027-01-31T10:00");
        world
    }

    fn pass_to(&self, time: &str) {
        self.pass_to_ms(at(time));
    }

    fn pass_to_ms(&self, now_ms: u64) {
        self.now.set(now_ms);
        self.google.pass_to(now_ms);
        self.paypal.pass_to(now_ms);
    }

    fn till(&self) -> Till {
        let paypal = placewright_payments::provider("paypal").unwrap();
        let google = settings(APP, &key_file(&ACCOUNT.pem()), "");
        Till::new(vec![(paypal, stand_in::settings()), (&GooglePlay, google)])
    }

    fn asks(&self, provider: &dyn Provider) -> Box<dyn Asks> {
        match provider.name() == GooglePlay.name() {
            true => Box::new(self.google.clone()),
            false => Box::new(self.paypal.clone()),
        }
    }

    /// A server of the game with this player in it, who is on a computer with no `phone`.
    fn enter_as(&self, phone: Option<Box<dyn DeviceStore>>, user: &User) -> Pair {
        let now = self.now.clone();
        let clock = Box::new(move || now.get());
        let checkout = self.till().open(|one| self.asks(one)).unwrap();
        let checkout: Box<dyn placewright_roles::Checkout> = Box::new(checkout);
        let mut pair = playing_as(&self.pack, &self.store, checkout, phone, clock, user);
        pair.fed_frames(60);
        club_known(&mut pair);
        pair
    }

    /// One with our player, on their phone.
    fn enter(&self) -> Pair {
        self.enter_as(Some(on_phone(&self.google, 1)), &user())
    }

    fn enter_on_computer(&self) -> Pair {
        self.enter_as(None, &user())
    }

    fn renewals(&self) -> Renewals {
        Renewals::new(GAME, self.till().renewers(|one| self.asks(one)))
    }

    /// What the host does for all of the game's players.
    fn host(&self) -> Vec<String> {
        let mut ask = |request| self.store.ask(request);
        let lines = self.renewals().turn(&mut ask, &|| self.now.get());
        lines.unwrap()
    }

    /// Lets the host work through so many days, with nobody there.
    fn days(&self, days: u64) {
        for _ in 0..days * 4 {
            self.pass_to_ms(self.now.get() + 6 * 60 * MINUTE_MS);
            self.host();
        }
    }

    fn join_club(&self, pair: &mut Pair) {
        prompt(pair, "JoinClub");
        press(pair, "Buy");
        has(pair, RENEWS);
        press(pair, "Close");
    }

    fn stands(&self, token: &str) -> &'static str {
        let all = self.google.subscriptions();
        let found = all.into_iter().find(|(one, _)| one == token);
        found.expect("Google has it").1
    }

    /// How a player who comes now has the club.
    fn club(&self) -> String {
        club_of(self.enter())
    }
}

fn has(pair: &mut Pair, how: &str) {
    until(pair, how, |pair| label(pair, "Club") == how);
}

/// Cancels it by the place's own button.
fn leave_club(pair: &mut Pair) {
    prompt(pair, "LeaveClub");
    press(pair, "Buy");
    until(pair, "it is cancelled", |pair| {
        message(pair).contains("It is cancelled.")
    });
    press(pair, "Close");
}

#[test]
fn one_is_bought_on_a_phone_acknowledged_once_and_renewed_by_google() {
    let world = World::new();
    let mut pair = world.enter();
    let [item, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!((&*item, &*price), ("The club", "4,99 € each month"));
    for words in ["this price now", "again each month by itself", "To cancel"] {
        assert!(says.contains(words), "{words} is not in {says}");
    }
    assert!(!says.contains("PayPal"), "{says}");
    press(&mut pair, "Buy");
    has(&mut pair, RENEWS);
    assert_eq!(text(&pair, &format!("{PANEL}.Title")), "Thank you");
    assert!(world.google.is_acknowledged(FIRST));
    assert_eq!(told(&pair, CHANGED), 1);
    press(&mut pair, "Close");
    let sale = world.google.sales().remove(0);
    assert_eq!(sale.product, PRODUCT);
    assert!(sale.monthly && sale.order.len() <= 64);
    assert!(sale.account.len() == 32 && sale.account.bytes().all(|b| b.is_ascii_hexdigit()));

    // A second one is not sold.
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "");
    assert!(says.contains("next on 28 February 2027"), "{says}");
    press(&mut pair, "Close");

    // A month passes with the player here, and one while they are away.
    world.pass_to("2027-02-28T10:05");
    until(&mut pair, "the second is heard of", |_| {
        world.store.sales().len() == 2
    });
    assert_eq!(label(&pair, "Club"), RENEWS);
    assert_eq!(told(&pair, CHANGED), 1, "nothing changed for scripts");
    drop(pair);
    world.pass_to("2027-03-29T10:20");
    world.host();
    let sales = world.store.sales();
    assert_eq!((sales.len(), world.google.months_paid()), (3, 3));
    for sale in &sales {
        assert_eq!(
            (sale.goods, sale.item),
            (Goods::Subscription, 2_718_281_828)
        );
        assert_eq!(sale.amount.unwrap().currency(), "EUR");
        assert_eq!(sale.outcome, Outcome::Given);
        assert!(sale.receipt.as_ref().unwrap().starts_with("GPA.1"));
    }
    assert_eq!(world.club(), RENEWS);
    assert_eq!(world.google.did_monthly(), (1, 0));
    assert!(world.paypal.asked().is_empty());
}

#[test]
fn a_server_that_stops_at_any_step_acknowledges_all_the_same() {
    // The store goes away after so many changes, which is where the server then stops.
    for changes in 0..7 {
        let world = World::new();
        let mut pair = world.enter();
        world.store.end_after(Some(changes));
        prompt(&mut pair, "JoinClub");
        press(&mut pair, "Buy");
        // The third change is their token.
        until(&mut pair, "it has come as far as it can", |_| {
            let bought = world.google.subscriptions().len();
            let made = changes - world.store.changes_left();
            made >= changes.min(3) && bought == usize::from(changes >= 2)
        });
        pair.fed_frames(A_WHILE);
        let was_handed = pair.server_printed().len();
        drop(pair);
        world.store.end_after(None);
        let bought = world.google.subscriptions().len();
        assert_eq!(bought, usize::from(changes >= 2), "after {changes} changes");
        if changes >= 3 {
            // Their token is written down, so nobody has to come back.
            world.pass_to_ms(world.now.get() + 2 * MINUTE_MS);
            world.host();
            assert!(world.google.is_acknowledged(FIRST), "after {changes}");
        } else if bought > 0 {
            // The app has it still, and hands it in when it is next opened.
            let mut pair = world.enter();
            has(&mut pair, RENEWS);
        }
        world.days(5);
        assert_eq!(world.google.months_paid(), bought, "{changes} {was_handed}");
        assert_eq!(world.store.sales().len(), bought, "after {changes} changes");
        let expected = if bought > 0 { RENEWS } else { NOT_JOINED };
        assert_eq!(world.club(), expected, "after {changes} changes");
    }
}

#[test]
fn an_answer_of_googles_that_is_lost_or_a_call_that_fails_is_made_up_for() {
    let token = format!("tokens/{FIRST}");
    for end in [":acknowledge", &token] {
        for is_lost in [true, false] {
            let world = World::new();
            let mut pair = world.enter();
            match is_lost {
                true => world.google.lose_next(end),
                false => world.google.fail_next(end),
            }
            prompt(&mut pair, "JoinClub");
            press(&mut pair, "Buy");
            has(&mut pair, RENEWS);
            drop(pair);
            world.days(4);
            assert_eq!(world.google.months_paid(), 1, "{end} {is_lost}");
            assert_eq!(world.store.sales().len(), 1, "{end} {is_lost}");
        }
    }
    for is_lost in [true, false] {
        let world = World::new();
        let mut pair = world.enter();
        world.join_club(&mut pair);
        match is_lost {
            true => world.google.lose_next(":cancel"),
            false => world.google.fail_next(":cancel"),
        }
        prompt(&mut pair, "LeaveClub");
        press(&mut pair, "Buy");
        has(&mut pair, ENDS);
        drop(pair);
        world.days(1);
        assert_eq!(world.stands(FIRST), "CANCELED");
        assert_eq!(world.club(), ENDS);
    }
}

#[test]
fn what_was_bought_as_the_app_closed_is_handed_in_the_next_time() {
    let world = World::new();
    world.google.goes(Goes::Open);
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "Google's screen is open", |_| {
        !world.google.sales().is_empty()
    });
    drop(pair);
    world.google.sell_monthly(1, &world.google.sales()[0]);
    world.pass_to("2027-02-02T10:00");
    let mut pair = world.enter();
    has(&mut pair, RENEWS);
    assert!(world.google.is_acknowledged(FIRST));
    drop(pair);
    world.days(5);
    assert_eq!(world.google.months_paid(), 1);
}

#[test]
fn one_nobody_hears_of_in_three_days_is_given_back_by_google() {
    let world = World::new();
    world.google.goes(Goes::Open);
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "Google's screen is open", |_| {
        !world.google.sales().is_empty()
    });
    drop(pair);
    world.google.sell_monthly(1, &world.google.sales()[0]);
    world.days(4);
    assert_eq!(world.stands(FIRST), "EXPIRED");
    assert_eq!(world.club(), NOT_JOINED);
    assert_eq!(world.google.months_paid(), 0);
    world.google.goes(Goes::Bought);
    world.join_club(&mut world.enter());
}

#[test]
fn a_renewal_that_fails_is_had_while_google_says_so_and_comes_back_when_paid() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    world.google.refuse_payments(true);
    world.pass_to("2027-02-28T11:30");
    drop(pair);
    world.host();
    // Google's days of grace.
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Club"), RENEWS);
    let [_, _, says] = prompt(&mut pair, "JoinClub");
    assert!(says.contains("until 7 March 2027"), "{says}");
    assert!(says.contains("did not go through"), "{says}");
    press(&mut pair, "Close");
    world.pass_to("2027-03-07T12:00");
    has(&mut pair, NOT_JOINED);
    assert_eq!(world.stands(FIRST), "ON_HOLD");
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "");
    assert!(says.contains("did not go through"), "{says}");
    drop(pair);
    // Paid after all, with the player away, from that day on.
    world.pass_to("2027-03-20T09:00");
    world.host();
    world.google.refuse_payments(false);
    world.days(2);
    assert_eq!(world.stands(FIRST), "ACTIVE");
    assert_eq!(world.club(), RENEWS);
    assert_eq!(world.store.sales().len(), 2);

    // And given up by Google after 60 days in all.
    world.google.refuse_payments(true);
    world.days(95);
    assert_eq!(world.stands(FIRST), "EXPIRED");
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    world.google.refuse_payments(false);
    world.join_club(&mut pair);
    assert_eq!(world.stands(SECOND), "ACTIVE");
}

#[test]
fn one_that_is_paused_in_google_play_is_not_had_until_it_goes_on() {
    let world = World::new();
    world.join_club(&mut world.enter());
    world.google.pause_there(FIRST);
    world.days(10);
    assert_eq!(world.club(), RENEWS, "what is paid is had");
    world.pass_to("2027-03-01T10:00");
    world.host();
    assert_eq!(world.stands(FIRST), "PAUSED");
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    let [_, _, says] = prompt(&mut pair, "JoinClub");
    assert!(says.contains("paused in Google Play"), "{says}");
    press(&mut pair, "Close");
    see(&mut pair);
    let [_, _, stands] = listed(&pair, CLUB);
    assert!(stands.to_lowercase().contains("paused"), "{stands}");
    drop(pair);
    world.days(30);
    assert_eq!(world.stands(FIRST), "ACTIVE");
    assert_eq!(world.club(), RENEWS);

    // One that rests can be cancelled for good.
    world.google.pause_there(FIRST);
    world.days(31);
    assert_eq!(world.stands(FIRST), "PAUSED");
    leave_club(&mut world.enter());
    assert_eq!(world.stands(FIRST), "CANCELED");
}

#[test]
fn one_cancelled_in_google_play_is_had_to_its_end_and_may_be_taken_back() {
    let world = World::new();
    world.join_club(&mut world.enter());
    world.google.cancel_there(FIRST);
    world.days(2);
    assert_eq!(world.club(), ENDS);
    // Taken back there just before its end, which nobody tells the game.
    world.pass_to("2027-02-28T09:30");
    world.google.take_cancel_back(FIRST);
    world.pass_to("2027-02-28T10:20");
    world.host();
    assert_eq!(world.club(), RENEWS);
    assert_eq!(world.store.sales().len(), 2);
    world.google.cancel_there(FIRST);
    world.days(40);
    assert_eq!(world.club(), NOT_JOINED);
    assert_eq!(world.stands(FIRST), "EXPIRED");
}

#[test]
fn one_whose_money_was_given_back_is_over() {
    for revokes in [true, false] {
        let world = World::new();
        world.join_club(&mut world.enter());
        world.google.refund_last(FIRST, revokes);
        world.days(2);
        assert_eq!(world.club(), NOT_JOINED, "{revokes}");
        let sales = world.store.sales();
        assert_eq!(sales.len(), 1);
        assert!(matches!(&sales[0].outcome, Outcome::Declined(why) if why.contains("refunded")));
    }
}

#[test]
fn one_that_is_paid_later_is_had_when_it_is() {
    let world = World::new();
    world.google.goes(Goes::Pending);
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "the player is told", |pair| {
        message(pair).contains("on its way")
    });
    press(&mut pair, "Close");
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "", "it is not sold twice");
    assert!(says.contains("on its way"), "{says}");
    drop(pair);
    world.days(2);
    world.google.settle_monthly(FIRST);
    // With the player away.
    world.days(4);
    assert_eq!(world.stands(FIRST), "ACTIVE");
    assert!(world.google.is_acknowledged(FIRST));
    assert_eq!(world.club(), RENEWS);

    // Never paid, it is over, and another can be begun.
    let world = World::new();
    world.google.goes(Goes::Pending);
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "the player is told", |pair| {
        message(pair).contains("on its way")
    });
    drop(pair);
    world.google.change_monthly(FIRST, |one| {
        one.state = "PENDING_PURCHASE_CANCELED";
    });
    world.days(1);
    world.google.goes(Goes::Bought);
    world.join_club(&mut world.enter());
    assert_eq!(world.store.sales().len(), 1);
}

#[test]
fn google_is_told_to_stop_from_each_place_one_is_cancelled_at() {
    for place in ["the button", "the menu", "deletion", "all at once"] {
        let world = World::new();
        let mut pair = world.enter();
        world.join_club(&mut pair);
        match place {
            "the button" => leave_club(&mut pair),
            "the menu" => {
                see(&mut pair);
                cancel_in_the_menu(&mut pair);
            }
            "deletion" => {
                drop(pair);
                let erase = || {
                    let ask = |request| world.store.ask(request);
                    erase_user(ask, GAME, UserId(42), &[], world.now.get()).unwrap()
                };
                assert!(erase() > 0, "one that may still be charged for is kept");
                world.pass_to_ms(world.now.get() + 2 * MINUTE_MS);
                world.host();
                assert_eq!(erase(), 0);
            }
            _ => {
                drop(pair);
                let mut ask = |request| world.store.ask(request);
                let now = || world.now.get();
                let all = world.renewals().cancel_all(&mut ask, &now, &mut |_, _| {});
                let all = all.unwrap();
                assert_eq!((all.cancelled, all.left.len()), (1, 0));
            }
        }
        assert_eq!(world.stands(FIRST), "CANCELED", "{place}");
        assert_eq!(world.google.did_monthly(), (1, 1), "{place}");
        if place != "deletion" {
            assert_eq!(world.club(), ENDS, "{place}");
        }
        world.days(40);
        assert_eq!(world.google.months_paid(), 1, "{place}");
        assert_eq!(world.club(), NOT_JOINED, "{place}");
    }
}

#[test]
fn a_user_deleted_before_theirs_was_acknowledged_has_their_money_back() {
    let world = World::new();
    let mut pair = world.enter();
    world.google.break_down(true);
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    pair.fed_frames(A_WHILE);
    drop(pair);
    let ask = |request| world.store.ask(request);
    erase_user(ask, GAME, UserId(42), &[], world.now.get()).unwrap();
    world.google.break_down(false);
    world.days(4);
    assert!(!world.google.is_acknowledged(FIRST));
    assert_eq!(world.google.months_paid(), 0);
    assert_eq!(world.stands(FIRST), "EXPIRED");
}

/// What a phone that lies hands in for the order it was given.
fn hand_in(cheat: &Cheat, order: &str, token: &str) {
    cheat.says.borrow_mut().push(StoreSaid::Purchase {
        order: order.to_owned(),
        token: format!("{token},e30,unsigned"),
    });
}

/// Begins one on a phone that lies, and gives what its store was asked to sell.
fn begin(cheat: &Cheat, pair: &mut Pair) -> StoreSale {
    let before = cheat.sales.borrow().len();
    prompt(pair, "JoinClub");
    press(pair, "Buy");
    until(pair, "the store is asked", |_| {
        cheat.sales.borrow().len() > before
    });
    let sales = cheat.sales.borrow();
    sales.last().unwrap().clone()
}

#[test]
fn a_token_that_is_made_up_or_of_another_gives_nothing() {
    let world = World::new();
    // Bob has one, and hands its token on.
    let mut bob = world.enter_as(Some(on_phone(&world.google, 2)), &other());
    world.join_club(&mut bob);
    let others_order = world.google.sales()[0].order.clone();
    let made = StoreSale {
        product: "subscription_3141592653".to_owned(),
        account: "0".repeat(32),
        order: String::new(),
        monthly: true,
    };
    let nobodys = world.google.sell_monthly(7, &made);

    let cheat = Cheat::default();
    let mut pair = world.enter_as(Some(Box::new(cheat.clone())), &user());
    for token in ["made-up", FIRST, &nobodys, "../../x", ""] {
        let sale = begin(&cheat, &mut pair);
        hand_in(&cheat, &others_order, token);
        hand_in(&cheat, &sale.order, token);
        pair.fed_frames(A_WHILE);
        assert_eq!(label(&pair, "Club"), NOT_JOINED, "{token}");
        if is_open(&pair) {
            press(&mut pair, "Close");
        }
    }
    assert_eq!(world.google.did_monthly(), (1, 0), "only Bob's");
    // What is not theirs is not cancelled for them either.
    assert_eq!(world.stands(FIRST), "ACTIVE");
    assert_eq!(label(&bob, "Club"), RENEWS);
    assert_eq!(world.store.sales().len(), 1);

    // With the other's account it is another subscription that is not the one asked for.
    let sale = begin(&cheat, &mut pair);
    let dearer = StoreSale {
        product: "subscription_3141592653".to_owned(),
        ..sale.clone()
    };
    let token = world.google.sell_monthly(8, &dearer);
    hand_in(&cheat, &sale.order, &token);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    assert!(!world.google.is_acknowledged(&token));
}

#[test]
fn a_token_that_was_used_gives_nothing_again() {
    let world = World::new();
    let cheat = Cheat::default();
    let phone = || Some(Box::new(cheat.clone()) as Box<dyn DeviceStore>);
    let mut pair = world.enter_as(phone(), &user());
    let sale = begin(&cheat, &mut pair);
    let first = world.google.sell_monthly(1, &sale);
    hand_in(&cheat, &sale.order, &first);
    has(&mut pair, RENEWS);
    press(&mut pair, "Close");
    // Handed in over and over, it is asked about no more than it need be.
    let before = world.google.asked();
    for _ in 0..30 {
        hand_in(&cheat, &sale.order, &first);
        pair.fed_frames(10);
    }
    assert!(world.google.asked() - before < 5);
    leave_club(&mut pair);
    world.pass_to("2027-03-01T10:00");
    has(&mut pair, NOT_JOINED);
    hand_in(&cheat, &sale.order, &first);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    // And for the next order, which is then begun anew and bought.
    let next = begin(&cheat, &mut pair);
    hand_in(&cheat, &next.order, &first);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    if is_open(&pair) {
        press(&mut pair, "Close");
    }
    let next = begin(&cheat, &mut pair);
    let second = world.google.sell_monthly(1, &next);
    hand_in(&cheat, &next.order, &second);
    has(&mut pair, RENEWS);
    assert_eq!(world.store.sales().len(), 2);
}

/// Two who play on one phone pay with one Google account, which has each subscription once.
#[test]
fn two_players_on_one_google_account_do_not_both_have_it() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    let on_it = || Some(on_phone(&world.google, 1));
    let mut bob = world.enter_as(on_it(), &other());
    assert_eq!(label(&bob, "Club"), NOT_JOINED);
    prompt(&mut bob, "JoinClub");
    press(&mut bob, "Buy");
    until(&mut bob, "Google refuses", |pair| {
        message(pair).contains("The store could not sell this")
    });
    assert_eq!(label(&bob, "Club"), NOT_JOINED);
    press(&mut bob, "Close");
    // Once the first is cancelled, another takes its place, and the first is over.
    leave_club(&mut pair);
    world.join_club(&mut bob);
    drop((pair, bob));
    world.days(2);
    assert_eq!(world.stands(FIRST), "EXPIRED");
    assert_eq!(world.club(), NOT_JOINED);
    let bob = world.enter_as(on_it(), &other());
    assert_eq!(label(&bob, "Club"), RENEWS);
    // The first may begin again with an account of their own, and only once it is paid.
    let phone = Some(on_phone(&world.google, 3));
    let mut pair = world.enter_as(phone, &user());
    world.google.goes(Goes::Closed);
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "the prompt is gone", |pair| !is_open(pair));
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    world.google.goes(Goes::Bought);
    world.join_club(&mut pair);
}

#[test]
fn a_player_on_two_servers_has_one_and_it_is_acknowledged_once() {
    let world = World::new();
    let (mut one, mut two) = (
        world.enter(),
        world.enter_as(Some(on_phone(&world.google, 2)), &user()),
    );
    prompt(&mut one, "JoinClub");
    prompt(&mut two, "JoinClub");
    press(&mut one, "Buy");
    has(&mut one, RENEWS);
    press(&mut two, "Buy");
    until(&mut two, "it is refused", |pair| {
        message(pair).contains("Something changed meanwhile")
    });
    assert_eq!(world.google.subscriptions().len(), 1);
    drop((one, two));

    // The app is opened on two servers at once, each of which is handed the same purchase.
    let world = World::new();
    world.google.goes(Goes::Open);
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "Google's screen is open", |_| {
        !world.google.sales().is_empty()
    });
    drop(pair);
    world.google.sell_monthly(1, &world.google.sales()[0]);
    let (mut one, mut two) = (world.enter(), world.enter());
    for _ in 0..100 {
        one.fed_frames(5);
        two.fed_frames(5);
        world.host();
    }
    has(&mut one, RENEWS);
    has(&mut two, RENEWS);
    assert_eq!(world.store.sales().len(), 1);
    assert!(world.google.is_acknowledged(FIRST));
}

#[test]
fn a_guest_on_a_phone_is_told_to_log_in() {
    let world = World::new();
    let mut pair = world.enter_as(Some(on_phone(&world.google, 1)), &guest());
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "");
    assert!(says.contains("Log in with an account"), "{says}");
    assert!(world.google.sales().is_empty());
}

#[test]
fn what_was_begun_through_paypal_is_had_and_cancelled_on_a_phone() {
    let world = World::new();
    let mut pair = world.enter_on_computer();
    prompt(&mut pair, "JoinClub");
    let name = go_to_agree(&mut pair);
    world.paypal.agree(&name);
    has(&mut pair, RENEWS);
    drop(pair);
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Club"), RENEWS);
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "", "it is not sold twice");
    assert!(says.contains("You have this"), "{says}");
    press(&mut pair, "Close");
    see(&mut pair);
    let [_, price, stands] = listed(&pair, CLUB);
    assert_eq!(price, "$4.99 each month");
    for says in [&says, &stands] {
        assert!(!says.contains("PayPal"), "{says}");
    }
    cancel_in_the_menu(&mut pair);
    assert_eq!(world.paypal.subscriptions()[0].1, "CANCELLED");
    assert!(world.google.subscriptions().is_empty());
}

#[test]
fn what_was_begun_through_google_is_had_and_cancelled_on_a_computer() {
    let world = World::new();
    world.join_club(&mut world.enter());
    let mut pair = world.enter_on_computer();
    assert_eq!(label(&pair, "Club"), RENEWS);
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "", "it is not sold twice");
    assert!(says.contains("You have this"), "{says}");
    press(&mut pair, "Close");
    leave_club(&mut pair);
    assert_eq!(world.stands(FIRST), "CANCELED");
    assert!(world.paypal.subscriptions().is_empty());
    // Over, it can be begun anew through the other.
    world.pass_to("2027-03-01T10:00");
    has(&mut pair, NOT_JOINED);
    prompt(&mut pair, "JoinClub");
    let name = go_to_agree(&mut pair);
    world.paypal.agree(&name);
    has(&mut pair, RENEWS);
    assert_eq!(world.store.sales().len(), 2);
}

#[test]
fn a_player_who_pays_keeps_it_while_google_cannot_be_reached() {
    let world = World::new();
    let mut pair = world.enter();
    world.join_club(&mut pair);
    world.google.break_down(true);
    world.pass_to("2027-03-05T10:00");
    until(&mut pair, "it is asked", |pair| {
        told(pair, "cannot be asked after") > 0
    });
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), RENEWS);
    prompt(&mut pair, "LeaveClub");
    press(&mut pair, "Buy");
    until(&mut pair, "the player is told", |pair| {
        message(pair).contains("could not be passed on to Google Play")
    });
    drop(pair);
    world.google.break_down(false);
    world.days(1);
    assert_eq!(world.stands(FIRST), "CANCELED");
    assert_eq!(world.club(), ENDS);
    assert_eq!(world.store.sales().len(), 2);
}

#[test]
fn a_test_purchase_is_told_in_the_log_and_is_no_income() {
    let world = World::new();
    world.google.goes(Goes::Pending);
    world.google.has_no_orders(true);
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "Buy");
    until(&mut pair, "the player is told", |pair| {
        message(pair).contains("on its way")
    });
    world.google.change_monthly(FIRST, |one| one.is_test = true);
    world.google.settle_monthly(FIRST);
    has(&mut pair, RENEWS);
    assert_eq!(told(&pair, "it is a test"), 1);
    assert_eq!(world.store.sales()[0].amount, None);
}
