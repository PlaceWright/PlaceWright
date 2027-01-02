# Subscriptions

Part of the [headless core design](../core-design.md), beside [purchases](purchases.md): what a player pays for each month, in a hosted game through PayPal. **Proposed:** everything in this doc but these, which are decided:

- A subscription renews by itself each month until it is cancelled, by PayPal's Subscriptions service. PlaceWright makes what PayPal needs for each; the developer makes nothing by hand.
- Three kinds of game are to sell them: hosted with PayPal, hosted with Google Play, and single-player. The first is built, and [the others](#to-come) are not.
- In a hosted game a guest cannot subscribe: the prompt tells them to log in with an account first. Guests buy everything else as before.
- The developer may name one subscription that counts as Roblox Premium. Its subscribers read as Premium members, and the game's Premium prompts offer it. With none named nobody is a member, and the prompt says that it is not for sale.
- In the single-player game anyone is to subscribe, with no login and nothing restored after a lost save, and what they pay for is to last offline to the end of the paid month.

What holds of [every purchase](purchases.md) holds here: nothing is given on the client's word, prices are real money, and every call goes out from the game's own servers.

## How one goes

```text
script: PromptSubscriptionPurchase
  -> game server: reads the record; may this user subscribe?
  -> client: the prompt, with the price, that it renews and how to cancel; the player presses Buy
  -> game server: writes the record (Made)
     game server -> PayPal: the product and the plan, found or made; a subscription on it
  -> game server: writes PayPal's name for it (Pending)
  -> client: PayPal's page in the browser; the player agrees, and nothing is charged
     game server -> PayPal: agreed?
  -> game server: writes that it is to begin (Agreed)
     game server -> PayPal: activate; PayPal takes the first payment
  <- game server: Active; the line in the history of sales; UserSubscriptionStatusChanged
```

| Part | Where |
|---|---|
| The record, its dates, and what it comes to at a time | `crates/roles/src/purchases/subscriptions.rs`, `calendar.rs` |
| PayPal's side | `crates/payments/src/paypal/subscriptions.rs` |
| Renewals of players who are away | `crates/payments/src/renewals.rs`, `crates/server/src/commands/renewing.rs` |
| The scripts' side and the prompts | `crates/script/src/market/subscriptions.rs` |
| The list in the game's menu | `crates/script/src/market/listing.rs`, `crates/client/src/subscribed.rs` |
| Cancelling every one of a game | `crates/payments/src/renewals/all.rs`, `crates/server/src/commands/subscriptions.rs` |

## The record

There is one for each user and subscription, in an ordered store of the game's data store that no script can name, so two servers cannot begin the same one twice: each write is over the version that was read. It holds the provider and its names for the subscription and its terms, the price agreed to, how far it has come, and up to 20 payments with the month each is for.

| `Standing` | Means | May be charged |
|---|---|---|
| `Made` | Written down, and PayPal's page not shown | No |
| `Pending` | The player may agree | No |
| `Agreed` | PayPal is told to begin | Yes |
| `Active` | It renews | Yes |
| `Suspended` | PayPal has stopped it and not ended it | Yes |
| `Cancelled`, `Ended` | Nothing more is taken | No |

- **The player has it** to the end of the month that is paid, cancelled or not. A month ends on the day of the month it began, or the month's last. A renewal that has not been seen yet keeps it for **3 days** more, and for as long as PayPal cannot be reached, unless PayPal said that it failed.
- **A renewal that fails ends it** until a payment goes through. PayPal [tries a failed payment again every 5 days, twice at most](https://developer.paypal.com/subscriptions/payment-failure-retry), and then counts it as failed. It is told to suspend the subscription at the first that counts, and to add nothing unpaid to a later bill. A try that succeeds gives the month. Until then the player may cancel it in the prompt, and subscribe anew.
- **A refund ends it at once**, and is a line of the history.
- **A new one is begun only when nothing of the old can be charged**, and none of what was paid for it is left.

**What a stop or a lost answer does.** Each step is written before PayPal is asked, and each `POST` has a `PayPal-Request-Id` made from the record, so a repeat gives the first one's answer. A page left open and agreed to later charges nobody, as only a server that finds its own record waiting activates it. `custom_id` holds the game, the user and the record's part, and with the plan it is checked on each answer: a subscription of somebody else is refused.

## Who asks PayPal, and when

The game server asks for the players it has:

| When | PayPal is asked |
|---|---|
| A player joins | If it was not for 5 minutes |
| A prompt opens | If it was not for a minute |
| The player is at PayPal's page | After 3 to 15 seconds; with the prompt closed, 15 seconds to 10 minutes |
| They play on | Each hour, and 90 seconds after the paid month ends |
| A script asks for a status | Only where the month is over and PayPal was not asked since. The record is read again after 20 seconds |

`placewright-renewing`, a thread of `placewright-server run` and of each `agent`, looks each minute for records that are due, whoever is playing: a quarter of an hour after a month ends and at least once a day before, each 15 minutes for 3 hours after that and then each 6 hours, each 10 minutes for one to be cancelled. That is how renewals, and what was cancelled on PayPal's own site, are seen and put in the history. Any number of machines may do it: each record is claimed for 15 minutes first. A coordinator alone runs none.

PayPal [publishes no number for its limits](https://developer.paypal.com/api/rate-limiting) and recommends [webhooks](https://developer.paypal.com/subscriptions/webhooks), which would need a public address.

## At PayPal

By the [Catalog Products](https://developer.paypal.com/api/catalog-products/v1) and [Subscriptions](https://developer.paypal.com/api/subscriptions/v1) APIs, both version 1. The account must be a [business account](https://developer.paypal.com/subscriptions/integrate).

- **A product and a plan are made when the first player subscribes**, by the server they are on. The product is found again by a mark in its description, `Monthly subscription EXP-n of game G`, and the plan among the product's active ones by its price, that it is monthly and that it has no fee. So a second run, server or build makes no second one. Two servers that make one at once send the same request id, which PayPal [keeps for 72 hours](https://developer.paypal.com/api/rest/reference/idempotency).
- **The sandbox and live are apart**: each has its own products and plans, and a record says which it was begun in. A server in the other mode never asks for it.
- **A new price or currency is a new plan, for new subscribers.** Those who have one stay on theirs, at the price they agreed to. PayPal can [change a plan's price for all its subscribers](https://developer.paypal.com/subscriptions/change-price), who are told by email 10 days before and are not asked, and nothing here does that. A new name is shown in the game and changes nothing at PayPal.
- **`user_action` is `CONTINUE`**, by which PayPal activates nothing until it is told to. Its page says to continue, not to subscribe. It is part of `application_context`, which the reference marks deprecated and gives nothing in place of for this.
- **Payments** are read from the subscription's transactions of the last 190 days at most, as one may be refunded long after.
- **Cancelling** is taken by PayPal from an active or suspended subscription alone. One it refuses is read again, and is done if it was ended meanwhile.
- **Nothing was tried with PayPal**, in the sandbox or live. The tests stand in for its servers with the answers its documentation gives. Not verified: what its page says of a subscription begun with `CONTINUE`, how soon the first payment shows, and that searching by description finds a product at once.

## The prompt

It says the price each month, that it is taken by itself until cancelled, and how to cancel: open the same prompt again, or use PayPal. A player who has it sees until when it is paid and **Cancel subscription**. `PromptCancelSubscription` opens the same question at once. One that the game no longer lists can be cancelled too, as long as a script opens its prompt; its id is enough.

On Android and in the single-player game it says that it cannot be bought there. A place played from its file charges nobody: it says so, and its month is over after a month by the clock.

**If payments are turned off or PayPal's settings are removed**, nobody asks after the subscriptions there are, and PayPal goes on charging for them. The developer is told to [cancel them all](#cancelling-every-one) first. The menu and the prompt tell a player to cancel where they pay for it.

## In the game's menu

The [core menu](core-menu.md) has a **Subscriptions** row, so that a player finds and cancels theirs though the game has no button for it. It opens a panel of the client's own, the same in the native player, the browser and the Android app: each subscription with its name, its price each month, and when it renews or ends. **Cancel** is beside each that may still be charged for and is not being cancelled already, one whose payment failed and one the game no longer lists among them. It opens the prompt `PromptCancelSubscription` does, and the panel comes back after it.

- **The row is there unless the server has said that the player has none.** So it is there before the server has answered, and when it cannot read them. A game that hides the menu has no row, and needs a button of its own.
- **The server says what is listed**, from the store, and for the user it knows the client to be: what a client asks names nobody. It answers one question of a player at a time, and the next a second after. Others are dropped, and the client asks again. It asks as the player joins, as the menu opens and after each prompt.

## Cancelling every one

`placewright-server subscriptions cancel-all` is for a developer who closes the game or takes PayPal out of it. It finds the game, its data store and its payment settings as `run` or `agent` does, from `server.toml` or the same flags, and a coordinator's `server.toml` is refused, as it has no payment settings. With `--payments` it works after they are taken out of `server.toml`.

1. Without `--yes` it says how many may still be charged for, and of how many players, and changes nothing.
2. With it, all are written down as to be cancelled before PayPal is asked for the first, so the servers go on with them if the command is stopped. One whose player has not agreed yet is ended, so no server has it begin.
3. Each is cancelled as `placewright-renewing` does it, over the version that was read, and tried up to 5 times while others change it. Once PayPal has failed without a break for a minute it is asked no more.
4. They are gone through up to 3 times, and then counted once more. What is left is named with PayPal's name for it and why, and the command ends with an error. To give it again is always safe.

The records are read in the order of their keys, which no renewal changes, so none is passed over. Nothing is refunded, and what is paid lasts.

**New ones may begin while it runs, where the game still sells them.** Nothing stops that but the developer, who is told to take the prices out first and start the new servers, and the last count finds those that began meanwhile. One its player has just agreed to cannot be cancelled before it begins. It is told as left, is cancelled as soon as it begins, and is given up after 4 days.

## Roblox Premium

`premium = "EXP-..."` in `[purchases]` names the subscription. While a user has it `Player.MembershipType` is `Premium` and `HasRobloxSubscription` true. Both arrive just after the player does, since the record is read first, and `PlayerMembershipChanged` fires then. `PromptPremiumPurchase` and `PromptRobloxSubscriptionPurchase` open its prompt.

## Scripts

| Member | Here |
|---|---|
| `PromptSubscriptionPurchase`, `PromptCancelSubscription` | From either side, a client for its own player |
| `PromptSubscriptionPurchaseFinished` | With whether the prompt ended in a subscription |
| `GetUserSubscriptionStatusAsync` | `IsSubscribed` and `IsRenewing`, server only |
| `GetUserSubscriptionDetailsAsync` | `SubscriptionState`, `NextRenewTime`, `ExpireTime` and `ExpirationDetails`, server only |
| `GetUserSubscriptionPaymentHistoryAsync` | The last year, the newest first, server only |
| `Players.UserSubscriptionStatusChanged` | When either answer of the status changes, for a player in this server |
| `GetSubscriptionProductInfoAsync` | From the project's list, client only. `DisplayPrice` is `$4.99`, `PriceTier` its cents, and `PriceInRobux` 0 for one priced in money |
| `PromptBulkPurchase` | Server only. What it can hold is Roblox's own goods, so the prompt says that nothing is for sale, and `PromptBulkPurchaseFinished` has `Aborted` and `NotForSale` for each |

`PolicyService` says `IsEligibleToPurchaseSubscription` of everyone in a game that has one for sale.

## Deleted accounts

[Erasing](account-deletion.md) a user marks each subscription that may still be charged to be cancelled, and the record stays. `placewright-renewing` has PayPal cancel it, and only then removes the record. One that fails is tried again each 10 minutes, and each time the server's log names it and says that it may still be charged for, so that the developer can cancel it at PayPal. The store counts it among the keys that are left.

## To come

**Google Play, in a hosted game.** `subscribes` and `Teller::tend` of `crates/payments/src/google_play`, with Google's subscription purchases in place of its product ones, and acknowledging in place of consuming; base plans in `catalog.rs`, which today sends products and passes alone; and the app's store asking for and buying a subscription (`device.rs`). The record has a place for the token, and its amount may be none, as Google sets the price. Google needs an account id given at the purchase to tell whose it is.

**The single-player game.** The relay's `/subscriptions` beside its orders (`relay/paypal.mjs`, which has the calls of an order alone), its package's list (`relay/package.rs`), and a receipt it signs with the day to which a month is paid. The `Checkout` there says `wants_account` false, and the record is in the save. What is left offline is the grace time: there it is to be none, as benefits end with the paid month.

The wizard and the packager ask `Provider::subscribes`, and say where nobody can subscribe yet.

## Tests

None reaches PayPal. `crates/payments/src/stand_in/subscriptions.rs` stands in for it, with a clock that the test moves: it renews, fails, refunds, loses answers and is away. `crates/player/src/tests/purchases_subscriptions.rs` plays [the fixture place](../purchases-place.md) through it: begun and renewed, cancelled in the game and at PayPal, a failed renewal and first payment, a refund, a page nobody agrees on, a server that stops at each step, two servers at once, a guest, a client that lies, Premium, one no longer listed, a deleted user, a place played from its file, a game played alone, and the menu's list. `renewals.rs` has those of players who are away, and `renewals/tests/all.rs` cancelling all: 130 of them, PayPal away midway, a run that is stopped, servers that change a record meanwhile, and one that begins as it runs. `crates/server/tests/run.rs` gives the command beside a running server.
