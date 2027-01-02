# Deleting an account

Part of the [headless core design](../core-design.md): how a player's account and what the game keeps about them is deleted, by whom, what is still kept, and why. Google Play asks for it [in the app and on a web page](https://support.google.com/googleplay/android-developer/answer/13327111), and the [privacy policy](../packager.md#what-a-store-asks-for) we write promises it. **Proposed:** the numbers, and what the sections below mark so.

## The ways to it

| Who | Where | What shows that it is theirs |
|---|---|---|
| A player | **Delete account** in the [core menu](core-menu.md), beside their name, in the native player and in a browser | Their login made anew on the [login screen](login-screen.md#deleting-the-account); for a guest, a signature of the device's key made for this alone |
| A player without the game | [`/delete-account`](#the-page) on the game's server | A login there |
| The admin | **Delete account** on a player in the [admin panel](admin-panel.md#players) | The admin's password, asked again |

- **Nobody says whose account is deleted.** The message holds a login and no user: the server takes the user from it.
- **A login is fresh for 10 minutes** (`FRESH_LOGIN_MS`). A session made earlier is refused as `NotFresh`, so a kept login, or a stolen one, deletes nothing. A guest signs a challenge with the purpose `placewright guest deletion 1`, so a signature made to join is good for no deletion, and the other way round.
- **Each way says what is lost and that it cannot be undone,** and asks once more, before anything is sent.

## What becomes of each thing

| What | Where | What becomes of it |
|---|---|---|
| Name, when they came and played, last address | `users`, in the [user records](identity.md#the-records) | Deleted at once |
| Ways to log in, password, sessions | The same | Deleted at once: every device is logged off |
| A ban | The same | Deleted; if it holds, [what keeps it](#a-ban) stays until it ends |
| What the game saved | The [data store](data-store.md), older versions too | [Erased](#saved-data) in the minutes after |
| Passes owned, orders begun | The [ledger](purchases.md#orders), in the data store | Erased. An order that was paid and not given becomes a declined sale, for the admin to give the money back |
| Subscriptions | The [data store](subscriptions.md#deleted-accounts) | Cancelled at the provider, and then erased. Until it has done so the record stays, and the log says so |
| Sales | The [history of sales](purchases.md#the-history-of-sales) | Kept for 2 years from the sale: the user's number, no name |
| What the admin did | `actions` in `admin.sqlite` | Kept for its 90 days with `user <id>` for the name; notes on edited entries that name the user are deleted |
| The servers' log | `log` in the save folder | Goes with its days, after 14 |
| Memory stores | Redis or the coordinator's memory | Ends by itself, in 45 days at most |
| The kept login, the guest's key, the look | The player's device | The game forgets the kept login. The key and the look stay there until the player clears the game's data, and with the key they are a new guest |
| That the user was deleted | `deletions` and `erasures` in the user records | The number alone, for 35 days |

Chat is stored nowhere. A backup that the host made is the host's to look after.

**Why sales stay:** refunds, and the accounts that the law has most sellers keep. What a developer's own law says may be longer or shorter; the policy says 2 years, as the engine does.

## How it goes

1. `UserRecords` removes the user in one transaction, and in the same one notes the deletion. From then on no login is theirs, and a user id is never given twice.
2. `Erasing`, in the coordinator's process, looks for such notes every 2 seconds, whichever way or machine they came from. It has the user kicked from every game server of the game, and waits until they are in none and 3 seconds more, for what the scripts save as a player leaves; after 60 seconds it goes on all the same.
3. A thread of its own erases the data store, and notes the pass.
4. It goes through the store again **an hour, a day and 28 days** after: for a save that was tried again late, or a script that wrote about a player who was gone.

What is cut short is begun again from the note, since each step may be done twice. A store that cannot be reached is tried again each minute. Each game of several that share `users-url` has passes of its own, so each erases its own store.

**On several machines** with one `data-url`, the coordinator does it. Where each [agent](server-executable.md#the-agent-command) keeps a store of its own, the order `erase` goes to every agent at each pass, and to one that joins later for the 35 days that the deletion is known. An agent that stays away for longer keeps what it has, and how many keys it left is in its log alone.

**Alone.** A game played alone with a [login screen](login-screen.md) has the same, on the device. One without has one player and no account: clearing the game's data is its deletion, which the policy says how to do.

## Saved data

Scripts choose their own keys, so no engine can know them all. Roblox asks the developer for [templates with `{UserId}`](https://create.roblox.com/docs/cloud-services/data-stores/right-to-be-forgotten), up to 100, and deletes what fits them; what does not fit is the developer's to delete by hand. Ours are the same templates, a `PlayerKeys` of `store`, `scope` and `key`, and most are found for the developer. These are erased, standard and ordered:

1. **Keys the scripts make of a player's number,** as `"player-" .. player.UserId`, [found by the packager](../packager.md#which-saved-data-is-about-a-player).
2. **Keys the developer writes down** as [`[[player-data]]`](../packager.md#the-project-file).
3. **Entries whose `userIds`** name this user and nobody else. `SetAsync` takes them, which is how Roblox has a developer [mark what is about whom](https://create.roblox.com/docs/cloud-services/data-stores).

**What is left** is not guessed at. A key that only holds the number, as an old `Player_1042` would, may be of something else, and an entry with several users is about the others too. Such keys are counted. The log says how many there are, and the panel's list of who was deleted shows it with a link to the entries, where the admin can **Erase** each for good.

**What nothing here finds,** the developer is told of where they build: a key with a player's name or a random id in it, and what scripts sent elsewhere with `HttpService`.

## A ban

Deleting must not end a ban. If one holds, `kept_bans` keeps one row for each way the user logged in: the SHA-256 of the way and its id, until when, the words they were told and when it was made. The banned address stays for what is left of its 30 days. The admin's note, the name and the number are dropped. Who comes back with the same login is a new user who is banned for the rest of the time.

A hash of an email or a Steam number can be tried against a list of them, so it hides less than it seems. It is the least that still knows the login again. A guest with a new key is somebody new, as without a deletion.

## The page

`GET /delete-account` on the coordinator, for everybody, in every game with a coordinator ([`account.rs`](../../../crates/server/src/coordinator/account.rs)). It names the game, says what is deleted and kept, offers the ways to log in that a page can make, and says where to write, from `contact` of [`[store-page]`](../packager.md#the-project-file), for who cannot log in. A guest's key never leaves the device, so a guest is sent to the game's menu.

- **No deletion by a link.** A `GET` only shows the page. What changes something is a `POST` of JSON, which another site cannot send without asking first, and a `Sec-Fetch-Site` other than `same-origin` is refused.
- **No cookie.** The login is in the page's memory, so a request that another site has a browser make carries none.
- **No other site's frame,** and no script but its own, by its `Content-Security-Policy`.
- **No telling who has an account.** It asks what every client asks, over the same [limits on tries](identity.md#accounts), and the same words come for an unknown email and a wrong password.
- **A login with Steam or Google makes an account if there was none,** as it does in the game, and it is then deleted. The page cannot tell before.
- **Google** sends the player back to `https://<host>/delete-account`, which has to be among the authorised redirect URIs of the web client.

## Tests

The conformance suites of `placewright-roles` have the user records and the data stores delete, keep a ban and erase, in memory, SQLite and Postgres. `crates/server/tests/admin/erasing.rs` deletes players of a running game who are playing, through the page, the login wire and the panel, with agents that keep their own stores and a coordinator started anew in between. The player's `tests/all/login.rs` and `tests/browser/login.mjs` delete from the menu and from the page. `crates/packager/tests/all/player_keys.rs` has the keys that are found and those that are told of.

## Proposed

The 10 minutes; the passes and the 35 days; the form of a kept ban; templates found in scripts over asking for all of them; keys that only hold the number left to the admin; sales kept for 2 years without the name; the page's path.
