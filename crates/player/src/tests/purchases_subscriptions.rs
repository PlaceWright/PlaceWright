//! The place in `fixtures/places/18-purchases`, played by players who subscribe to what it
//! sells: through PayPal, whose servers and whose clock are a stand-in's, and as a place played
//! from its file has it, where nothing is charged.

use std::cell::Cell;
use std::rc::Rc;

use placewright_core::word::{Details, Word, SHOP};
use placewright_pack::MemoryFetch;
use placewright_payments::relay::stand_in as relays;
use placewright_payments::stand_in::{self, StandIn};
use placewright_payments::{Practice, Renewals, Till};
use placewright_roles::{erase_user, read_time, Checkout, Goods, Outcome, UserId};

use super::purchases_place::{
    is_open, label, message, pack, pack_with, playing_as, press, prompt, screen, text, till, until,
    Shared, A_WHILE, PANEL,
};
use super::*;

const PAGE: &str = "https://www.sandbox.paypal.com/webapps/billing/subscriptions?ba_token=";
pub(super) const CLUB: &str = "EXP-2718281828";

pub(super) const NOT_JOINED: &str = "Club: not joined";
pub(super) const RENEWS: &str = "Club: joined, and renews";
pub(super) const ENDS: &str = "Club: joined, until the month is over";

pub(super) fn at(time: &str) -> u64 {
    read_time(&format!("{time}:00Z")).unwrap()
}

/// A game, the people it is for, and PayPal, which go by one clock.
/// Waits for the place to say how the player has the club. The provider answers on a thread
/// of its own, which on a busy machine takes longer than any number of frames.
pub(super) fn club_known(pair: &mut Pair) {
    until(pair, "it is known how the player has the club", |pair| {
        label(pair, "Club") != "Club: one moment"
    });
}

struct World {
    pack: MemoryFetch,
    store: Shared,
    paypal: StandIn,
    now: Rc<Cell<u64>>,
}

impl World {
    fn new() -> World {
        let world = World {
            pack: pack(),
            store: Shared::new(),
            paypal: StandIn::default(),
            now: Rc::default(),
        };
        world.pass_to("2027-01-31T10:00");
        world
    }

    fn pass_to(&self, time: &str) {
        self.now.set(at(time));
        self.paypal.pass_to(at(time));
    }

    fn enter_by(&self, checkout: Box<dyn Checkout>, user: &User) -> Pair {
        self.enter_with(Some(checkout), user)
    }

    fn enter_with(&self, checkout: Option<Box<dyn Checkout>>, user: &User) -> Pair {
        let now = self.now.clone();
        let clock = Box::new(move || now.get());
        let mut pair = playing_as(&self.pack, &self.store, checkout, None, clock, user);
        // What the player has is read as they come.
        pair.fed_frames(60);
        club_known(&mut pair);
        pair
    }

    /// A server of the game with its player in it.
    fn enter(&self) -> Pair {
        self.enter_by(till(&self.paypal), &user())
    }

    /// What the host does for all of the game's players.
    fn host(&self) -> Vec<String> {
        let provider = placewright_payments::provider("paypal").unwrap();
        let till = Till::new(vec![(provider, stand_in::settings())]);
        let tellers = till.renewers(|_| Box::new(self.paypal.clone()));
        let mut ask = |request| self.store.ask(request);
        let lines = Renewals::new(GAME, tellers).turn(&mut ask, &|| self.now.get());
        lines.unwrap()
    }

    /// Joins the club, and gives PayPal's name for the subscription.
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
}

/// Presses Subscribe, and gives PayPal's name for the subscription on the page that opens.
pub(super) fn go_to_agree(pair: &mut Pair) -> String {
    press(pair, "Buy");
    until(pair, "the page to agree on is there", |pair| {
        message(pair).contains("Agree on the page")
    });
    let page = pair.client.take_shop_page().expect("a page to agree on");
    page.strip_prefix(PAGE).expect(&page).to_owned()
}

pub(super) fn told(pair: &Pair, word: &str) -> usize {
    let told = pair.server_printed();
    told.iter().filter(|line| line.contains(word)).count()
}

pub(super) const CHANGED: &str = "server: UserSubscriptionStatusChanged Ada EXP-2718281828";

