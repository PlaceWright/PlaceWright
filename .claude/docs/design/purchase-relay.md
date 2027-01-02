# The purchase relay

How a game played on the player's own machine takes payments with no server of the developer's. A relay is a small program on a serverless host, on the developer's own account. It holds the payment provider's secret, which no player may have, makes and takes payments for the game's list of products and passes, and signs a receipt the game believes. [Purchases](purchases.md) says what becomes of an order in the game. On Android there is none: [Google Play](google-play.md#a-game-played-alone) signs what it sells.

The payments are made on a page, so a game played alone on [Android](../android.md#purchases) sells nothing through it.

**Proposed:** everything in this doc but these, which are decided:

- The single-player game sells through PayPal by a serverless relay that the wizard deploys, on Cloudflare or one other host.
- The wizard leads the developer through setting up PayPal, the host and the keys.

```text
single-player game -> relay: an order for product/71
                   <- relay: the page to pay on, what it costs
the player pays on PayPal's page
single-player game -> relay: how does it stand?    (relay -> PayPal: approved? then take the money)
                   <- relay: a receipt, signed
single-player game: checks the signature, writes the order as paid, gives it
```

## What it may do

- **It is told an id and never a price.** The names, the prices in real money and the currency are deployed with it from the project's list, and an id not on the list is refused. The relay tells the game what it asks for, and the game opens no page if that is not what its player was shown: a copy with older prices sells nothing whose price changed until it is updated.
- **It keeps nothing.** What an order is of, and for whom, is in the provider's own record of the payment (`custom_id` at PayPal), and is compared each time. So it needs no storage of its host.
- **Money is taken once**, as the request that takes it carries the order's own id. Asked again, it signs the same facts again.
- **A receipt is good for one order.** It names the game, the player, the order, the item, the payment and the amount. An order's id has 128 random bits made by the game, and the order is removed as it is given, so a receipt shown twice, or copied from someone else, gives nothing.
- **Its secrets are its host's secrets**: `RECEIPT_KEY`, the private key, and the provider's own, as `PAYPAL_SECRET`. The wizard makes the key pair as it first deploys, sends the private half to the host and forgets it; only the public half and the address are kept, in the project file and the single-player pack. A newer relay in the same place keeps the key. One whose host lost it needs a new key, and copies of the game with the old one then sell nothing until they are updated.

**What remains.** The relay is public, so anyone can have it create orders nobody pays, which cost the developer nothing but requests of the host's free amount; each copy of it slows one caller down and no more: an address may ask 120 times and begin 10 payments a minute, and is told 429 after that. As the relay keeps nothing, each copy a host runs counts for itself. A player who changes the game on their own machine can give themselves anything, as in any game with no server. The signature keeps others from selling them forged receipts for an unchanged game, and no more.

## Subscriptions

What is paid each month goes the same way, with the rules of [a hosted game's](subscriptions.md#at-paypal): a plan for each price, `CONTINUE` and then activate, and the plan and the amount checked. What the game does with the answers is in [subscriptions](subscriptions.md#in-a-game-played-alone).

- **The relay keeps nothing of them either.** The product at PayPal has an id of the relay's own, `PW-ALONE-<game>-<number>`, so there is never more than one; the plan is found among the product's by its price. Both are kept in mind while a copy of the relay lives.
- **Nothing is charged before the save has the record**, as the game asks for `/subscriptions/activate` only then.
- **Only who has the save may look or cancel.** Each call names the order with its 128 random bits, which are compared with the `custom_id` at PayPal. PayPal's id for a subscription, which stands in its emails, is not enough, and a wrong order is told that there is no such subscription.
- **A receipt says how things stand and not what was bought**, so each names when it was said and the `once` the game asked with. An earlier one in an answer's place is refused.
- **The limits are those of [every call](#what-it-may-do).** A caller can have no product or plan made but those of the developer's list, once each.

## The protocol, version 1

JSON over HTTPS. A request is 2 KB at most. An answer with an error is `{"error": "<words>"}` with status 400 for a request that is not well made, 404 for a route, a game or an item it does not have, 429 for [too many](#what-it-may-do), 413 for one too long and 502 when the provider fails.

| Call | Sent | Answered |
|---|---|---|
| `GET /` | | `relay` (the protocol's version), `game`, `version`, `provider`, `key` (the public key), `ready`, and `why` when it is not: it asks the provider whether it knows the developer |
| `POST /orders` | `order`, `item`, and `back` for the page the browser goes to afterwards | `payment` (the provider's name for it), `page`, `amount`, `currency` |
| `POST /look` | `order`, `item`, `payment` | `state`: `waiting`, `coming` (the provider holds the money back), `over` with `why`, or `paid` with `receipt` |
| `POST /subscriptions` | `order`, `item`, `back` | `payment`, `page`, `plan`, `test`, `amount`, `currency` |
| `POST /subscriptions/look`, `/activate`, `/cancel` | `order`, `item`, `payment`, `once` (32 hex digits) | `state` with `receipt`, or `gone` with `why` |

- `order` is `<game>/<player>/<32 hex digits>`, and `item` is `product/<id>`, `pass/<id>` or, for subscriptions, `subscription/<number>`.
- `back` may be only `http://127.0.0.1:<port>/...`, where the game listens on the player's machine.
- `receipt` is `<body>.<signature>`, both base64url with no padding. The body is JSON with `game`, `player`, `order`, `item`, `payment`, `taken`, `amount` and `currency`, all text. The signature is Ed25519 over `placewright-receipt-1.` and the body as it is written.
- A subscription's receipt is signed over `placewright-subscription-1.` and its body, which has `game`, `player`, `order`, `item`, `payment`, `once`, `said` (when it was signed), `plan`, `test`, `state` (`waiting`, `agreed`, `active`, `suspended`, `cancelled` or `over`), `failed`, `next`, `until` (the day to which it is paid) and `payments`.
- `GET /` has `subscriptions` true. A relay from before them has no such routes, and its version is no longer the project's.
- `version` is a hash of the relay's files, prices and settings, and of no secret. The wizard compares it with the project's to say that a relay is out of date.

## The code

| Part | Where |
|---|---|
| The relay itself, the same on every host | `crates/payments/relay/relay.mjs` |
| PayPal's part of it | `crates/payments/relay/paypal.mjs` |
| What starts it on each host | `crates/payments/relay/cloudflare.mjs`, `deno.mjs` |
| What is deployed: files, list, secrets | `crates/payments/src/relay/package.rs` |
| The game's side, a `Teller` like a provider's own | `crates/payments/src/relay/mod.rs`, `receipt.rs`, `monthly.rs` |
| Hosts: what they need, checking it, deploying | `crates/payments/src/hosts/` |

The relay is JavaScript that uses only what every such host has: `fetch`, `Request`, `Response` and `crypto.subtle`.

**To add a host:** a module in `crates/payments/src/hosts` that implements `Host` (its fields and steps, a check, and putting files and secrets there by its API), a file beside `relay.mjs` that starts it, and a line in `hosts()`. **To add a provider:** its `relay()` gives a module that exports `open({settings, secret, ask})` with `check`, `begin` and `look`, and for subscriptions `subscribe` and `standing`.

## The hosts

| | Cloudflare Workers | Deno Deploy |
|---|---|---|
| Free | [100,000 requests a day](https://developers.cloudflare.com/workers/platform/limits/), 10 ms of processor time each | [1,000,000 requests a month](https://deno.com/deploy/pricing), 10 hours of processor time |
| Token | An API token with [Workers Scripts: Edit](https://developers.cloudflare.com/fundamentals/api/how-to/account-owned-token-template/) and no more; the step's button opens the page with it filled in | An organization's access token. It has no narrower form, so the step advises an organization for the games alone |
| Deployed by | [One upload](https://developers.cloudflare.com/workers/configuration/multipart-upload-metadata/) of files and secrets, then its `workers.dev` address turned on | [API version 2](https://api.deno.com/v2/openapi.json): an app with secret environment variables, then a revision, asked after until it is built |
| Address | `<name>.<account's subdomain>.workers.dev` | `<name>.<organization>.deno.net` |

Deno Deploy is the second because it deploys by its API with a pasted token and no tool to install, keeps secrets, calls out over HTTPS, and names [an e-commerce site](https://docs.deno.com/deploy/acceptable_use_policy/) among what its free plan may be used for. Cloudflare says `workers.dev` is [meant for projects that are not critical to a business](https://developers.cloudflare.com/workers/configuration/routing/workers-dev/); a domain of the developer's own is not built.

A purchase takes about a hundred requests while its player is slow to pay.

**It has not been tried with either host or with PayPal**: every test stands in for them with what their documentation says.

## Restoring what was bought

What is bought in the single-player game lives in its save alone, and the wizard says so. A lost save, or another computer, does not bring it back.

The obstacle is the login and not storage. Alone, the player is the local user, the same id for everyone; a guest is a key on one machine; and an email's password is checked by the game on the player's own machine, whose word is nothing to a relay. A relay could keep passes against a Steam or a Google account, which it can verify itself. That is not built.

## Friends

A single-player game that [takes in friends](roles.md#taking-in-friends) sells nothing: its server is one player's own machine, whose word on what another bought is not to be had.

## Tests

None reaches a host or a provider.

- `crates/payments/relay/tests/relay.test.mjs` runs the relay itself with a stand-in for PayPal, by `node --test`. `scripts/check.sh` runs it, and skips it with a word when `node` is not there; CI and `scripts/ci-linux.sh` set `REQUIRE_NODE=1`, with which that is an error. `receipt.json` beside it is a receipt both the JavaScript and the Rust check, so the two agree. `subscriptions.test.mjs` and `monthly.json` are the same for subscriptions.
- `crates/payments/src/hosts/` deploys to `hosts::stand_in::Servers`, which answers as the hosts' APIs do: first, again, taken down, down, slow to appear, and stopped.
- `crates/player/src/tests/purchases_place.rs` buys in the fixture place through `relay::stand_in`: bought, declined, never paid, no network, another price, forged and altered receipts, a receipt used again, and one granted after a restart.
