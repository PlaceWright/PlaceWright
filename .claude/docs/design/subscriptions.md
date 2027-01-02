# Subscriptions

Part of the [headless core design](../core-design.md), beside [purchases](purchases.md): what a player pays for each month, in a hosted game through PayPal or Google Play and in a single-player one through PayPal. **Proposed:** everything in this doc but these, which are decided:

- A subscription renews by itself each month until it is cancelled, by PayPal's Subscriptions service or by Google Play. PlaceWright makes what either needs for each; the developer makes nothing by hand.
- Three kinds of game are to sell them: hosted with PayPal, hosted with Google Play, and [single-player](#in-a-game-played-alone).
- In a hosted game a guest cannot subscribe: the prompt tells them to log in with an account first. Guests buy everything else as before.
- The developer may name one subscription that counts as Roblox Premium. Its subscribers read as Premium members, and the game's Premium prompts offer it. With none named nobody is a member, and the prompt says that it is not for sale.
- In the single-player game anyone may subscribe, with no login and nothing restored after a lost save. What they pay for lasts offline to the end of the paid month. The prompt says before they pay that PayPal goes on charging them if they lose the save.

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
| Google's side | `crates/payments/src/google_play/subscriptions.rs`; sending them there, `catalog.rs` |
| The app's store | `crates/player/src/machine/store.rs`, `Billing.java` |
| Renewals of players who are away | `crates/payments/src/renewals.rs`, `crates/server/src/coordinator/renewing.rs` |
| The scripts' side and the prompts | `crates/script/src/market/subscriptions.rs` |
| The list in the game's menu | `crates/script/src/market/listing.rs`, `crates/client/src/subscribed.rs` |
| Cancelling every one of a game | `crates/payments/src/renewals/all.rs`, `crates/server/src/commands/subscriptions.rs` |
| Played alone | `crates/payments/src/relay/monthly.rs`, `crates/payments/relay/` |

Through Google Play the player pays in the app's own store, and the server hears of it from the phone. [That is below](#in-google-play).

## The record

There is one for each user and subscription, in an ordered store of the game's data store that no script can name, so two servers cannot begin the same one twice: each write is over the version that was read. It holds the provider and its names for the subscription and its terms, the price agreed to, how far it has come, and up to 20 payments with the month each is for.

| `Standing` | Means | May be charged |
|---|---|---|
| `Made` | Written down, and PayPal's page not shown | No |
| `Pending` | The player may agree | No |
| `Agreed` | PayPal is told to begin | Yes |
| `Active` | It renews | Yes |
| `Suspended` | PayPal has stopped it and not ended it | Yes |
| `Cancelled`, `Over` | Nothing more is taken | No |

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

## In Google Play

```text
script: PromptSubscriptionPurchase
  -> game server: reads the record; writes the new one (Made, then Pending)
  -> app: Google's price; Google's own screen; the player pays
  <- app: the token of the purchase
  -> game server: writes the token (Agreed)
     game server -> Google: whose is it, to what, and how does it stand?
     game server -> Google: acknowledged
  <- game server: Active; the line in the history of sales
```

**Google is believed and the phone is not.** A token is taken for a record that waits for one, and then Google's answer must name one of the game's apps, this subscription, the base plan `monthly` and this user's [account id](google-play.md#a-hosted-game), a hash that tells nothing of who they are. Anything else is not acknowledged, and is counted as [a token refused](purchases.md#a-store-of-the-device). A record has one token, and one that was used and is over gives nothing to the next.

**Acknowledging.** Google [gives the money back after 3 days](https://developer.android.com/google/play/billing/lifecycle/subscriptions) if nobody acknowledges a purchase. The token is written first, and `placewright-renewing` goes on from there each minute, so a server that stops, an app that closes and an answer that is lost change nothing. What the app could not hand in it hands in when the player next joins. If that is later than 3 days, Google has given the money back and the player has nothing.

| Google says | `Standing` | The player |
|---|---|---|
| `PENDING`: to be paid, as in cash | `Agreed` | Has nothing yet, and is told that it is on its way |
| `ACTIVE` | `Active` | Has it |
| `IN_GRACE_PERIOD`: a renewal failed and is tried again | `Active`, failed | Has it until Google says, and is told |
| `ON_HOLD`: the same, later | `Suspended`, failed | Does not have it. It comes back if it is paid |
| `PAUSED`: the player lets it rest | `Suspended` | Does not have it until it goes on |
| `CANCELED`, or renewing turned off | `Cancelled` | Has it to the end of what is paid |
| `EXPIRED`, `PENDING_PURCHASE_CANCELED` | `Over` | Does not have it |

- **How long it lasts is what Google says**, its `expiryTime`, and not a month from the payment.
- **A refund ends it at once** as with PayPal, whether or not the developer revokes it in Play Console. One that is refunded and not revoked goes on being charged until it is cancelled.
- **One cancelled in Google Play can be taken back there** until it ends, so it is asked after once more as it does.
- **Cancelling here is for good**: [`cancel`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.subscriptionsv2/cancel) with `DEVELOPER_REQUESTED_STOP_PAYMENTS`, which the player cannot take back in Google Play, as they cannot with PayPal. Every place a subscription is cancelled at uses it, in each state that may be charged, so nobody is sent to Google's own page.
- **A user deleted before theirs was acknowledged** has it cancelled and not acknowledged, so Google gives the money back.
- **Payments** are read from [`orders`](https://developers.google.com/android-publisher/api-ref/rest/v3/orders/batchget), with what the player paid in their own currency. Google names only the last, so of several months nobody asked about, the history has the last. One Google has no order for is written with no amount.
- **A test purchase** is a line with no amount, and the server's log says that nobody paid. For a licence tester [a month is 5 minutes](https://developer.android.com/google/play/billing/test/subscriptions) and there are 6 at most.

**One Google account has each subscription once**, whoever plays. A second user of the game on that account is refused by Google while the first's renews. Once the first's is cancelled the second may buy it, and Google then ends the first's: that player loses what was left of their month, at the latest a day after.

**Google's limits** are [3,000 calls a minute](https://developers.google.com/android-publisher/quotas) for each kind. A look takes two, one of a subscription and one of an order, so the thread's one look a day and one at each renewal serve very many. `voidedpurchases`, of which there are fewer, is not used.

### Across providers

There is one record for a user and a subscription, whoever takes the money. So one who subscribed on a computer has it on their phone, cancels it there by the same prompt, and cannot buy it again, and the other way round. Once it is over they may begin it through either.

**On Android no other way to pay is named.** [Google's policy](https://support.google.com/googleplay/android-developer/answer/9858738) lets a player use what they bought elsewhere, and forbids an app to lead them to another payment method. So the app says "the place where you pay for it" of PayPal, with no link, and shows the price only of what they have already. Its [rules for subscriptions](https://support.google.com/googleplay/android-developer/answer/9900533) ask that the price, how often it is charged and how to cancel are said before the player pays, which the prompt does.

### Sending them to Google Play

`catalog::send` sends each with a price beside the [products and passes](google-play.md#the-products-in-google-play), as `subscription_<number>` with one base plan, `monthly`: a month, renewing, with a price for each country, and turned on. One made without it in Play Console is given it. Other base plans, free trials, offers and benefits made there stay, and the app sells none of them.

- **A new price is for new subscribers.** `Prices::Keep` leaves it. `Prices::Reset` changes the base plan, and Google [keeps those who subscribe already at their own price](https://developer.android.com/google/play/billing/price-changes), in a group apart, until somebody moves them. That takes `migratePrices` or Play Console, and nothing here does it.
- **Subscribing again in Google Play is turned off.** Google would sell it there with no word to the game.
- **The days of grace and of hold are Google's own**, 7 days in which the player has it and then up to 60 in all in which they do not. A developer may change them in Play Console, and they stay. Pausing can be turned off only there.

### Google's pages gone by

Of the API: [`purchases.subscriptionsv2`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.subscriptionsv2) and its `cancel` and `revoke`, [`purchases.subscriptions.acknowledge`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.subscriptions/acknowledge), [`orders`](https://developers.google.com/android-publisher/api-ref/rest/v3/orders), [`monetization.subscriptions`](https://developers.google.com/android-publisher/api-ref/rest/v3/monetization.subscriptions) with its `patch`, `basePlans.activate` and `basePlans.migratePrices`, and the API's discovery document. Of the library: [subscriptions](https://developer.android.com/google/play/billing/subscriptions), [their life](https://developer.android.com/google/play/billing/lifecycle/subscriptions), [price changes](https://developer.android.com/google/play/billing/price-changes), [integrating](https://developer.android.com/google/play/billing/integrate) and [testing](https://developer.android.com/google/play/billing/test/subscriptions). Of the policies: the two above and [the questions on payments](https://support.google.com/googleplay/android-developer/answer/10281818).

**Nothing was tried with Google.** Not verified: that it takes the base plan as sent, which fields `orders` has of a renewal, what it answers to `cancel` on hold or paused, and the app's half on a phone.

## The prompt

It says the price each month, that it is taken by itself until cancelled, and how to cancel: open the same prompt again, or use the provider. A player who has it sees until when it is paid and **Cancel subscription**. `PromptCancelSubscription` opens the same question at once. One that the game no longer lists can be cancelled too, as long as a script opens its prompt; its id is enough.

On Android the price is Google's own, asked for by the app. In the single-player game on Android, and where no provider serves the player's platform, it says that it cannot be bought there. In the single-player game on a computer it says too [what a lost save costs](#in-a-game-played-alone). A place played from its file charges nobody: it says so, and its month is over after a month by the clock.

**If payments are turned off or a provider's settings are removed**, nobody asks after the subscriptions there are, and the provider goes on charging for them. The developer is told to [cancel them all](#cancelling-every-one) first. The menu and the prompt tell a player to cancel where they pay for it.

## In the game's menu

The [core menu](core-menu.md) has a **Subscriptions** row, so that a player finds and cancels theirs though the game has no button for it. It opens a panel of the client's own, the same in the native player, the browser and the Android app: each subscription with its name, its price each month, and when it renews or ends. **Cancel** is beside each that may still be charged for and is not being cancelled already, one whose payment failed and one the game no longer lists among them. It opens the prompt `PromptCancelSubscription` does, and the panel comes back after it.

- **The row is there unless the server has said that the player has none.** So it is there before the server has answered, and when it cannot read them. A game that hides the menu has no row, and needs a button of its own.
- **The server says what is listed**, from the store, and for the user it knows the client to be: what a client asks names nobody. It answers one question of a player at a time, and the next a second after. Others are dropped, and the client asks again. It asks as the player joins, as the menu opens and after each prompt.

## Cancelling every one

`placewright-server subscriptions cancel-all` is for a developer who closes the game or takes a provider out of it. It finds the game, its data store and its payment settings as `run` or `agent` does, from `server.toml` or the same flags, and a coordinator's `server.toml` is refused, as it has no payment settings. With `--payments` it works after they are taken out of `server.toml`.

1. Without `--yes` it says how many may still be charged for, and of how many players, and changes nothing.
2. With it, all are written down as to be cancelled before a provider is asked for the first, so the servers go on with them if the command is stopped. One whose player has not agreed yet is ended, so no server has it begin.
3. Each is cancelled as `placewright-renewing` does it, over the version that was read, and tried up to 5 times while others change it. Once they have failed without a break for a minute no more is asked.
4. They are gone through up to 3 times, and then counted once more. What is left is named with the provider's name for it, or its last payment's, and why, and the command ends with an error. To give it again is always safe.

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

[Erasing](account-deletion.md) a user marks each subscription that may still be charged to be cancelled, and the record stays. `placewright-renewing` has the provider cancel it, and only then removes the record. One that fails is tried again each 10 minutes, and each time the server's log names it and says that it may still be charged for, so that the developer can cancel it there. The store counts it among the keys that are left.

## In a game played alone

Through PayPal by the [relay](purchase-relay.md#subscriptions), which answers each question with a receipt it signs. The record is in the save, and the scripts' side, the prompts and the menu are the same code as in a hosted game.

**The record is believed as far as its last receipt says.** Each time it is read, offline too, the receipt is checked with the key in the game's build: its signature, and that it names this game, user, order, item and payment (`relay/monthly.rs`). What is paid is cut to the day in it. With no good receipt nothing that was paid counts, and the relay is asked anew. It is still known to be charged for, so that it can be cancelled.

| When | The player |
|---|---|
| Offline, in a paid month | Has it |
| Offline, the month over | Does not have it. The prompt says until when they did, that it renews by itself and that it comes back once the game is online; the menu says to go online. The relay is tried each minute |
| Online, the month over, and the relay says that it is active with no payment yet | Has it for 3 days at most, and never longer than an hour after the relay last said so |
| Cancelled | Has it to the end of the month |
| Cancelled with no network | Is told that PayPal does not know yet, that the game tries again whenever they play, and how to cancel there |
| Refunded, or a renewal failed | Does not have it, once the relay has said so |

**The clock.** A receipt says when it was signed, and no time before that is believed. A month that was seen to end is noted in the save, so it stays over when the clock is set back. A clock that is far ahead is told to the player.

**What is not prevented**, as with [what is bought once there](purchase-relay.md#what-it-may-do), or because nobody can be asked offline:

- A changed game gives itself anything.
- One who stays offline and sets the clock back before the month is seen to end has it for longer.
- A whole save copied to another machine has it there too, to the end of the month offline, and for as long as it is paid online: it is the same player to everyone. A receipt alone, in another save, is for another order and is refused.
- A save from before a refund or a cancel lasts offline to the end of that month. Online it is put right.

**Losing the save** is told before the player pays, with how to cancel at PayPal. Nothing in the game erases a save but **Delete account** in a game with logins. That marks the subscription to be cancelled, as [in a hosted game](#deleted-accounts), and `placewright-renewing` runs beside such a game to do it; the player is told that it happens once the game is online.

**While it [takes in friends](roles.md#taking-in-friends)** the game sells nothing and asks after nothing.

**An older relay** answers 404 to `/subscriptions`. The player is told that subscriptions cannot be bought now, the log says that the relay has to be deployed again, and the packager and the wizard call it out of date.

**Cancelling every one:** `placewright-cli cancel-subscriptions <placewright.toml> [--yes]` (`crates/payments/src/paypal/closing.rs`, `crates/cli/src/subscriptions.rs`), with the developer's own PayPal secret. The records are with the players, so it goes by PayPal's [list of subscriptions](https://developer.paypal.com/docs/api/subscriptions/v1/#subscriptions_list) for the plans of the products the relay made, and reads each before it cancels it. Without `--yes` it only counts. The relay offers nothing of this.

**On Android it is not sold.** What Google signs for the app has no day on which it ends, and is as good after a refund or the end as before; only the phone's own unsigned list says that one is active, and the app cannot cancel. It would take a relay that asks Google with a service account.

## Tests

None reaches PayPal or Google. `crates/payments/src/stand_in/subscriptions.rs` stands in for it, with a clock that the test moves: it renews, fails, refunds, loses answers and is away. `crates/player/src/tests/purchases_subscriptions.rs` plays [the fixture place](../purchases-place.md) through it: begun and renewed, cancelled in the game and at PayPal, a failed renewal and first payment, a refund, a page nobody agrees on, a server that stops at each step, two servers at once, a guest, a client that lies, Premium, one no longer listed, a deleted user, a place played from its file, and the menu's list. `purchases_monthly_alone.rs` has those of a game played alone, with the relay's stand-in before PayPal's and a clock of the player's own: offline past the end of a month, the clock set back, cancelled with no network, a save that stops at each step, an old relay, and receipts that are another's, changed or old. `crates/payments/relay/tests/subscriptions.test.mjs` runs the relay's own half. `renewals.rs` has those of players who are away, and `renewals/tests/all.rs` cancelling all: 130 of them, PayPal away midway, a run that is stopped, servers that change a record meanwhile, and one that begins as it runs. `crates/server/tests/run.rs` gives the command beside a running server.

`google_play/stand_in/monthly.rs` stands in for Google's subscriptions with a clock too: it renews, tries again, holds, pauses, expires and gives back what nobody acknowledged. `crates/player/src/tests/purchases_monthly_google.rs` plays the place on a phone through it: a server that stops at each step, each lost answer, an app that closes, each state above, a refund, cancelling from each place, tokens made up, of another and used before, two users of one Google account, two servers, a guest, Google away, and a player who pays through one provider and plays where the other serves. `google_play/tests.rs` has what is sent to Google Play.