#[test]
fn a_subscription_begins_once_the_player_agreed_and_renews_each_month() {
    let world = World::new();
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    let [item, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!((&*item, &*price), ("The club", "$4.99 each month"));
    for words in [
        "$4.99 now",
        "again each month by itself",
        "To cancel",
        "PayPal",
    ] {
        assert!(says.contains(words), "{words} is not in {says}");
    }
    assert!(world.paypal.asked().is_empty(), "nothing is asked for yet");
    press(&mut pair, "Close");
    let finished = format!("client: PromptSubscriptionPurchaseFinished Ada {CLUB}");
    assert_eq!(
        lines_of(&pair.printed(), &["client:"]),
        [format!("{finished} false")]
    );
    pair.output.borrow_mut().clear();

    prompt(&mut pair, "JoinClub");
    let name = go_to_agree(&mut pair);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    assert!(world.paypal.charged().is_empty(), "nobody has agreed");
    world.paypal.agree(&name);
    until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS);
    assert_eq!(world.paypal.charged().len(), 1);
    assert_eq!(text(&pair, &format!("{PANEL}.Title")), "Thank you");
    assert_eq!(
        lines_of(&pair.printed(), &["client:"]),
        [format!("{finished} true")]
    );
    assert_eq!(told(&pair, CHANGED), 1);
    press(&mut pair, "Close");

    // A second one is not sold.
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "");
    assert!(says.contains("next on 28 February 2027"), "{says}");
    press(&mut pair, "Close");
    pair.click(&format!("{}.List.AboutClub", screen(&pair)));
    pair.fed_frames(20);
    assert_eq!(
        label(&pair, "Info"),
        "The club: $4.99/month. A hat, and a room of its own.\nSubscribedWillRenew, 2027-02-28"
    );

    // The month passes, with the player here: nothing is asked of them.
    world.pass_to("2027-02-28T10:05");
    until(&mut pair, "the second is heard of", |_| {
        world.store.sales().len() == 2
    });
    assert_eq!(label(&pair, "Club"), RENEWS);
    assert_eq!(told(&pair, CHANGED), 1, "nothing changed for scripts");
    drop(pair);

    // And another while they are away.
    world.pass_to("2027-03-31T10:20");
    world.host();
    assert_eq!(world.paypal.charged().len(), 3);
    let sales = world.store.sales();
    assert_eq!(sales.len(), 3);
    for sale in &sales {
        assert_eq!(
            (sale.goods, sale.item),
            (Goods::Subscription, 2_718_281_828)
        );
        assert_eq!(sale.amount.unwrap().to_string(), "$4.99");
        assert_eq!(sale.outcome, Outcome::Given);
        assert_eq!(sale.payment.as_ref(), Some(&name));
    }
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Club"), RENEWS);
    let paid = pair.on_server(
        "local player = game.Players:GetPlayers()[1]\n\
         local Market = game:GetService('MarketplaceService')\n\
         local all = Market:GetUserSubscriptionPaymentHistoryAsync(player, 'EXP-2718281828')\n\
         for _, one in all do\n\
             print('paid', one.PaymentStatus.Name, one.CycleStartTime:ToIsoDate())\n\
         end",
    );
    let paid = match paid.is_empty() {
        true => {
            pair.fed_frames(20);
            pair.server_printed()
        }
        false => paid,
    };
    let paid = lines_of(&paid, &["paid"]);
    assert_eq!(paid.len(), 3, "{paid:?}");
    assert!(paid[0].starts_with("paid Paid 2027-03-"), "{paid:?}");
    assert!(paid[2].starts_with("paid Paid 2027-01-31"), "{paid:?}");
}

