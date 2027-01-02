# Selling things

What your game sells for Robux on Roblox, it can sell for real money here. Your scripts stay the same: `MarketplaceService`'s prompts, `ProcessReceipt`, `UserOwnsGamePassAsync` and `GetProductInfo` work for developer products and game passes, and [subscriptions](#subscriptions) are paid each month. Players pay through PayPal on a computer and in a browser, and through Google Play in a game on [Android](android.md). The money goes to your account with them.

> [!NOTE]
> **Test your shop before you open it.** Buy each kind of item in PayPal's sandbox, or as a [Google Play licence tester](#try-it), then make one real payment of your own. See [Before you release](what-works.md#before-you-release).

A price is its price in Robux times what you say one Robux is worth: at the default, 0.01 USD, 300 Robux is $3.00. On Android, players see Google Play's own price in their currency.

| You choose | Windows, Linux, browser | Android |
|---|---|---|
| PayPal | PayPal | Nothing can be bought |
| Google Play | Nothing can be bought | Google Play |
| Both | PayPal | Google Play |

What a player of a hosted game buys on one is theirs on the others.

## Setting up

If your scripts sell something, the wizard has a **Purchases** step. It lists the products and passes it found, and leads you through each service:

1. **PayPal.** Make an app at [developer.paypal.com](https://developer.paypal.com), and paste its client id and secret.
2. **Names and prices from Roblox.** Fetch them with an API key that has `developer-product:read` and `game-pass:read`, and `universe.subscription-product:read` if you sell subscriptions, or type them.
3. **A relay, for the single-player game only.** With no server of yours to hold the secret, a small program on Cloudflare or Deno Deploy takes the payments. The wizard deploys it to your own account there.
4. **Google Play, if you choose it.** See below.

An item with no price is not for sale. If the single-player game should sell nothing, say so in the same step.

### Google Play

The wizard's **Android** step leads you through this, in this order:

1. Make the app in the [Play Console](https://play.google.com/console), with a [payments profile](https://support.google.com/googleplay/android-developer/answer/3092739). Once linked it cannot be changed, and if your account is a person's, Google shows your full address to players.
2. Build, and [upload the bundle](android.md#publish-on-google-play) to internal testing. Google lets you make products only after that.
3. Make the [keys](#the-keys).
4. Send your products, passes and subscriptions to Google Play. Your prices are starting prices there: change them in the Play Console afterwards.

#### The keys

A service account is a login for a program. You make it in Google Cloud, and give it its rights in the Play Console, under **Users and permissions**. Choose **Apply** there and then save the page: **Apply** alone keeps nothing.

| Key | For | Its rights |
|---|---|---|
| Of an account for the wizard | Uploading your game and making your products in Google Play. It stays on your computer | **Admin (all permissions)**, for this app. Google takes products from no account with less |
| Of another account, for your server | A hosted game: seeing that a purchase was paid | **View financial data** and **Manage orders and subscriptions**, and no more |
| The app's licence key | The single-player game. It is no secret | It is on the app's **Monetization setup** page |

Never give your server the first key: whoever got into the server could publish updates and change prices. An Admin can also invite people to your developer account, so keep that file as you keep a password. You can delete the key in Google Cloud when you no longer need it.

#### Try it

Add your Google account under **License testing** in the Play Console: choose **Manage account**, **Play apps settings** and **Monetization settings**. A [licence tester](https://developer.android.com/google/play/billing/test) pays with test cards that take no money, and can buy in an APK you installed yourself. **Nobody else can buy in an APK**: players must install the game from Google Play.

Make no promo codes for the products and do not feature them in the store. Such a purchase belongs to no player the game knows, so it gives nothing, and Google pays it back.

## Subscriptions

Your game can sell monthly subscriptions: a hosted one through PayPal and, on Android, Google Play, and the single-player game [through PayPal](#in-the-single-player-game). They renew by themselves until the player cancels. `PromptSubscriptionPurchase`, `GetUserSubscriptionStatusAsync` and the rest work as on Roblox, and you make nothing by hand: your server or your relay makes the product and plan at PayPal the first time somebody subscribes, and the wizard makes them in Google Play when you [send your list](#google-play).

1. With PayPal, use a **business** account. PayPal asks for one.
2. In a hosted game, let players [log in](login.md) with more than a guest key. Guests are told to log in before they can subscribe.
3. In the wizard's **Purchases** step, give each subscription its price: in Robux, or in your currency for one you sell for local currency on Roblox. Roblox may refuse to give these to an API key, so be ready to type them.
4. If your game gives perks to Roblox Premium members, tick **Counts as Roblox Premium** on one subscription. Its subscribers are your Premium members, and the game's Premium prompts offer it.

Test one before you open, and cancel it: in PayPal's sandbox, and as a [Google Play licence tester](#try-it), for whom a month is 5 minutes.

In a hosted game, what a player subscribes to on one device they have on the others, and can cancel there. They cannot buy it twice.

- **Players cancel** under **Subscriptions** in the game's menu, which lists what they have, in the same prompt they subscribed in, or at PayPal or Google Play. If you hide the menu with `hide-core-menu`, give them a button that calls `PromptCancelSubscription`. They keep what they paid for to the end of the month.
- **A new price is for new subscribers.** Those you have go on paying what they agreed to. In Google Play, change the price in the Play Console or by the wizard, and do not end the old price group there unless you mean to move them.
- **A payment that fails** ends the benefits until one goes through. PayPal tries again for some days. Google Play lets the player keep them for 7 days while it tries, which you can change in the Play Console. A refund ends them at once. If you refund a month in the Play Console, cancel the subscription too, or the next month is charged.
- **A player who deletes their account** has their subscription cancelled. If PayPal or Google cannot be reached, your server tries again every 10 minutes, and its log names the subscription until it is done.
- **In Google Play only,** players can also pause a subscription, and have nothing while it rests. You can turn that off in the Play Console. Free trials and other offers you make there are not sold in the game.
- **Players who share a Google account** cannot both have the same subscription.
- **Keep your server running.** Google pays back a purchase that no server confirmed within 3 days.
- **Before you close your game or take PayPal or Google Play out of it,** [cancel every subscription](#closing-your-game). They go on charging your players whether your server runs or not.

### In the single-player game

Anyone can subscribe, with no login. Deploy the relay first: one from a PlaceWright that had no subscriptions sells none until you **deploy it again** in the **Purchases** step. Products and passes go on selling through it meanwhile.

- **The save is the only record.** A player who loses it, or moves to another computer, loses the subscription here, you cannot restore it, and PayPal goes on charging them. The prompt says so before they pay, and says how to cancel at PayPal: on paypal.com, under **Settings**, **Payments**, **Automatic payments**. Tell players who write to you the same, or cancel it for them on PayPal's site.
- **Offline** it lasts to the end of the month that is paid, and no longer. It comes back when the game is online and PayPal says that the next month is paid.
- **Cancelling offline** is kept and tried again whenever the game runs. The player is told that until then they can still be charged, and how to cancel at PayPal.
- **Your relay must stay up.** Without it nobody can subscribe, renewals are not seen, and players can cancel only at PayPal.
- **A player who takes in friends** sells nothing and has no subscription while they do.
- **Not on Android.** A single-player app sells through Google Play, which gives the app nothing signed that says until when a subscription is paid. The prompt says that it cannot be bought there.

A player who changes the game on their own machine can give themselves anything, as with every purchase there. One who stays offline and sets the clock back before the month ends can also make it last longer.

### Closing your game

PayPal and Google Play go on charging your players after your game is gone. Cancel every subscription first.

**A hosted game:**

1. Stop selling: take the subscriptions' prices out in the **Purchases** step, build, and start the new server. Leave the payment settings in.
2. In the server's folder, see how many there are. This changes nothing:

   ```sh
   ./placewright-server-linux subscriptions cancel-all      # on Linux
   .\placewright-server.exe subscriptions cancel-all        # on Windows
   ```

3. Give the same command with `--yes`. It cancels them all, at PayPal and Google Play. Players keep what they paid for to the end of the month, and nothing is refunded.
4. If it names any that are left, as when PayPal or Google cannot be reached, give it again later. It is safe to repeat, and to give while the game runs. Close the game or take the payment settings out once none is left.

Run it as the user the server runs as, with the server's environment: `PLACEWRIGHT_DATA_URL`, if you keep the database's address there. With several machines, run it on one that runs game servers, not on the coordinator's. If you took the payment settings out of `server.toml` already, name the file with `--payments payments.toml`.

**The single-player game:** taking the relay down cancels nothing, and then nobody can cancel in the game. Before you do:

1. Stop selling: take the subscriptions' prices out in the **Purchases** step, and deploy the relay again.
2. On your computer, with your PayPal secret at hand, see how many there are. This changes nothing:

   ```powershell
   $env:PLACEWRIGHT_PAYPAL_SECRET = "<your app's secret>"
   placewright-cli cancel-subscriptions placewright.toml
   ```

3. Give it again with `--yes`. It cancels them all at PayPal. Players keep what they paid for to the end of the month, and nothing is refunded.
4. If it names any that are left, give it again later. Take the relay down once none is left.

It finds those begun with the project's PayPal app and mode, live or sandbox, so keep the project as it is until then.

## Good to know

- A hosted game's server gives what was bought only after PayPal or Google says that it was paid, never on the client's word.
- What was bought in the **single-player game** is in the player's save alone. A lost save loses it, and a [subscription](#in-the-single-player-game) goes on being charged.
- A **guest** who loses their key loses what they bought. Offer another [way to log in](login.md) in a game that sells.
- A payment that takes time, as one in cash through Google Play, is given when it is paid, also if the player is away meanwhile.
- A refund takes nothing back in the game, but for a subscription.
- A hosted game's [admin panel](admin-panel.md) lists what was sold, and what was paid for and not yet given.
- Roblox's own catalogue items are not sold, also not by `PromptBulkPurchase`.
- On [several machines](hosting.md#several-machines), payments need a shared database, `data-url`.
- You are the seller. Tax, refunds and consumer law are yours to see to.

The secrets, PayPal's and your server's key to Google Play, are kept in Windows' Credential Manager and in the server's `payments.toml`, and nowhere else. The wizard's own key to Google Play is in the Credential Manager alone. Keep `payments.toml` as private as the game key.
