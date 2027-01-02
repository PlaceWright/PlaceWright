# Google Play's billing

How a game sells through Google Play on Android: the provider `google-play` in `crates/payments/src/google_play`. What becomes of an order is in [purchases](purchases.md), and what a [store of the device](purchases.md#a-store-of-the-device) is.

**Single player has sold with Google's test cards; a hosted game has not.** On a phone, in a game from internal testing, a licence tester bought a product twice and was given it each time; kept a pass after the game was closed; was given once, on coming back, a product whose first receipt the game put off; and was given once a product paid with a slow card while the game was closed. The server's check of a purchase with Google has not been tried with a real one. Google has given a real service account an access token, answered a list of products that is empty with 204 and no body, refused an account without the permission with 401 `permissionDenied`, and taken a game's list: two products and two passes were made with prices for 174 countries and turned on, and sending them again changed nothing. It rounds prices to its own steps, so 3.00 dollars became 2.99. What its library answers on a phone is [below](#seen-on-a-phone). Everything else here is from Google's public documentation, and the tests ask a stand-in made from that.

**Proposed:** everything in this doc.

## What the developer gives

| Field | For | Where it goes |
|---|---|---|
| `app-id` | Both | The project file; the server's `payments.toml`; the single-player game's pack. Several have commas between them, for a game whose client and single-player game are two apps |
| `service-account` | A hosted game | **Secret**: the server's key, the whole text of the JSON file Google gives for a service account's key. `payments.toml`, or the environment as `PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT`; never the project file, a pack, a client or a log |
| `licence-key` | The single-player game | The project file and the single-player game's pack. It is public: the half of a key that [Play Console shows](https://support.google.com/googleplay/android-developer/answer/186113) under Licensing on the app's Monetization setup page |

To upload the game and send the list there is [another key](#the-key-that-uploads-and-makes-products), which is no field of the project's.

In `payments.toml` the JSON is one TOML text in `'...'`. On a command line it is the file's text in the variable: `PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT="$(cat key.json)"`, or `$env:PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT = Get-Content -Raw key.json`. In the wizard the developer chooses the file, and it keeps the four fields that are used (`service::Account::short`), on one line. It is the text and not the file's path, so that it goes the way of PayPal's secret everywhere. What is wrong with it is said without repeating any of it.

`check` asks for a token with the key, and for the list of [voided purchases](https://developers.google.com/android-publisher/voided-purchases) of each app, which needs no purchase to ask by. It tells apart a key Google does not take, an API that is not turned on, an account that is not let in, an app that is not there, too many questions, and Google being out of order. Then it asks for what the server should not be let do, [to make products](#the-key-that-uploads-and-makes-products): a key that may is warned of, and holds nothing up. It cannot tell whether the account may consume: that shows at the first purchase. Nor can anyone be asked whether a licence key is the app's.

A refusal says what to do next, the likeliest first. Of purchases, a 401, it may be Google's own delay, which can be hours after the account was let in. Of products, a 403, "Admin (all permissions)" is not ticked, or was not saved: in Play Console Apply alone keeps nothing, and the user's page has to be saved too. A 403 that says there were too many questions is neither.

### The key that uploads and makes products

Google takes products from no account with less than "Admin (all permissions)" for the app; "Manage store presence" says that it covers them, and does not. So the developer's own computer has a key apart from the server's, of an account that is Admin of this one app (`STORE`, a `Store`). Only `catalog::send`, [the uploads](#uploading-the-game) and its check are given it. The check asks Google to [work out prices](https://developers.google.com/android-publisher/api-ref/rest/v3/monetization/convertRegionPrices), which changes nothing and takes the same right.

An Admin can also invite users to the developer account. So the file is kept as a password is, and the key can be deleted in Google Cloud when it is not needed.

## A hosted game

The server signs a word with the service account's key, RS256 by `ring`, and [exchanges it for an access token](https://developers.google.com/identity/protocols/oauth2/service-account), kept until a minute before it runs out and asked for anew if Google takes it no longer. Then, for a token the player's device handed in:

1. `GET` [`purchases/productsv2/tokens/<token>`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.productsv2), of each of the apps in turn.
2. Compare: the product, `obfuscatedExternalAccountId` and `obfuscatedExternalProfileId` must all be this order's.
3. `POST` [`purchases/products/<product>/tokens/<token>:consume`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.products/consume), unless it was consumed before. That acknowledges it too.

| Google says | The order |
|---|---|
| No such purchase; one of another product, account or order | `NotIts`: refused, and waits for its own |
| `PENDING` | `Coming`: kept, however long it takes |
| `CANCELLED`; more than one bought at once | `Over`: dropped |
| `PURCHASED`, and consumed now or before | `Paid` |
| Anything else, a fault or no answer | `Unknown`: asked again later |

One consumed before is paid as well, since its tags say that it was for this order. So a server that stops at any point leaves an order the next one goes on with, and it is given once: [the order](purchases.md#orders) is removed as it is given.

- **The tags** go with a purchase as its [obfuscated ids](https://developer.android.com/reference/com/android/billingclient/api/BillingFlowParams.Builder), of 64 characters at most, in which Google blocks anything that tells who a player is. The account is 32 characters of a hash of the game's id and the user's; the order is its own random id.
- **Test purchases** have a `testPurchaseContext`. The server's log says of each that nobody paid real money; they give the same as others.

[Subscriptions](subscriptions.md#in-google-play) are acknowledged in place of consumed, and asked after as long as they go on.

## A game played alone

There is no relay. Google [signs each purchase](https://developer.android.com/reference/com/android/billingclient/api/Purchase) with a key it keeps for the app, and the game checks that with the public half in its pack (RSA, PKCS #1 v1.5 with SHA-1). The signed text must also name the app, the product, the account, the order and the token that was handed in. What a server would ask Google to do is then the app's to do:

```text
device -> game: a purchase, signed
game: checks it, and that it is this order's -> device: finish it
device: consumeAsync -> Google
device -> game: it is finished
game: checks it again, marks the order paid, gives it
```

It is consumed before it is given. A game that stops anywhere before the last line finds the order with its purchase the next time and has it finished again, which the device says yes to for one consumed already. The other way round, one that stopped after giving would leave a purchase that could not be bought again.

**What this protects from:** a purchase made up, altered, of another app, another player's, or used before, in a game nobody changed. That is what the common tools for free purchases do: they answer in Google Play's place, and cannot sign.

**What it does not:** anyone who changes the game on their own phone, its public key or its save, can give themselves anything, as in any game with no server. A purchase paid and then refunded stays given. The game also takes the device's word that it was consumed: a phone that lies about it has still paid once for each thing given. Google [advises checking on a server](https://developer.android.com/google/play/billing/security) for these reasons, and a hosted game does.

A payment that is paid later and is not within 30 days is dropped, as nobody tells the game that it will never come.

## What was chosen, and why

- **A pass is consumed like a product.** Google leaves it to the developer whether a product is used up. Here what a player owns is the game's own record of the user, which is what makes a pass bought on a phone theirs on a computer. A purchase that is only acknowledged stays with the Google account: a second user of the game on that phone could never buy the pass, nor could a player who started again. The price of it is that Google cannot be asked later what was owned, so the single-player game cannot [restore](purchase-relay.md#restoring-what-was-bought) a pass from it.
- **A purchase with no order's tag is neither given nor finished.** It was made outside the game: with a promo code, from a featured product in the store, or as a reward, which [have no obfuscated ids](https://developer.android.com/google/play/billing/test/out-of-app). No user of the game is known for it. Google [gives the money back after 3 days](https://developer.android.com/google/play/billing/integrate) if nobody acknowledges a purchase, and until then the product cannot be bought again on that account. The client's log says so, and the wizard tells the developer, where the list is sent, to make no promo codes and feature no products. Google offers `orders.refund` to do it at once; the game does not, as nothing else here gives money back by itself.
- **An order with no token is dropped after 4 days**, as any that is not paid. A purchase for it that is handed in after that has no order left, so nobody finishes it and Google refunds it, if it has not by then.
- **Several bought at once are refused**, as a game is told of one. The products the wizard makes do not allow it.
- **Refunds take nothing back**, here or with PayPal: a provider tells nothing of them.

## The products in Google Play

Each product, pass and [subscription](subscriptions.md#sending-them-to-google-play) has to be in Google Play before it can be sold. Its id is `product_<id>` or `pass_<id>`, by Play's rules: small letters, digits, `_` and `.`, a letter or digit first; an id can never be changed or used again.

`google_play::catalog::send(key, settings, sales, language, prices, job)` puts the list there by [`monetization.onetimeproducts`](https://developers.google.com/android-publisher/api-ref/rest/v3/monetization.onetimeproducts), for each app. It takes the same `Job` as a relay's deployment: it says what it is doing and how far it is, and stops between two requests when told to. Sent again, it goes on where it was.

- **New ones** are made with the name, the description and a price for every country, which [Google works out](https://developers.google.com/android-publisher/api-ref/rest/v3/monetization/convertRegionPrices) from the project's price, and are turned on. That price is taken as before tax; Google adds the tax where prices have it in them.
- **Those there** get the project's name and description if they differ, in the one language; other languages stay. **Their prices stay** with `Prices::Keep`, whatever the project says. Only `Prices::Reset`, for a developer who asks, sets them anew, in the countries they are sold in.
- One the developer turned off stays off; one made in Play Console with another purchase option is sold as it is there; one not on the list is left alone.
- A name is cut to 55 characters and a description to 200; one with no description has its name there.
- `Sent` lists what was made, changed, the same, off, and refused with why. One refused does not stop the rest.

**What the API cannot do**, and the developer does in Play Console: make the app; [upload its first bundle](#the-first-bundle), with the billing library in it, which must be [on a track before products can be made](https://developer.android.com/google/play/billing/getting-ready); set up the payments profile; name licence testers; show the licence key; give a product its icon.

## Uploading the game

`google_play::upload` puts a bundle in Google Play and releases it, by [edits](https://developers.google.com/android-publisher/edits) of the Android Publisher API. **A release to the internal testers has been made with Google**, with the symbols and a build number it said was free. An update for every player, a stop, and nearly every refusal have been tried with the stand-in alone. The addresses and names are those of the API's discovery document; the words of most refusals are known from public reports of them, and the stand-in answers with both.

| Call | Does |
|---|---|
| `send(key, parcel, order, job)` | Uploads a bundle and releases it to the testers, to every player or to a part of them |
| `promote(key, app, out, order, job)` | Gives the players what the testers have. Nothing is uploaded |
| `standing(key, app, job)` | Who has which version, and whether the app is public |
| `free_number(key, apps, wanted, job)` | The build number wanted, or the one after the highest that Google has |

- **An edit is all or nothing.** It is opened, filled, validated and committed. One that is not committed is deleted, whatever ended it, so a stop or a fault leaves the app as it was. If the answer to the commit is lost, the tracks are read to see whether it was done. Google lets an account have one edit at a time, and ends it when the app is changed in Play Console.
- **The file goes in pieces** from the disk, by [a resumable upload](https://developers.google.com/android-publisher/upload#resumable), each as large as the line takes in some seconds, from 256 KB to 16 MB. After a lost connection Google is asked what it has, and the rest is sent. Each call is tried 8 times, with a longer wait each time. A bundle that Google has already, by its SHA-256, is not sent again.
- **Testers** are internal testing. Google's documentation calls that track `qa` and its answers `internal`: whichever of them the app has is taken.
- **The public** is refused for an app with no production release that Google has accepted, asked by `tracks/production/releases`. A part is a staged rollout.
- **What is new** is one text of 500 characters at most, in the language of the app's page.
- **Symbols** go with a bundle if they are there and have the build id of its library (`outputs::parcel`), from the [release](../release.md#the-android-player) or the checkout the game was built with. Google not taking them stops nothing.
- **No key, token or address of an upload is in any message.** The address of an upload lets anyone who has it go on with it. The token is sent to `googleapis.com` alone.

| Google says | What the developer is told |
|---|---|
| The account may not | "Admin (all permissions)" is not ticked, or not saved |
| The build number was used, or is lower than one that players have | To build again, with a higher one |
| Signed with another key | To put the right key back, or to ask Google for a new upload key |
| No such app | [The first time is by hand](#the-first-bundle); or the id is another |
| The edit is gone | Something changed in Play Console meanwhile: to send it again |
| Changes are in review | To wait, or to send it now. Without the developer's word a commit has `ERROR_IF_IN_REVIEW`, so that an upload to testers never ends the review of a public update |
| Changes cannot be sent for review by themselves | Committed with `changesNotSentForReview`, and to be sent on the page Publishing overview |
| Only a draft may be made | The release is made as one, to be rolled out in Play Console |

### The first bundle

Google's documentation says that the API works on an app only once a bundle of it was uploaded in Play Console. So the first is by hand. `send` tries it all the same, as Google refuses at its first question, before any of the file is sent: `Kind::FirstByHand`, which leads to the steps by hand. If Google takes it, the app is a draft, and so is the release.

### Trying an upload

With an app that has had its first bundle, and the wizard's key outside the repo:

```sh
placewright-cli build placewright.toml --free-number --key <key.json>
placewright-cli upload placewright.toml --key <key.json> --notes "A trial"
```

To find out with Google: whether the first bundle is taken; what the testers' track is called; the words of each refusal; whether the symbols are taken; and how long it is until a phone has the update.

## The game's page

`google_play::upload::page::put(key, app, page, known, how, job)` puts a game's page in Google Play: its name, its short and full description, its icon, its banner, its phone screenshots, and the developer's address for mail and website. **Nothing of it has been tried with Google.** It is an edit like an upload's, with the same stop, the same tries again and the same commit, and the stand-in keeps to Google's sizes and lengths.

| Google's | Holds |
|---|---|
| [`edits.listings`](https://developers.google.com/android-publisher/api-ref/rest/v3/edits.listings) | The texts, in one language: the app's first, or `en-US` if it names none. A video that is there is kept |
| [`edits.images`](https://developers.google.com/android-publisher/api-ref/rest/v3/edits.images) | `icon`, `featureGraphic` and `phoneScreenshots`. A kind that changed is emptied and filled again, in order |
| [`edits.details`](https://developers.google.com/android-publisher/api-ref/rest/v3/edits.details) | `contactEmail` and `contactWebsite`, of which only what changed is sent |

- **What the page has from elsewhere stays** until the developer says so: `Kind::Differs`, with the fields named, and nothing sent. A field is ours if Google has of it what it had after we last sent it, by `Known`, a few lines of sums that the caller keeps. Google may keep a text otherwise than it was sent, so the sum of each side is kept.
- **What is empty is not sent**, and what is there already is not sent again.
- **Google's API takes no address of a privacy policy, no content rating and no audience.** Those are answered by hand. It does take the answers on data safety, as a table of its own that [replaces all of them](https://developers.google.com/android-publisher/api-ref/rest/v3/applications/dataSafety) and whose columns Play Console gives out. **Proposed:** we do not send it, as an answer is the developer's to give, and a wrong one is theirs to answer for.

## The app's half

| Part | Does |
|---|---|
| `crates/player/src/machine/store.rs` | The `DeviceStore`. What it hears is kept by the process and not by a client, and every decision is here, where tests on a computer reach it |
| `Billing.java`, in `crates/player/android/java` | Calls Google's library on the system's own thread and passes on what it answers, deciding nothing |

Google's [billing library](../android.md#the-app), version 9.2.1, is called as [its guide](https://developer.android.com/google/play/billing/integrate) says. No call waits: each is posted to the system's thread, and the answers are kept until `poll`.

`store::open` gives the store to each client before it joins: the first, and each after a teleport. A client of a hosted game always has one, as it cannot know what its server sells by. A game played alone has one only if its pack names a provider with a store. A device with no Google Play app has none.

| When | The app |
|---|---|
| The first thing is asked | Connects, with pending purchases and reconnecting by itself turned on. What is asked before it is connected waits. If it cannot connect, what waits is answered with the code it gave, and the next question connects again |
| `price(product, monthly)` | `queryProductDetailsAsync`, of a subscription or of a product. Keeps the details, and answers with the price of the [offer sold](#which-offer-is-sold), or [why there is none](#what-the-codes-become) |
| `buy(sale)` | `launchBillingFlow` with the details kept, the account and the order. While the player is away the system lets no screen open, so it opens as they come back |
| `onPurchasesUpdated`, `OK` | `Purchase` for each, whether or not a sale is open: a pending one that is paid comes this way too |
| ... anything else | The sale has ended, and Google is asked at once for what was bought: [see below](#a-sale-that-ends) |
| `unfinished()`, and each time the game comes to the front | `queryPurchasesAsync`, of products and then of subscriptions; a `Purchase` for each, pending ones too, but for a subscription that is acknowledged |
| `finish(order, token)` | `consumeAsync` with the token, which is all before the first comma. `OK` or `ITEM_NOT_OWNED`: `Finished`. Anything else says nothing, and the game asks again |

- **A purchase** is handed in as `google_play::handed(token, json, signature)`, the three as Google gave them: the signature is of the JSON's bytes. Its order is the obfuscated profile id, or empty.
- **Each is told once** to a client, though Google tells of it at every return to the game. One that changed, as a pending one that is paid, is told again. `unfinished()` begins anew, as the client that asks knows of none.
- **It consumes in `finish` alone**, which only a game played alone calls, and acknowledges nothing.
- **It logs** the product asked for, and that a purchase is there or finished, with Google's code. Never a token, its JSON or its signature.

### A sale that ends

Google says `USER_CANCELED` when the player closes its screen, and [may say it too](https://developer.android.com/google/play/billing/release-notes) when they went on to another app to pay. An order that is closed is dropped, so the store says `Closed` only after Google, asked again, tells of no purchase for it. If one is there it says `Purchase`, and if Google cannot say it says `Failed`, which keeps the order.

Any other code is `Failed`, with the code and Google's own words for the log. Google is asked for its purchases after that too: `ITEM_ALREADY_OWNED` means that an earlier one is still to be finished.

### What the codes become

| Google's code for a price | The player reads |
|---|---|
| `FEATURE_NOT_SUPPORTED`, `BILLING_UNAVAILABLE`: no account, no store or too old a one | `Nothing can be bought on this device.` |
| `SERVICE_DISCONNECTED`, `SERVICE_UNAVAILABLE`, `ERROR`, `NETWORK_ERROR` | `The store cannot be reached now. Try again later.` |
| Anything else, or a product that is not there | That it is not for sale |

### Which offer is sold

The cheapest of the product's offers to this player, as a discount is one of them, but for renting and ordering ahead.

### If it is cut short

| The app or the game server ends | Then |
|---|---|
| Before the player has paid | Nothing was paid. The order is dropped after its time |
| After paying, before the game has the token | Google still has the purchase. The next client asks for it and hands it in |
| After the token is in the order | The next server, or the next start of the game, goes on from the order |
| Between consuming and giving, in a game played alone | The order has the purchase, and is finished again: `ITEM_NOT_OWNED` counts as finished |

A player who changes the Google account on the phone between the two gets that same answer for a purchase that was not consumed. They have paid and are given it, and Google then gives the money back.

### The stand-in on a phone

`scripts/android-build.sh --stand-in <key>` puts our own library in the place of Google's, from `crates/player/android/stand-in`. It takes no money. Its screen asks how the sale is to go: paid, paid as the app ends, paid 20 seconds later, paid but said to be closed, failed, or closed. It keeps what was bought until it is consumed, and signs as Google does, so a whole purchase in the single-player game can be tried with no account.

```sh
java crates/player/android/stand-in/Key.java <key>   # makes the key, and prints the licence key for the project file
bash scripts/android-build.sh --id <app id> --pack <game.pwpack> --stand-in <key> --start
```

The app id has to be the project's `app-id`. A build with it leaves no template, so no game is made with it.

### Seen on a phone

A Galaxy A54 with Android 16, the single-player game of [the fixture place](../purchases-place.md), in an app installed directly whose id Google does not know.

**With Google's library:** it connects 1.8 s after the start. For a product that is not there it answers `OK` with nothing found, and the prompt says `This item is not for sale.` Its screen for paying has not been seen.

**With the stand-in,** each given once:

| Way | What was seen |
|---|---|
| Paid | 100 coins, and a pass owned |
| Closed | The prompt closes, and nothing is given |
| Paid, and said to be closed | 100 coins |
| Paid, and the app ends before it hears | 100 coins at the next start |
| Paid 20 seconds later | The prompt says that the payment is on its way; then 100 coins |
| The same, with the app stopped meanwhile | 100 coins at the next start |
| Failed | The prompt says that the store could not sell it |

Leaving the app and coming back afterwards gave nothing twice. Not tried on a phone: a hosted game, a device with no Google Play, one with no network, and a sale asked for while the player is away.

## Trying it

1. In Play Console: the [payments profile](https://support.google.com/googleplay/android-developer/answer/3092739), and the app.
2. Upload a bundle with the billing library in it to the internal testing track, and take part in the test on the phone.
3. Under Manage account, Play apps settings, Monetization settings, License testing, add the phone's Google account. A [licence tester](https://developer.android.com/google/play/billing/test) pays with test cards, one of which is pending for some minutes, and may use a copy that was installed directly. Nobody else can buy in such a copy.
4. In Google Cloud: a project, the [Google Play Android Developer API](https://console.developers.google.com/apis/api/androidpublisher.googleapis.com/) turned on, and two service accounts, one for the wizard and one for the server, each with a JSON key, kept outside the repo.
5. In Play Console, Users and permissions: [invite each account's email](https://developers.google.com/android-publisher/getting_started). The server's gets "View financial data" and "Manage orders and subscriptions" for the app, and nothing else; the wizard's gets "Admin (all permissions)" for the app. Apply, and then save the user's page.
6. The licence key from Monetization setup.
7. Run the check, send the list, then buy.

For a licence tester a purchase nobody acknowledges is refunded after 3 minutes and not 3 days.

**The app's log** of a build for players cannot be read by `adb`. For a trial whose log is wanted, put the game's pack, and a client's `join.toml`, which are in the APK under `assets/`, in a development app with the same id. Its signature is another, so any copy from Play is uninstalled first, and a licence tester can buy in it:

```sh
bash scripts/android-build.sh --id <app id> --pack game.pwpack [--join join.toml] --start
adb exec-out run-as <app id> cat files/log.txt
```

**To find out with Google**, as its documentation does not say:

- The names in the signed JSON: `packageName`, `productId`, `purchaseToken`, `purchaseState`, `obfuscatedAccountId`, `obfuscatedProfileId`, `quantity` and `orderId` are known from public examples, and that `purchaseState` is 0 for a paid one. Any state but 0 and 1 is taken for pending.
- That the signature is made with SHA-1, as in Google's samples; the reference says only PKCS #1 v1.5.
- The status and the words with which it refuses. Whatever is not known is `Unknown`, and loses nothing.
- Whether it takes the tax-free price as meant, and the region version as it gives it.

## Tests

`google_play/stand_in.rs` plays Google's servers, which check the signed word, and Google Play on each device. `google_play/tests.rs` has every answer and fault, a stop between each two steps, purchases of another order, player, product and app, signatures forged and altered, and the list sent, stopped, sent again and refused. `crates/player/src/machine/store/tests.rs` has the app's half with a stand-in for the library: what is told once, closed, failed, finished and heard between two clients. `crates/player/src/tests/purchases_google_play.rs` plays [the fixture place](../purchases-place.md) through it, on a phone both hosted and alone, and on one whose store cannot be reached. `Billing.java` has no test but [the phone](#the-stand-in-on-a-phone). Each test makes its own keys (`placewright_testkit::keys`).