#[test]
fn one_that_is_cancelled_in_the_game_lasts_to_the_end_of_what_is_paid() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    let [item, price, says] = prompt(&mut pair, "LeaveClub");
    assert_eq!((&*item, &*price), ("The club", "$4.99 each month"));
    assert!(
        says.contains("You keep it until 28 February 2027"),
        "{says}"
    );
    // Kept after all.
    press(&mut pair, "Close");
    pair.fed_frames(A_WHILE);
    assert_eq!(world.stands(&name), "ACTIVE");

    // The prompt to subscribe cancels too, for a game with no button for it.
    prompt(&mut pair, "JoinClub");
    press(&mut pair, "CancelSubscription");
    until(&mut pair, "it is asked whether to cancel", |pair| {
        is_open(pair) && text(pair, &format!("{PANEL}.Title")) == "Cancel subscription"
    });
    press(&mut pair, "Buy");
    until(&mut pair, "it is cancelled", |pair| {
        message(pair).contains("It is cancelled. You keep it until 28 February 2027.")
    });
    assert_eq!(world.stands(&name), "CANCELLED");
    press(&mut pair, "Close");
    assert_eq!(label(&pair, "Club"), ENDS);
    assert_eq!(told(&pair, CHANGED), 2);
    let [_, _, says] = prompt(&mut pair, "JoinClub");
    assert!(says.contains("It does not renew"), "{says}");
    press(&mut pair, "Close");

    world.pass_to("2027-02-28T09:59");
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), ENDS);
    world.pass_to("2027-02-28T10:01");
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
    assert_eq!(told(&pair, CHANGED), 3);
    assert_eq!(world.paypal.charged().len(), 1);

    // And begun again.
    let second = world.join_club(&mut pair);
    assert_ne!(second, name);
    assert_eq!(world.paypal.charged().len(), 2);
    assert_eq!(world.paypal.plans().1, 1, "the plan is the same one");
}

#[test]
fn one_that_is_cancelled_at_paypal_is_noticed() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    world.paypal.cancel_there(&name);
    // Within an hour for a player who plays on, and at once for one who comes.
    for _ in 0..62 {
        pair.server.pump_steps(3600);
    }
    until(&mut pair, "it is noticed", |pair| {
        label(pair, "Club") == ENDS
    });
    drop(pair);
    world.pass_to("2027-02-20T10:00");
    let pair = world.enter();
    assert_eq!(label(&pair, "Club"), ENDS);
    drop(pair);
    world.pass_to("2027-03-01T10:00");
    world.host();
    assert_eq!(label(&world.enter(), "Club"), NOT_JOINED);
    assert_eq!(world.paypal.charged().len(), 1);
}

#[test]
fn a_renewal_that_fails_ends_it_and_it_can_be_begun_again() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    world.paypal.refuse_payments(true);
    world.pass_to("2027-02-28T10:05");
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
    world.paypal.refuse_payments(false);
    let [_, _, says] = prompt(&mut pair, "JoinClub");
    assert!(says.contains("did not go through"), "{says}");
    press(&mut pair, "CancelSubscription");
    until(&mut pair, "it is asked whether to cancel", |pair| {
        is_open(pair) && text(pair, &format!("{PANEL}.Title")) == "Cancel subscription"
    });
    press(&mut pair, "Buy");
    until(&mut pair, "it is cancelled", |pair| {
        message(pair).contains("It is cancelled.")
    });
    assert_eq!(world.stands(&name), "CANCELLED");
    press(&mut pair, "Close");
    world.join_club(&mut pair);
    assert_eq!(world.paypal.charged().len(), 2);
}

#[test]
fn one_whose_money_was_given_back_is_over() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    world.paypal.refund_last(&name);
    world.paypal.cancel_there(&name);
    drop(pair);
    world.pass_to("2027-02-01T10:30");
    world.host();
    let pair = world.enter();
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    let sales = world.store.sales();
    assert_eq!(sales.len(), 1);
    assert!(matches!(&sales[0].outcome, Outcome::Declined(why) if why.contains("refunded")));
}

#[test]
fn a_first_payment_that_is_refused_gives_nothing_and_leaves_nothing_to_charge() {
    let world = World::new();
    let mut pair = world.enter();
    world.paypal.refuse_payments(true);
    prompt(&mut pair, "JoinClub");
    let name = go_to_agree(&mut pair);
    world.paypal.agree(&name);
    until(&mut pair, "the player is told", |pair| {
        message(pair).contains("did not go through")
    });
    press(&mut pair, "Close");
    until(&mut pair, "it is cancelled", |_| {
        world.stands(&name) == "CANCELLED"
    });
    world.paypal.refuse_payments(false);
    world.pass_to("2027-03-01T10:00");
    world.host();
    assert!(world.paypal.charged().is_empty());
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
}

