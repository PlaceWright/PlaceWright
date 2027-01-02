# The purchases place

`fixtures/places/18-purchases/Purchases.rbxlx` is a small ground with a list of buttons at the side of the screen, one for each thing the game sells. Its project file, `placewright.toml` beside it, holds the list of what is sold and a PayPal client id that is made up. The ids are of products and passes the project's owner made on Roblox for this place; the names and prices are the list's own, and no test looks them up. Those of the two subscriptions are made up, so Studio says that there are none such; each call is in a `pcall`.

```
placewright-player fixtures/places/18-purchases/Purchases.rbxlx
```

Played from its file, its names and prices are those of the project file beside it, and nobody is charged: the prompt says so and gives at once. To see the wizard's Purchases step, open `placewright.toml` in it.

**To pay in PayPal's sandbox:** put the client id of a sandbox app of yours in `placewright.toml`, build the server and the client with the app's secret in `PLACEWRIGHT_PAYPAL_SECRET` or typed in the wizard, and pay as one of the sandbox's personal accounts. The mode is `sandbox` already.

**To subscribe there:** the same, with an app of a business account, and logged in with an account and not as a guest. A sandbox subscription is charged by the calendar as a real one is. Cancel it when done.

**To subscribe on a phone:** add `google-play` with an app of yours to the project, send the list to Google Play, and install the hosted game's app from a test track as a licence tester. A month is then 5 minutes.

**To pay in the single-player game:** open `placewright.toml` in the wizard with that output chosen, and go through the stages of its Purchases step: PayPal, the relay's host, Deploy. Then build and buy, or subscribe, in the sandbox as above.

| Button | Sells | What it should do |
|---|---|---|
| `BuyCoins` | Product 3754210372, 300 Robux | Asks `$3.00`; `ProcessReceipt` gives 100 coins |
| `BuyChest` | Product 3754210613, 150 Robux | Asks `$1.50`. `ProcessReceipt` puts the first receipt off, and gives 25 coins when asked again: on joining again or at the next purchase |
| `BuyRetired` | Product 3754210925, no price | Says it is not for sale |
| `BuyGold` | Pass 2134157908, 499 Robux | Asks `$4.99`; owned from then on, and then says so |
| `BuyVip` | Pass 2134460523, 1250 Robux | The same at `$12.50` |
| `JoinClub` | Subscription EXP-2718281828, `$4.99` each month | Says that it renews and how to cancel. Once joined, shows until when it is paid and offers to cancel |
| `LeaveClub` | | Asks to cancel the club, which then lasts to the end of the month |
| `AboutClub` | | Shows what `GetSubscriptionProductInfoAsync` says of the club, and what the server knows of the player's |
| `GetPremium` | Subscription EXP-3141592653, 999 Robux | `PromptPremiumPurchase`. The project names this one as Premium, so its subscriber reads as a member |
| `Cost` | | Shows what `GetProductInfo` says of the coins and of Gold |

The labels `Coins`, `Chest`, `Passes`, `Club` and `Member` show what the player has, and `Info` what was asked.

No id is written where it is used: the products are in a table of the module `ReplicatedStorage.Shop`, Gold's in a variable there, and VIP's in the module's attribute `Vip`. The scripts are `StarterPlayerScripts.Panel`, which prompts, and `ServerScriptService.Receipts`, which gives.

`crates/player/src/tests/purchases_place.rs` presses the buttons with a stand-in for PayPal's servers and one for the relay, `purchases_subscriptions.rs`, `purchases_monthly_google.rs` and `purchases_monthly_alone.rs` beside it do so with the subscriptions, and `crates/packager/tests/all/purchases.rs` finds all seven ids. [The design](design/purchases.md) says how purchases work.
