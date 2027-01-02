# Purchases

What a game sells for Robux on Roblox it sells for real money here, through `MarketplaceService` and the payment providers of the developer's choice, each for the platforms it serves. They are PayPal, for Windows, Linux and browsers, and [Google Play](google-play.md), for Android. What is paid each month is in [subscriptions](subscriptions.md), which goes by what is here.

**Proposed:** everything in this doc but these, which are decided:

- Prices are shown as real money and never as Robux or a currency of the game's: a price in Robux times what the developer says one Robux is worth, 0.01 in USD unless they say otherwise. 300 Robux is `$3.00`. On [Android](../android.md#purchases) the price is Google Play's own.
- A game sells through Google Play Billing on Android and nowhere else, and through no other provider there.
- With PayPal alone, players on Android are refused purchases, with words that say so; with Google Play alone, the others are; with both, each player pays through that of their platform.
- A provider is a module of its own behind an interface, so that others are easily added.
- The products and passes a game sells are found in its places as [the ids of places](../packager.md#which-id-each-place-has) are, looked up on Roblox, and kept in a list the developer can change; that list is what the game reads.
- In a hosted game a purchase is never given on the client's word.
- A hosted game reaches PayPal by its REST Orders API, with a client id and a secret. Every call goes out from the game's own servers: nothing outside has to reach them.
- The single-player game sells through PayPal too, by a serverless [relay](purchase-relay.md) that the wizard deploys, on Cloudflare or one other host.
- [Subscriptions](subscriptions.md) renew by themselves, need a login in a hosted game, and one of them may count as Roblox Premium.
- The wizard asks for what the chosen outputs need, for a server, the single-player game or both, and leads the developer through setting up PayPal, the relay's host and the keys.

## Who does what

The game server here is the developer's for a hosted game. In the single-player game it is the one inside the game, and the provider is reached through the [relay](purchase-relay.md): the rest is the same.

```text
script: PromptProductPurchase
  -> game server: what it is, what it costs, whether it may be bought
  -> client: the prompt; the player presses Buy
  -> game server: writes the order in the game's data store
     game server -> provider: begin a payment; its name for the payment goes in the order
  -> client: opens the provider's page in the player's browser; the player agrees there
     game server -> provider: has the player agreed? then takes the money
  <- game server: marks the order paid; gives the pass, or asks ProcessReceipt
```

Through a [store of the player's device](#a-store-of-the-device) there is no page:

```text
  -> client: what the store calls it; the store says its price; the player presses Buy
  -> game server: writes the order
  -> client: has the store sell it, for this order and this account
  <- client: the token the store gave for the purchase
  -> game server: writes the token in the order
     game server -> provider: is the token good, and of this order? then finishes the purchase
  <- game server: marks the order paid; gives the pass, or asks ProcessReceipt
```

| Part | Where |
|---|---|
| Orders, money and the `Checkout` a game server takes payments with | `crates/roles/src/purchases/` |
| What a player plays on, and the interface of a device's store | `crates/roles/src/purchases/platform.rs`, `device.rs` |
| Providers, the list of what is sold, the `Till` and the `Cashier` at work on a thread of its own | `crates/payments` |
| The relay, its hosts and what deploys it | `crates/payments/relay`, `src/relay`, `src/hosts` |
| [Google Play](google-play.md) | `crates/payments/src/google_play` |
| `MarketplaceService`, both sides, and what becomes of an order | `crates/script/src/market/` |
| [Subscriptions](subscriptions.md) | `subscriptions.rs` in `crates/roles/src/purchases`, `crates/payments/src/paypal`, `crates/payments/src/google_play` and `crates/script/src/market`; `crates/payments/src/renewals.rs` |
| The default prompt | `crates/client/src/shop.rs` |
| Finding ids | `crates/packager/src/purchases.rs` |
| Looking them up | `crates/download/src/sold.rs`, `open_cloud.rs` |
| The wizard's step | `crates/wizard/src/screens/purchases.rs`, `setup.rs`, `state/purchases.rs`, `setup.rs` |

## Who a player pays through

A provider says which platforms it serves: `Desktop`, `Browser` or `Android`, where a browser on a phone is `Browser`. The server goes by each player's platform, through the first of the game's providers that serves it, since a phone and a computer share a server. Where none does, the prompt says so: `Nothing can be bought in this game on Android.`, or `on a computer` or `in a browser`. The words name no other way to pay, as Google Play [does not let an app lead its players to one](https://support.google.com/googleplay/android-developer/answer/9858738?hl=en).

- **The client says its platform as it joins**, in [`Join`](client-and-server.md#joining-a-server), so that the server knows it before any script can prompt. It is the platform the client was built for.
- **A client that lies** is shown another provider, and is given nothing by it: every provider is asked by the server whether it was paid.
- **The order keeps its provider's name**, so one begun on a phone is asked after where it was paid, by whichever server and whatever the player plays on next. A server with no settings for that provider keeps the order, and says so in its log. An order from before orders had the name was paid on a page.

## Orders

An order is one entry of the game's data store, in a store whose name is longer than a script may give one, so no script reads or writes it. It holds what is bought, its price in Robux, the amount asked, the place, the time, the provider it is paid through and its name for the payment, what the player's device handed in, if it is paid in a store, and its receipt once the money is taken. It is removed once what it is for is given, when its line is in the [history](#the-history-of-sales).

- The amount is worked out by the server from the game's own list. The client sends only which prompt it answers, and where its player's browser is to go afterwards.
- **Nothing is lost by a server that stops.** The order is written before the payment begins, and the provider's name for the payment before the player is shown the page. A player's orders from before are read as they join, on whichever server, and each is asked after: one agreed to meanwhile is taken then, one taken already is found taken, and it is given once. An order with no payment's name was never shown to its player, and is dropped.
- **Money is taken once.** Taking it carries the same request id every time it is tried, so the provider answers a repeat with what became of the first. The order is marked paid over the version that was read, and only if the amount taken is at least the order's, in its currency.
- **An order is looked at once at a time**, also when it is found both among a player's orders and by what their phone hands in, so that nothing is given twice.
- **The provider is asked in bounds**: after 3 seconds while the player waits at the prompt, and then after a twentieth of the time the order has been watched, 15 seconds at most; with nobody waiting, after 15 seconds to 10 minutes. No order is asked after twice at once.
- **A prompt waits 20 minutes** for its player to pay, then finishes as not bought and says so. What they pay for after that, or after closing the prompt, is still theirs. A payment that is declined ends the prompt and the order; one the provider holds back ends the prompt, and is given when it comes.
- A pass is given by an entry that says the user owns it. A product is given when `ProcessReceipt` returns `PurchaseGranted`; anything else leaves the order, and the function is asked again when the player joins again, buys something more, or a script sets it again, as on Roblox. A server that stops between the two asks twice, as Roblox may: a game tells by `PurchaseId`.
- A player may have 20 orders that are not paid. One not paid is dropped after 4 days, longer than PayPal keeps one.

Servers on many machines must share the data store, so each host needs the same `--data-url`; without it `agent` says that payments are off. The coordinator has no part in payments.

## The history of sales

Each order that is given or declined leaves one line, a `Sale`, in a store of the game's data store that no script can reach: who, whether a product, a pass or a month of a subscription, its id and name, the price in Robux and the money, the provider and its name for the payment, the receipt, the place, when it was ordered, and when and how it ended. Lines are kept for 2 years, of a player who [deleted their account](account-deletion.md) too. They hold the player's number and no name.

- **One line, whenever a server stops.** The line is written before the order is removed, under a key made from the order's own, and only if it is not there. A server that stops between the two leaves the order paid and given; the next writes no second line and removes it. If the line cannot be written, the order stays until it can.
- **Each payment of a subscription is a line**, whoever saw it first. One refunded turns its line into a declined one, with that reason.
- **Declined** is what the provider refused, called off or took too little for, with the reason. An order nobody paid in time, a payment that never began and a device's store closed with nothing bought leave no line, and nor does a test purchase.
- `ListSales` reads them, the newest first, of everyone or of one player, between two times, in pages. `SalesTotals` adds up those it is given, the money by currency.
- `ListOrders` reads the orders that are kept. `Order::stage` tells one only `Made` from one `Begun` with the provider and one `Paid` and not given yet.

## A store of the device

Google Play sells through its own screen in the app, and an app's server learns of a purchase from the app. A provider of this kind gives a name of the store's for each product (`Provider::product`), and that is what makes it one.

- **The price is the store's own**, in the player's currency. Only the device can ask for it, so the prompt shows none, and has no Buy, until it is there. An item still needs a price in Robux to be for sale.
- **The token is the device's word and no more.** The store keeps with a purchase the account and the order it was told of, and the provider gives nothing for one whose product, account or order is another (`Looked::NotIts`): so a token that was stolen, used before or made up is refused, and the order goes on waiting for its own. After ten refusals a player's tokens are not heard until they join again.
- **The token is written in the order before the provider is asked about it**, as the provider finishes the purchase with the store as it answers, and from then on the device no longer knows of it. A server that stops at any point leaves an order that the next one goes on with.
- **A purchase that is paid later**, as in cash, ends the prompt with words that say so. Its order is asked after like any other, when the player joins too, and is kept until the store says that it is paid or is not to be.
- **What the client could not hand in**, as when it or the server stopped while the player paid, it hands in when it next joins: it asks the store then for every purchase that is not finished. One for which there is no order is neither given nor finished, nor is one that names no order.
- **What is before a comma in a token names the purchase.** What is after it may change, as when a pending purchase is paid and signed anew, and the newer then takes the older's place in the order.
- **In a game played alone** no server may finish a purchase. The provider answers `Looked::ToFinish`, the game asks the device to `finish` it, and once the device says it has, the provider is asked again and the order is paid.
- **A store closed with nothing bought** closes the prompt and drops the order.

The client's half is `placewright_roles::DeviceStore`, which a host gives its client with `Client::set_device_store`; the one there is is [Google Play's](google-play.md#the-apps-half). A client with none says `Nothing can be bought on this device.`

| Function | Does |
|---|---|
| `price(product, monthly)` | Asks what a product, or a subscription each month, costs: `StoreSaid::Price`, with the text to show, or `None` for one not sold; `NoStore` if nothing can be bought on the device, or `NotReached` if it may go later |
| `buy(sale)` | Opens the store's screen for a `StoreSale`: the product, and the account and the order to keep with the purchase. Answered with `Purchase`, `Closed` or `Failed` |
| `unfinished()` | Asks for every purchase not finished: a `Purchase` for each. Once for each client |
| `finish(order, token)` | Finishes a purchase with the store, in a game played alone. Answered with `Finished`, for one finished before too; one that could not be is not answered, and asked for again |
| `poll()` | What the store has said since, asked each step. A `Purchase` has the order, as the store kept it, and the token |

## A provider

`placewright_payments::Provider` is all anything else knows of one:

| Function | Gives |
|---|---|
| `name`, `title` | Its name in the project file, and as people know it |
| `fields` | What it needs of the developer: each a key, a label, an example, a help text, a check, what there is to choose from if it is a choice, which `Use` it is needed for, and whether it is secret |
| `guide` | How the developer gets those, a step each, with the page it is done on |
| `check(settings, asks)` | Whether it knows the developer by those, asked of the provider itself; a `Fault` if not, with a short name, the whole of it, and whether it is the service's own and may pass |
| `platforms` | The [platforms](#who-a-player-pays-through) it serves |
| `product(goods, item)` | The store's own name for an item, for one that sells by a [store of the device](#a-store-of-the-device); `None` for one with a page |
| `relay` | Its module of the [relay](purchase-relay.md#the-code), for the single-player game |
| `serves(use)` | Whether players can pay in a game played so, and if not why, as a sentence for the developer |
| `takes(currency)` | Whether it takes a currency |
| `subscribes(use)` | Whether it renews [subscriptions](subscriptions.md) in a game played so; no, unless it says so |
| `open(settings, asks)` | A `Teller` at work. `asks` is how it reaches its servers: `Internet`, or a test's stand-in |
| `open_alone(settings)` | For one that sells in a game played alone with no relay: a `Teller` that asks nobody. Its fields for `Alone` go into that game's pack, so none is a secret |

A `Use` is `Hosted` or `Alone`: on the developer's servers, or on the player's machine, with a relay or by the store of the device. The outputs of a project say which it has. The project file, the wizard, the packager and the server ask only these functions, and know no provider's fields.

A `Teller` has `begin(bill)`, which gives the page the player pays on and the provider's name for the payment, or what the store of the device is to sell; and `look(id, order)`, which says how it stands and takes the money if the player has agreed. `tend(id, record, what)` is for a subscription: how it stands, to begin it, or to cancel it. Each teller works on a thread of its own, so a slow provider holds up no other.

**To add a provider:** write a module in `crates/payments/src` that implements `Provider`, and add it to the list in `providers()`. One that lacks a part is in `planned()` until it has it, and a project that names it is told so. The wizard shows those of both lists, and lets a game choose those of the first. One whose secret is a file says how it is read (`key_file`), one that goes by the app's ids which field has them (`app_ids`), and one in whose store the list has to be what sends it (`sends`). One that serves `Alone` also gives its module of the relay, or `open_alone`. `fake.rs` is another with a page and `fake_store.rs` one with a store of the device, both for tests, which no project can name.

**Several at once.** A project names [one or several](../packager.md#the-project-file), each with a table of its own. `payments.toml` holds the settings of them all. The relay is of the first that has one, and sells nothing on Android, as it pays by a page.

**Secrets.** A field marked secret is refused in the project file, which others may come to have. The wizard remembers it [where it keeps keys](../wizard.md#where-keys-are-kept); a build by the command line and a server take it from the environment, as `PLACEWRIGHT_PAYPAL_SECRET`. A build writes it to one file, the `payments.toml` of the folder that runs game servers, and to no pack, client, single-player game or browser file. The relay has it as a secret of its host.

## PayPal

It is reached by the [Orders API, version 2](https://developer.paypal.com/api/orders/v2/). The developer gives the mode, live or sandbox, and the client id and secret of an app made for it at developer.paypal.com. The game server, or the relay, asks for a token with the two, and keeps it until it runs out; creates an order (`POST /v2/checkout/orders`); has the player's browser open its `payer-action` page; reads the order until it is `APPROVED`; and captures it. A capture counts only if it is `COMPLETED`: the order says so of itself even when the money was declined.

- PayPal's [create call](https://developer.paypal.com/api/orders/v2/orders-create) gives a player 6 hours to open the page and 6 more to agree. One agreed to whose player does not come back in that time lapses, and is never charged.
- Once done, PayPal sends the browser to a page that says to go back to the game: the native client listens for it on a port of its own machine, and the browser client has `back.html`. Nothing is believed of it, and without it the purchase goes the same.
- PayPal recommends webhooks over asking again and again, and [says that it limits rates](https://developer.paypal.com/api/rate-limiting) without giving a number. A webhook would need a public address.
- **It has not been tried with PayPal**, live or in the sandbox: the tests stand in for its servers with the answers its documentation gives. Not verified: that it takes a return address of `http://127.0.0.1`, and what a player sees with no return address.
- A refund or a dispute takes nothing back from the player, but for [a subscription's](subscriptions.md#the-record).

## What is sold

`[purchases]` in the [project file](../packager.md#the-project-file) holds the list: each product, pass and subscription with its id, name, description, price in Robux and icon. A subscription may have a `price` in the game's currency in place of one in Robux, as on Roblox. It goes to both packs beside [what is known of assets](../packager.md#what-is-known-of-an-asset), and `GetProductInfo`, the prompt and the price all read it. The provider's settings go to the server's `payments.toml` alone. What has no price is not for sale.

**Finding the ids.** The place's scripts are read by the same `Follower` that finds the ids of places, so an id is found through variables, tables, module constants, parameters and attributes. Products and passes are told apart by what takes them: the methods that prompt, `UserOwnsGamePassAsync`, `GetProductInfo` with its `InfoType`, and what `receipt.ProductId` is compared with or looks up in a table. After those, a number of a million or more that nothing uses in a way that can be followed counts if its names say it is one, as `Products = { Coins = ... }` or an attribute `VipPassId`. The id of a subscription is text, `EXP-` and a number, which nothing else is, so each one in a script, an attribute or a value object counts. This looks only at places that use a purchase call at all, which is also what makes the wizard show its Purchases step. A use whose id cannot be told is listed for the developer to add by hand.

**Looking them up.** On the developer's click, with the keys and manners of [the asset step](../packager.md#downloading-assets), from Roblox's documented Open Cloud:

| For | Request | Scope |
|---|---|---|
| A product | `GET https://apis.roblox.com/developer-products/v2/universes/<experience>/developer-products/<id>/creator` | `developer-product:read` |
| A pass | `GET https://apis.roblox.com/game-passes/v1/universes/<experience>/game-passes/<id>/creator` | `game-pass:read` |
| A subscription | `GET https://apis.roblox.com/experience-subscriptions/v1/experiences/<experience>/experience-subscriptions/EXP-<id>` | `universe.subscription-product:read` |

All need the experience's id, which no place file holds and the developer types. An answer fills an entry nobody has touched, and marks it `fetched`; one changed by hand loses the mark and is not written over by a later scan or fetch, but for that row's own Fetch. One that fails says why and is left to fill in; it stops neither the wizard nor a build. [Roblox's reference](https://create.roblox.com/docs/cloud/reference/features/universes) marks the one for subscriptions experimental and for its own apps, so a key may be refused. Its answer has no price for one sold in local currency, which the developer types. These requests have been made only to a stand-in on the same machine, never with a real key.

## `MarketplaceService`

| Member | Here |
|---|---|
| `PromptProductPurchase`, `PromptGamePassPurchase` | From the server, or from a client for its own player. One prompt at a time: another meanwhile finishes as not bought |
| `PromptProductPurchaseFinished`, `PromptGamePassPurchaseFinished` | On both sides, with whether it was bought. A player who closes the prompt while paying is told of `false` and given what they pay for all the same |
| `ProcessReceipt` | With `PlayerId`, `PlaceIdWherePurchased`, `PurchaseId`, `ProductId`, `CurrencySpent` in Robux, `CurrencyType` and `ProductPurchaseChannel` |
| `UserOwnsGamePassAsync` | From either side, and not cached |
| `GetProductInfo`, `GetProductInfoAsync` of a product or a pass | From the list. `PriceInRobux` is the number in Robux, since scripts reckon with it |
| The members for subscriptions, Premium and `PromptBulkPurchase` | See [subscriptions](subscriptions.md#scripts) |
| `PromptPurchase`, `PromptBundlePurchase`, `PlayerOwnsAsset`, `PlayerOwnsBundle` | Roblox's own goods: the prompt says it is not for sale, and nothing is owned |

The prompt is the panel `CoreGui.Purchase.Panel`, drawn by us: the item, its price in real money, Buy and Cancel. The client opens only an `https://` page, and only after its player pressed Buy; in a browser a page that is blocked opens from the panel's button.

A place played from its file charges nobody, as in Studio: the prompt says it is a test purchase, and gives it at once. Its names and prices are those of the project file beside it, if there is one. A game that was built and has no provider set, or a single-player game with no relay or told to sell nothing, says that nothing can be bought.

## Guests

A guest is a key on one computer, so what a guest bought is gone when the key is. The wizard warns when a hosted game that sells lets guests in. In the single-player game everything bought is in the save, however the player logs in, which the wizard's hover text for that game says.

## Not built

- [Restoring](purchase-relay.md#restoring-what-was-bought) what was bought in the single-player game on another machine or after a lost save.
- [Subscriptions](subscriptions.md#in-a-game-played-alone) in the single-player game on Android.
- `BindReceiptHandler`, `GetDeveloperProductsAsync`, `GetPassOwnershipAsync`.
- Taking back a product or pass that was refunded.
- The item's icon in the prompt. A game's own text that says `R$` is left as it is.

## Tests

None calls a provider or Roblox. `crates/payments` asks a stand-in for PayPal's servers (`stand_in.rs`) for tokens, orders and captures, with each way they fail; `crates/player/src/tests/purchases_place.rs` plays [the fixture place](../purchases-place.md) from both sides through the same stand-in: a purchase, a server that stops between the player's agreeing and the taking, one that stops after it, one that stops before or after the line of the history is written, a decline, a player who never pays, a receipt put off, a pass, and a client that cheats; `purchases_stores.rs` beside it puts players on a computer, in a browser and on Android in one server, with PayPal, a stand-in for a store of the device (`fake_store.rs`), or both: who pays through which, servers that stop, purchases that are pending, and tokens that are stolen, used again or made up; and the same place through a [stand-in for the relay](purchase-relay.md#tests). `crates/packager/tests/all/purchases.rs` finds ids, says what each choice of outputs needs, and builds every output to find the provider's secret in the game servers' folder and nowhere else, and the relay's private key and the host's token nowhere at all; `crates/download/tests/fetch.rs` looks ids up from a stand-in; `crates/wizard/tests/all/purchases.rs` drives the step and its stages, with a fetch and checks that hang while the window goes on.