#[test]
fn a_page_nobody_agrees_on_ends_the_prompt_and_never_charges() {
    let world = World::new();
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    let first = go_to_agree(&mut pair);
    let before = world.paypal.asked().len();
    let mut minutes = 0;
    while !message(&pair).contains("You have not agreed yet") {
        assert!(minutes < 25, "the prompt never ends");
        for _ in 0..12 {
            pair.server.pump_steps(300);
            pair.fed_frames(2);
        }
        minutes += 1;
    }
    let asked = world.paypal.asked().len() - before;
    assert!((5..=200).contains(&asked), "asked {asked} times");
    press(&mut pair, "Close");

    // Asked for again, the page of before is of no more use, whenever it is agreed on.
    prompt(&mut pair, "JoinClub");
    let second = go_to_agree(&mut pair);
    world.paypal.agree(&first);
    pair.fed_frames(A_WHILE);
    world.paypal.agree(&second);
    until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS);
    pair.fed_frames(A_WHILE);
    world.pass_to("2027-02-10T10:00");
    world.host();
    assert_eq!(world.paypal.charged().len(), 1);
    assert_ne!(world.stands(&first), "ACTIVE");
}

#[test]
fn a_server_that_stops_at_any_step_loses_nothing_and_charges_once() {
    // The store goes away after so many changes, which is where the server then stops.
    for changes in 0..6 {
        let world = World::new();
        let mut pair = world.enter();
        world.store.end_after(Some(changes));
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
        world.store.end_after(None);
        let mut pair = world.enter();
        match &page {
            Some(_) => until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS),
            None => pair.fed_frames(A_WHILE),
        }
        let charged = world.paypal.charged().len();
        assert_eq!(
            charged,
            usize::from(page.is_some()),
            "after {changes} changes"
        );
        world.now.set(world.now.get() + 30 * 60 * 1000);
        world.host();
        assert_eq!(
            world.store.sales().len(),
            charged,
            "after {changes} changes"
        );
        assert_eq!(world.paypal.charged().len(), charged);
    }
}

#[test]
fn an_answer_of_paypals_that_is_lost_charges_nobody_twice() {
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
        until(&mut pair, "it ends", |pair| label(pair, "Club") == ENDS);
        until(&mut pair, "it is cancelled", |_| {
            world.stands(&name) == "CANCELLED"
        });
        world.pass_to("2027-03-10T10:00");
        world.host();
        assert_eq!(world.paypal.charged().len(), 1, "{lost}");
    }
}

#[test]
fn the_same_player_on_two_servers_subscribes_once() {
    let world = World::new();
    let (mut one, mut other) = (world.enter(), world.enter());
    prompt(&mut one, "JoinClub");
    prompt(&mut other, "JoinClub");
    let name = go_to_agree(&mut one);
    // The other was offered it before the first began.
    press(&mut other, "Buy");
    until(&mut other, "it is refused", |pair| {
        message(pair).contains("Something changed meanwhile")
    });
    press(&mut other, "Close");
    world.paypal.agree(&name);
    until(&mut one, "it is had", |pair| label(pair, "Club") == RENEWS);
    world.now.set(world.now.get() + 2 * 60 * 1000);
    let [_, price, says] = prompt(&mut other, "JoinClub");
    assert_eq!(price, "");
    assert!(says.contains("You have this"), "{says}");
    until(&mut other, "the other server knows", |pair| {
        label(pair, "Club") == RENEWS
    });
    assert_eq!(world.paypal.charged().len(), 1);

    // Cancelled on the one, and looked at by both at once.
    press(&mut one, "Close");
    prompt(&mut one, "LeaveClub");
    press(&mut one, "Buy");
    until(&mut one, "it ends", |pair| label(pair, "Club") == ENDS);
    assert_eq!(world.stands(&name), "CANCELLED");
    assert_eq!(world.store.sales().len(), 1);
}

#[test]
fn a_player_who_pays_keeps_it_while_paypal_cannot_be_reached() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    world.paypal.break_down(true);
    world.pass_to("2027-03-05T10:00");
    until(&mut pair, "it is asked", |pair| {
        told(pair, "cannot be asked after") > 0
    });
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), RENEWS);
    drop(pair);
    let mut pair = world.enter();
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), RENEWS);

    // Cancelling is noted, and done once PayPal answers, with the player gone.
    prompt(&mut pair, "LeaveClub");
    press(&mut pair, "Buy");
    until(&mut pair, "the player is told", |pair| {
        message(pair).contains("could not be passed on to PayPal")
    });
    drop(pair);
    world.paypal.break_down(false);
    world.pass_to("2027-03-05T11:00");
    world.host();
    assert_eq!(world.stands(&name), "CANCELLED");
    assert_eq!(world.paypal.charged().len(), 2);
    assert_eq!(label(&world.enter(), "Club"), ENDS);
}

/// A player who came with a key and no account.
pub(super) fn guest() -> User {
    User {
        name: "Guest77".to_owned(),
        display_name: "Guest77".to_owned(),
        user_id: 77,
    }
}

/// What a client that is not ours may say.
fn say(pair: &Pair, what: u8, texts: &[&str]) {
    let player = pair.client.local_player().unwrap();
    let word = Word {
        what: SHOP + what,
        about: None,
        details: Details {
            numbers: vec![1.0; 4],
            texts: texts.iter().map(|&text| text.to_owned()).collect(),
        },
    };
    placewright_core::word::say(&pair.client.runtime.model().borrow(), player, word);
}

#[test]
fn a_guest_is_told_to_log_in_and_a_client_that_lies_gets_nothing() {
    let world = World::new();
    let mut pair = world.enter_by(till(&world.paypal), &guest());
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "");
    assert!(says.contains("Log in with an account"), "{says}");
    // It wants it all the same, cancels what it has not, and hands in what it made up.
    for number in 0..10 {
        for what in 0..16 {
            say(&pair, what, &[&number.to_string(), "I-MADEUP", "I-MADEUP"]);
        }
    }
    say(&pair, 0, &["bulk", "1"]);
    say(&pair, 0, &["cancel", "-5"]);
    say(&pair, 0, &["subscription", "EXP-1"]);
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    assert!(world.paypal.asked().is_empty());
    // A guest still buys once.
    let mut pair = world.enter_by(till(&world.paypal), &guest());
    assert_eq!(prompt(&mut pair, "BuyCoins")[1], "$3.00");

    // Another wants it twice at once: one begins.
    let mut pair = world.enter();
    prompt(&mut pair, "JoinClub");
    for _ in 0..5 {
        say(&pair, 1, &["1", ""]);
    }
    pair.fed_frames(A_WHILE);
    until(&mut pair, "one begins", |_| {
        world.paypal.subscriptions().len() == 1
    });
    pair.fed_frames(A_WHILE);
    assert_eq!(world.paypal.subscriptions().len(), 1);
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
}

#[test]
fn the_subscription_the_developer_named_counts_as_premium() {
    let world = World::new();
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Member"), "Roblox Premium: None");
    let [item, price, _] = prompt(&mut pair, "GetPremium");
    assert_eq!((&*item, &*price), ("Patron", "$9.99 each month"));
    let name = go_to_agree(&mut pair);
    world.paypal.agree(&name);
    let is_member = |pair: &Pair| label(pair, "Member") == "Roblox Premium: Premium";
    until(&mut pair, "the player is a member", is_member);
    assert_eq!(
        told(&pair, "server: PlayerMembershipChanged Ada Premium"),
        1
    );
    press(&mut pair, "Close");
    assert_eq!(
        lines_of(&pair.printed(), &["client:"]),
        ["client: PromptPremiumPurchaseFinished"]
    );
    assert_eq!(label(&pair, "Club"), NOT_JOINED);
    let ask = "local Market = game:GetService('MarketplaceService')\n\
               local player = game.Players:GetPlayers()[1]\n\
               local of = Market:GetRobloxSubscriptionDetailsAsync(player)\n\
               print('member', of.IsSubscribed, of.IsOriginExperience, of.StartTime:ToIsoDate(),\n\
                   player.HasRobloxSubscription)";
    let says = ["member true true 2027-01-31T10:00:00Z true"];
    pair.on_client(ask);
    pair.fed_frames(20);
    assert_eq!(lines_of(&pair.printed(), &["member"]), says);
    pair.on_server(ask);
    pair.fed_frames(20);
    assert_eq!(lines_of(&pair.server_printed(), &["member"]), says);
    drop(pair);

    let mut pair = world.enter();
    assert!(is_member(&pair), "{}", label(&pair, "Member"));
    world.paypal.cancel_there(&name);
    world.pass_to("2027-03-01T10:00");
    until(&mut pair, "it is over", |pair| !is_member(pair));
    assert_eq!(told(&pair, "server: PlayerMembershipChanged Ada None"), 1);
}

#[test]
fn with_none_named_premium_is_not_for_sale() {
    let mut world = World::new();
    world.pack = pack_with(|sales| sales.premium = None);
    let mut pair = world.enter();
    let [_, _, says] = prompt(&mut pair, "GetPremium");
    assert!(says.contains("not for sale"), "{says}");
    press(&mut pair, "Close");
    assert_eq!(label(&pair, "Member"), "Roblox Premium: None");
}

#[test]
fn what_the_game_no_longer_lists_can_still_be_cancelled() {
    let mut world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    drop(pair);
    world.pack = pack_with(|sales| sales.subscriptions.clear());
    let mut pair = world.enter();
    assert_eq!(label(&pair, "Club"), RENEWS);
    let [item, price, _] = prompt(&mut pair, "LeaveClub");
    assert_eq!((&*item, &*price), ("The club", "$4.99 each month"));
    press(&mut pair, "Buy");
    until(&mut pair, "it is cancelled", |_| {
        world.stands(&name) == "CANCELLED"
    });
}

const OWN: &str = "CoreGui.Subscriptions.Panel";

/// Opens the host's menu and closes it, as a player does to look what it has.
fn open_menu(pair: &mut Pair) {
    for open in [true, false] {
        pair.client.runtime.push_input(InputEvent::Menu(open));
        pair.fed_frames(150);
    }
}

fn has(pair: &Pair, path: &str) -> bool {
    find(&pair.client.runtime.model().borrow(), path).is_some()
}

/// What the panel the menu opens says of a subscription.
pub(super) fn listed(pair: &Pair, id: &str) -> [String; 3] {
    ["Item", "Price", "Stands"].map(|name| text(pair, &format!("{OWN}.List.{id}.{name}")))
}

/// Opens that panel from the menu.
pub(super) fn see(pair: &mut Pair) {
    open_menu(pair);
    assert!(pair.client.offers_subscriptions());
    pair.client.show_subscriptions();
    pair.fed_frames(150);
}

/// Cancels the club in that panel, by the prompt it opens.
pub(super) fn cancel_in_the_menu(pair: &mut Pair) {
    pair.click(&format!("{OWN}.List.{CLUB}.Cancel"));
    until(pair, "it is asked whether to cancel", |pair| {
        is_open(pair) && text(pair, &format!("{PANEL}.Title")) == "Cancel subscription"
    });
    assert!(!has(pair, OWN), "it gives way to the prompt");
    press(pair, "Buy");
    until(pair, "it is cancelled", |pair| {
        message(pair).contains("It is cancelled.")
    });
    press(pair, "Close");
    pair.fed_frames(150);
}

#[test]
fn the_menu_lists_what_the_player_has_and_cancels_it() {
    let world = World::new();
    let mut pair = world.enter();
    assert!(!pair.client.offers_subscriptions(), "there is none");
    let name = world.join_club(&mut pair);
    see(&mut pair);
    let says = [
        "The club",
        "$4.99 each month",
        "Renews on 28 February 2027.",
    ];
    assert_eq!(listed(&pair, CLUB), says);
    // The player thinks better of it, and is back at the list.
    pair.click(&format!("{OWN}.List.{CLUB}.Cancel"));
    until(&mut pair, "it is asked whether to cancel", is_open);
    press(&mut pair, "Close");
    pair.fed_frames(5);
    assert_eq!(world.stands(&name), "ACTIVE");
    assert!(has(&pair, OWN));

    cancel_in_the_menu(&mut pair);
    assert_eq!(world.stands(&name), "CANCELLED");
    assert_eq!(
        listed(&pair, CLUB)[2],
        "Cancelled. You have it until 28 February 2027."
    );
    assert!(!has(&pair, &format!("{OWN}.List.{CLUB}.Cancel")));
    assert_eq!(label(&pair, "Club"), ENDS);
    pair.click(&format!("{OWN}.Close"));
    pair.fed_frames(5);
    assert!(!has(&pair, OWN));
    world.pass_to("2027-02-28T10:01");
    open_menu(&mut pair);
    assert!(!pair.client.offers_subscriptions(), "it is over");
}

#[test]
fn the_menu_has_one_whose_payment_failed_and_that_the_game_no_longer_lists() {
    let mut world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    world.paypal.refuse_payments(true);
    world.pass_to("2027-02-28T10:05");
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
    drop(pair);
    world.pack = pack_with(|sales| sales.subscriptions.clear());
    let mut pair = world.enter();
    see(&mut pair);
    let [item, price, stands] = listed(&pair, CLUB);
    assert_eq!((&*item, &*price), ("The club", "$4.99 each month"));
    assert!(stands.contains("did not go through"), "{stands}");
    cancel_in_the_menu(&mut pair);
    assert_eq!(world.stands(&name), "CANCELLED");
    assert!(text(&pair, &format!("{OWN}.Message")).contains("You have no subscriptions"));
    assert!(!pair.client.offers_subscriptions());
}

#[test]
fn a_player_sees_and_cancels_their_own_alone_however_often_they_ask() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    drop(pair);
    let other = User {
        name: "Bob".to_owned(),
        display_name: "Bob".to_owned(),
        user_id: 43,
    };
    let mut pair = world.enter_by(till(&world.paypal), &other);
    assert!(!pair.client.offers_subscriptions());
    pair.fed_frames(150);
    // It names the other, a hundred times at once.
    let before = world.store.lists();
    for call in 1000..1100 {
        say(&pair, 9, &[&call.to_string(), "42", CLUB]);
    }
    pair.fed_frames(30);
    assert_eq!(world.store.lists(), before + 1);
    say(&pair, 0, &["cancel", "2718281828"]);
    until(&mut pair, "it is told", is_open);
    assert!(message(&pair).contains("You do not have this"));
    press(&mut pair, "Close");
    pair.client.show_subscriptions();
    pair.fed_frames(150);
    assert!(text(&pair, &format!("{OWN}.Message")).contains("You have no subscriptions"));
    assert_eq!(world.stands(&name), "ACTIVE");
}

#[test]
fn a_list_that_cannot_be_read_is_still_in_the_menu() {
    let world = World::new();
    let mut pair = world.enter();
    world.store.fail_lists(true);
    see(&mut pair);
    assert!(text(&pair, &format!("{OWN}.Message")).contains("cannot be read now"));
    world.store.fail_lists(false);
    open_menu(&mut pair);
    assert!(!pair.client.offers_subscriptions());
    let says = text(&pair, &format!("{OWN}.Message"));
    assert!(says.contains("You have no subscriptions"), "{says}");
}

#[test]
fn a_game_that_takes_no_payments_any_more_says_where_to_cancel() {
    let world = World::new();
    world.join_club(&mut world.enter());
    let mut pair = world.enter_with(None, &user());
    see(&mut pair);
    let [_, _, stands] = listed(&pair, CLUB);
    assert!(stands.contains("cancel it where you pay"), "{stands}");
    assert!(!has(&pair, &format!("{OWN}.List.{CLUB}.Cancel")));
    let [_, _, says] = prompt(&mut pair, "LeaveClub");
    assert!(says.contains("Cancel it where you pay"), "{says}");
}

#[test]
fn a_user_who_is_deleted_is_charged_no_more() {
    let world = World::new();
    let mut pair = world.enter();
    let name = world.join_club(&mut pair);
    drop(pair);
    let erase = || {
        let ask = |request| world.store.ask(request);
        erase_user(ask, GAME, UserId(42), &[], world.now.get()).unwrap()
    };
    assert!(erase() > 0, "one that may still be charged for is kept");
    world.paypal.break_down(true);
    let said = world.host().join("\n");
    assert!(said.contains("is to be cancelled and is not yet"), "{said}");
    world.paypal.break_down(false);
    world.now.set(world.now.get() + 30 * 60 * 1000);
    world.host();
    assert_eq!(world.stands(&name), "CANCELLED");
    assert_eq!(erase(), 0);
}

#[test]
fn a_place_played_from_its_file_subscribes_and_charges_nobody() {
    let world = World::new();
    let practice = || Box::<Practice>::default();
    let mut pair = world.enter_by(practice(), &guest());
    let [_, price, says] = prompt(&mut pair, "JoinClub");
    assert_eq!(price, "$4.99 each month");
    assert!(says.contains("You will not be charged"), "{says}");
    press(&mut pair, "Buy");
    until(&mut pair, "it is had", |pair| label(pair, "Club") == RENEWS);
    assert!(pair.client.take_shop_page().is_none());
    press(&mut pair, "Close");
    world.pass_to("2027-04-10T10:00");
    pair.fed_frames(A_WHILE);
    assert_eq!(label(&pair, "Club"), RENEWS);
    prompt(&mut pair, "LeaveClub");
    press(&mut pair, "Buy");
    until(&mut pair, "it ends", |pair| label(pair, "Club") == ENDS);
    world.pass_to("2027-05-01T10:00");
    until(&mut pair, "it is over", |pair| {
        label(pair, "Club") == NOT_JOINED
    });
    assert_eq!(world.store.sales(), []);
}

#[test]
fn a_game_played_alone_says_that_nobody_can_subscribe_there() {
    let world = World::new();
    let relay = relays::StandIn::new(&[]);
    let checkout = relay.relay().open(Box::new(relay.clone())).unwrap();
    let mut pair = world.enter_by(Box::new(checkout), &user());
    let [_, _, says] = prompt(&mut pair, "JoinClub");
    assert!(says.contains("cannot be bought"), "{says}");
}

#[test]
fn a_bulk_purchase_tells_that_nothing_of_it_is_for_sale() {
    let world = World::new();
    let mut pair = world.enter();
    let listens = |side: &str| {
        format!(
            "game:GetService('MarketplaceService').PromptBulkPurchaseFinished:Connect(\n\
             function(player, status, results)\n\
                 local first = results.Items[1]\n\
                 print('{side}', player.Name, status.Name, results.RobuxSpent, #results.Items,\n\
                     first.type.Name, first.id, first.status.Name)\n\
             end)"
        )
    };
    pair.on_client(&listens("bulk"));
    pair.on_server(&listens("bulk"));
    let buy = "local Market = game:GetService('MarketplaceService')\n\
               local player = game.Players:GetPlayers()[1]\n\
               local Of = Enum.MarketplaceProductType\n\
               Market:PromptBulkPurchase(player, {\n\
                   { Type = Of.AvatarAsset, Id = '16630147' },\n\
                   { Type = Of.AvatarBundle, Id = '182' },\n\
               }, {})\n\
               print(pcall(Market.PromptBulkPurchase, Market, player, {\n\
                   { Type = Of.AvatarAsset, Id = '1', PurchaseOptions = {\n\
                       { Type = Enum.PurchaseOption.TimedOption, Value = 1 } } } }, {}))";
    let said = pair.on_server(buy);
    assert!(said.concat().contains("no longer accepted"), "{said:?}");
    pair.fed_frames(20);
    assert!(message(&pair).contains("not for sale"));
    press(&mut pair, "Close");
    let says = ["bulk Ada Aborted 0 2 AvatarAsset 16630147 NotForSale"];
    assert_eq!(lines_of(&pair.printed(), &["bulk"]), says);
    assert_eq!(lines_of(&pair.server_printed(), &["bulk"]), says);
    let said = pair.on_client(buy);
    assert!(said.concat().contains("server"), "{said:?}");
}

#[test]
fn each_call_is_for_its_own_side_and_takes_an_id_as_text() {
    let world = World::new();
    let mut pair = world.enter();
    let on = |name: &str, args: &str| {
        format!(
            "local Market = game:GetService('MarketplaceService')\n\
             local player = game.Players:GetPlayers()[1]\n\
             print('said', pcall(Market.{name}, Market, {args}))"
        )
    };
    for name in [
        "GetUserSubscriptionStatusAsync",
        "GetUserSubscriptionDetailsAsync",
        "GetUserSubscriptionPaymentHistoryAsync",
    ] {
        pair.on_client(&on(name, "player, 'EXP-2718281828'"));
        pair.fed_frames(5);
        let said = lines_of(&pair.printed(), &["said"]).concat();
        assert!(said.contains("only be called from the server"), "{said}");
        pair.on_server(&on(name, "player, '2718281828'"));
        pair.fed_frames(5);
        let said = lines_of(&pair.server_printed(), &["said"]).concat();
        assert!(said.contains("is not the id of a subscription"), "{said}");
    }
    pair.on_server(&on("GetSubscriptionProductInfoAsync", "'EXP-2718281828'"));
    pair.fed_frames(5);
    let said = lines_of(&pair.server_printed(), &["said"]).concat();
    assert!(said.contains("only be called from the client"), "{said}");
}
