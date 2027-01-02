# The admin panel

Part of the [headless core design](../core-design.md): a web page, served by the coordinator, from which the person who hosts a game watches it and runs it.

It is [M12](../roadmap.md#m12-server-admin-panel-l) of the roadmap. **Built:** the login and [its guards](#keeping-others-out), the page's heading and tabs, the [restart](#a-restart), and the screens Overview, Game servers, [Players](#players), [Performance](#performance), the [Log](#the-log), [Player data](#saved-data), [Purchases](#purchases), [Settings](#settings) and Admin access. These are decided, and everything else in this doc is **Proposed**:

- One panel is for one game: its coordinator, all its places and game servers, and every machine that hosts them.
- It asks for a user name and a password. There is one admin.
- It listens on a port of its own, which only the server's machine can reach until the host opens it.
- Its first version does everything below, and does not only show it: kicking and banning, starting and stopping servers, saving settings, editing saved data, changing the password.
- Its first screen is the game's health and what is going on now.
- Every screen is headed by the game's name and how it is doing. Beside the name is the project's `icon`, or the game's initials when it has none; the browser's tab shows that icon too, or PlaceWright's. Nothing else in the panel needs another picture.
- PlaceWright's name and logo are in a slim bar above that, and above the sign-in card, smaller than the game's name. The logo is the one place its blue is used; the panel is otherwise white, grey and black, with colour for states and charts.

## The screens

| Screen | Shows | Does |
|---|---|---|
| Overview | What is wrong, players over 24 hours, today's joins, crashes and sales, the game servers, the machines, what happened last | Sends players an announcement; restarts the game |
| Game servers | Each server's place, machine, port, players, steps a second and memory; each machine, and [which way its players come](websocket.md#telling-the-host) | Starts, drains and stops a server |
| Players | Who plays now, everyone who has, and who is banned; for one player their server, ping, route, way to log in, time played and what they spent | Kicks, bans, lifts a ban |
| Performance | Processor, memory, network, the slowest step and the steps a second, over an hour, a day or a week, by machine or by game server | |
| Log | What the coordinator, the machines and the scripts write, by level, by writer and by words | Pauses |
| Purchases | Orders and what became of each; those paid and not yet given | |
| Player data | A player's entries in the data stores and the older versions of each | Edits an entry, puts back an older version |
| Settings | The fields of `server.toml`, and when a change to each takes effect | Saves them |
| Admin access | Who is signed in, attempts to sign in, and what was done | Changes the user name and password, the limits and the addresses allowed; signs other sessions out |

Refunds are made with the payment provider.

## Turning it on

There is no password to begin with, and no panel until there is one. On the server's machine:

```sh
placewright-server admin set-password
```

It asks for the user name and the password at the terminal, never as flags, and keeps them in the save folder. The same command sets a forgotten password, and ends every session. `placewright-server admin allow-any-address` takes back a list of addresses that shut its owner out. Both work while the game runs, which takes the change up within a second. They find the save folder as `run` does, by the `server.toml` beside the program or `--config`, or take it as `--save`. With input that is not a terminal, `set-password` reads the name and then the password, a line each.

| Field of `server.toml` | Is | Without it |
|---|---|---|
| `admin-panel` | Whether there is a panel; a build writes it and `admin-listen` from the [project file](../packager.md#the-project-file). `false`, or the flag `--no-admin-panel`, and nothing listens whatever password is set, which `set-password` says | `true` |
| `admin-listen` | Where the panel listens | `127.0.0.1:50443` |
| `admin-origin` | The origin its page is opened at, as `https://play.example.com`, when a proxy or a name of its own stands before it. HTTPS, unless it is this machine's own | The address it listens on |

With the default port taken by another program, the game runs without the panel and warns. An `admin-listen` the host chose that cannot be had stops the start.

- **From elsewhere, with nothing opened:** `ssh -L 50443:127.0.0.1:50443 <server>`, then `http://localhost:50443`. The documentation site gives this first.
- **Opened:** with `admin-listen` on any address but this machine's own it speaks HTTPS alone, with the coordinator's `certificate`, or the [game key's](http-api.md#the-game-key) own, of which a browser warns. It never speaks plain HTTP there, even with `plain-http`.
- **Behind a proxy** on the same machine it stays on `127.0.0.1`, and `admin-origin` is the public origin. It may be the game's own: the proxy sends the panel `/admin/` and `/v1/admin/`, and the game the rest. An SSH tunnel still works beside it. The address attempts are counted by is then the last in `X-Forwarded-For`, which is believed from this machine alone.

Only `run` and `coordinator` serve it. An `agent` has none: its machine is seen from the coordinator's.

## Keeping others out

The panel can edit what players saved and read what they bought, so it is guarded more closely than a player's login.

| Against | What is done |
|---|---|
| Guessing | 5 wrong passwords from an address make it wait 15 minutes, twice as long each time after, a day at most; an IPv6 address is its /64. All addresses together get 60 attempts an hour. The user name alone never locks, or anyone could shut the admin out; the admin's own address, if it signed in within 30 days, is not held to the hour's 60 |
| A weak password | 14 characters at least, and none of a list of common ones |
| A stolen file | The password is an Argon2id hash, as [a player's](identity.md#accounts) is; a session is kept as a hash |
| Telling whether a name exists | One message for a wrong name and a wrong password, after the same time |
| A stolen session | The token is 32 random bytes in a cookie that is `HttpOnly`, `SameSite=Strict`, and `Secure` where the page was opened over HTTPS; its path is `/v1/admin/`. It ends after 30 minutes of nothing done and 12 hours in any case, and with a change of password |
| Another site's page | A request that changes something must be JSON and carry the panel's own `Origin`. The `Host` must be the panel's own, which also stops a name pointed at `127.0.0.1`: `admin-origin`'s, or an address of this machine or `localhost` at any port, as a tunnel's end may be; opened to the network, any IP address |
| Script put in by a player | Names, logs and saved data are written as text, never as markup. The page's `Content-Security-Policy` allows its own files alone, and no frame |
| An unlocked computer | The password is asked again before a restart, a change of saved data, and any change to Admin access |
| Not knowing | Every attempt and every change is written down, with its address, and kept 90 days. The panel cannot remove a line |

- A change that would shut out the address it is made from is refused.
- Secrets never go to the page: not the game key, the agents' secret, a database's address, a provider's secret or a player's password hash. Google's secret can be replaced there and not read.
- Players' emails are not shown, only that a player logs in with one.

## How it is built

`placewright-admin` is a crate that is not client-safe: the page's files, compiled into it, and the routes over them. The page is plain HTML, CSS and JavaScript with no build step, in the documentation site's fonts. `crates/server/src/commands/run.rs` starts it beside the coordinator's [face](server-executable.md#the-run-command), on a thread of its own with its own listener, so nothing of it can be asked for at the players' port.

Each screen is a file of routes, `src/screens/<name>.rs`, and a file of the page, `web/screens/<name>.js`; the crate's own documentation says how to add to one. The page is at `/` and at `/admin/`, so that it can share a name with the game, and its routes at `/v1/admin/` alone, in JSON. What is seen now is asked for every 2 seconds while the page shows, which does not count as something done. The routes hold no state of the game: each question is an `Ask`, which goes to the main thread on a channel and is answered there, as a join is, by `crates/server/src/commands/panel.rs`. The heading shows the build of a packaged game, since a pack does not hold the project's `version`. What waits on a database is asked on threads of [the panel's own](#the-panels-own-handles), so a slow question never holds up a join.

### The panel's own handles

`placewright_admin::Kept` is how the panel opens the game's data store and its user records: closures made at startup by `crates/server/src/commands/panel_data.rs`, so the panel sees only the roles' traits. Three threads ask them, one for the user records, one for saved data and one for the sales, each with a handle of its own. None is opened before it is first asked, and one that fails is opened again at the next question.

- 32 questions may wait for a thread; the next is told that the database is busy. A question is answered in 10 seconds or the page says that it was not. A change that has not begun by then is never made; one that has begun is waited for, so the page never says that a change failed which was made.
- What a database answers when it fails goes to the log, never to the page.

### Asking a game server

`InProcessCoordinator` has what the panel asks for, in `crates/roles/src/coordinator/hosting.rs`, and none of it waits. Each thing done is a task: `kick`, `kick_all`, `announce`, `drain`, `stop_server` and `start_server_of` return a `TaskId`, and `outcomes` gives what came of each, once: the servers that did it, and why the others did not. `hosted_servers`, `machines` and `crashes` are read at once. `Hearing::inner` reaches them from the coordinator's loop.

- **To a game server** an order goes by the [control lines](server-executable.md#the-launchers-control-lines), `do` and `done`, and each server writes a `report` every 2 seconds. Across machines an agent carries them as [orders and news](http-api.md#agents), and adds its machine's processor, memory, network and disk. The coordinator's own machine is looked at the same way, by `placewright_native::machine`. An agent of an older build is refused already, so both ends always know the words.
- **The asker always hears something:** an order not answered in 15 seconds has failed, a start in 90, and what a server was asked fails at once when the server or its agent is lost.
- **Kick** does as [`Player:Kick`](remotes.md) does, and the player reads the message. Someone who has been given a seat and has not arrived is not there to kick, and the task says so.
- **An announcement** is a line of the system's in the chat, and a [notification](client-scripts.md#notifications) where the chat is off, left out or has no usual channel. It is shown letter for letter.
- **Draining** has the coordinator send nobody more there, by a join, a teleport or a reserved server's code. The server lets in those already on their way and no one else, and stops once it is empty, whatever the place does with its empty servers. Someone on their way who has not come in 45 seconds no longer holds it up.
- **Stopping** one server gives its players the host's words, and what the game [bound to its close](instance-tree.md#the-end-of-a-game) still runs.
- **A crash** is a server that exited with an error, did not start, or was lost with its agent. The last 1,000 are kept in memory, with when, where, why and how many played.

### What the panel asks of it

Two questions go to the main thread: `Ask::Picture`, for all that is seen of the running game, and `Ask::Order`, for one thing done. The answer to an order is kept by its `TaskId` until `outcomes` has it, so the request waits and the thread does not. A route carries its order out on a task of its own, and the record of what was done has it, or why it failed, even if the page was closed meanwhile. `crates/server/src/commands/panel_seen.rs` keeps what the coordinator itself does not: who came and left, how the last players of each machine came, and the last 100 things that happened. These begin anew with the coordinator.

- **What is wrong**, at the top of Overview: a crash in the last hour; a server silent for 10 seconds, or under 50 steps a second once it has run for 15; a machine with 90% of its memory or disk in use; and one whose players [come by WebSocket](websocket.md#telling-the-host).
- **Names.** A pack does not name its places, so a game's only place goes by the game's name, and one of several is `Place` and its id.
- **Players today** are those who came or left since midnight where the admin is, from the user records, with how many of them are new.
- Starting, draining and stopping a server, a kick and a ban ask for no password again.

### Bans

A ban is a user id, until when, what the player is told and a note for the admin. It is kept with the [user records](identity.md#bans), so coordinators that share `users-url` share bans at once. The coordinator refuses a banned user after the login and before a ticket, with the words and the time left. The panel kicks one who is playing: a ban is looked up at a join alone, so it does not end a game under way, a teleport within it, or a ticket given just before. Someone on their way in is tried again until they have arrived, or their ticket is dead. On another coordinator that shares the records, whoever is playing plays on.

The panel offers an hour, 1, 3, 7 and 30 days, a year, and for good. A new ban of a user takes the place of the one there is.

A guest can make a new key and come back, so a ban may also hold for the address the player last came from, an IPv6 one being its /64. That shuts out everyone behind the same address, which the panel says, and it ends after 30 days at most. Behind a forwarder that hides where players come from, that is everyone.

This is also what [`Players:BanAsync`](../features/players.md) lacks. It can work as Roblox documents it, on the same records.

### Players

Everyone who has come is in the [user records](identity.md#who-has-come), with when they first and last came, their last address, their ways to log in and how long they have played, found by name or id.

The coordinator tells `Attendance` who joined and left, so the time played is added as a player leaves, and the panel adds the time of one who is in.

**Delete account** on a player [deletes them](account-deletion.md), once the password is asked again: `POST players/delete`. What was done is logged as `Deleted the account of user <id>`, with no name. The list **Deleted** has who was deleted in the last 35 days, whichever way, by number alone, with how far erasing is and how many entries are left that may be about them. It leads to those entries, which **Erase** takes away with their older versions, the password asked again. The names of users who were deleted are taken out of the record of what was done, and the notes on edited entries that name them are dropped, in the same moment or within the day for one who did it themselves.

### Saved data

- With `run` the panel opens the game's [data store](data-store.md) itself, as one more server would. With `coordinator` it needs `data-url`, the database the hosts share; without it each host has data of its own, and the screen says so and shows none.
- The engine's own stores are never listed, read or written, whatever a request names: a store that `is_engines` names ([the engine's own](data-store.md)) is refused before anything is asked.
- **Finding a player's entries** is the request [`ListKeysOf`](data-store.md#for-the-admin-panel): the keys whose `user_ids` hold the user, and those whose text holds the id as a whole number, as `Player_1042`. A game that names no user ids and keys its data some other way is found by store and key.
- **An edit is a `WriteIf`** at the version that was shown, made with `Write::edit`, so it never writes over what the game saved meanwhile; the admin is shown the newer value. What was there stays as an older version, even within the hour. The value must be JSON of the kind the [services write](store-services.md), at most 4 MB of it: no name twice in an object, and no `null` but where the services write one. It is shown with a line for each member and saved without them, its numbers and names as they were typed. Its user ids and metadata stay. An older version is put back in the same way, and so is one of an entry that was removed.
- **A player who is playing** has the value in the game's memory, and the game may save over the edit when they leave. The panel says so, and offers to kick the player and then save: it waits up to 20 seconds for the player to have left, then until the entry has stayed as it is for 3 seconds. The edit is still at the version that was shown, so a last save by the game is shown and not written over.
- An ordered store keeps no older versions, so the panel's own record of the change holds the value it replaced.
- Which versions the admin wrote is kept in `admin.sqlite`, for the list of older versions to say so.

### Purchases

An [order](purchases.md#orders) is removed once what it is for is given, and leaves a line in the [history of sales](purchases.md#the-history-of-sales). `ListSales` reads it, of everyone or of one player, and `SalesTotals` adds up a day's. `ListOrders` gives the orders that are still kept: those paid and not yet given, and those begun and not paid. Sales from before there was a history are not known.

- The history is newest first, 50 to a page, and can be narrowed to a day or to what holds some words: a player's name or id, an item, or the provider's name for the payment. The days are the viewer's own.
- Each month paid for a [subscription](subscriptions.md) is a sale of its own.
- What was sold is added up over at most 50,000 sales; with more the screen says "at least". `sales_since` in `src/screens/purchases.rs` gives the same for the Overview, and keeps its answer for 10 seconds.
- With `coordinator` it needs `data-url`, as saved data does.

### Performance

The coordinator looks at every machine and game server once a second, by what [they report](#asking-a-game-server), and `samples` in `crates/server/src/commands/samples.rs` makes a minute of it: the mean of what was seen, but the most players and the slowest step. The whole game's steps are those of the server that did worst. The minutes go to `admin.sqlite` and are kept for 7 days. The first is written a few seconds after the start, so that a chart is never empty for long; the part of a minute before a stop is lost.

- **With no password there are no samples**, since the panel makes no file before there is one. They begin when one is set.
- A machine is known by its host name, or else by the address its agent comes from; the coordinator's own is "This machine", or "Coordinator" once there are others. A game server is known by its number and when it started, as the numbers start again with the coordinator.
- `GET /v1/admin/performance` is what is true now. `GET /v1/admin/performance/charts?hours=&of=` takes `1`, `24` or `168` hours, and `machines`, `servers` or the id of one. A step of a chart is 1 minute, 10 minutes or an hour. Four lines are drawn at most, and the answer says how many were left out.
- A time with no sample is a gap in the line, never 0.
- `samples::players_over` gives the players of the whole game over some hours, which the Overview draws for the last 24.

`web/chart.js` draws every chart, as SVG: a line for each thing, or an area for one alone. The values at a moment are shown to a pointer, a finger and the arrow keys, and each chart can be read as a table. Its four colours are told apart without full colour vision, and each line is named beside its colour.

### The log

What the coordinator, its game servers, its agents and the scripts write on standard error is kept in `log` in the save folder, and still goes to standard error, where a script's further lines are set in and hold nothing a terminal obeys. `placewright_native::stderr` takes the process's standard error for as long as `run` or `coordinator` goes on, and a thread passes each line on and hands it to `placewright_admin::log::Log`.

- **Kept whether or not there is a password**, so that what went wrong before the first one was set can be read. It goes on over a [restart](#a-restart), so why a start failed is in it too. With `admin-panel = false` or `--no-admin-panel` no file is written.
- **A line** has when, its level, who wrote it, the script if one printed it, and its text. A game server [marks its own](server-executable.md#the-launchers-control-lines), so a script's words are never taken for the server's. An agent sends its lines and its servers' with its [news](http-api.md#agents), and keeps none.
- **A file** is a day in UTC, `2027-01-31.log`, and goes on in `2027-01-31.2.log` after 32 MB. Files go after 14 days, and the oldest first once all are over 500 MB. Only the user the server runs as can read them.
- **A flood** holds up nobody: a line that finds no room is counted, and the log says how many were left out. Each writer has 256 KB at once and then 4 KB a second, and 2 MB may wait to be written. Standard error still gets every line.
- **A line is at most 8 KB**, and has no terminal codes, control characters or marks that turn the direction of text, so a player's words cannot move a terminal's cursor or look like another line.
- **Never a secret:** nothing is written that the log on standard error would not show, and the password in an address is masked as well.
- **When it cannot be written**, a full disk say, the game goes on, the log is tried again, and the screen says why.

`GET /v1/admin/log` takes `level`, `writer`, `scripts`, `words`, `before`, `after` and `most`, and answers with the newest first. All the words must be in a line, in any order and case. A search is made off the panel's thread, one at a time, and reads 64 MB or for 1.5 seconds at most; `older` is where the next goes on, so the page looks further back by itself. On a phone a line's text is under its time, level and writer.

### Settings

`toml_edit` changes the one field and leaves the file's comments and order. The new file is read by the code that reads it at a start, and refused with that code's words if it is wrong. The file the game last started with is kept as `server.toml.before`. An edit made over a file that has changed since the page read it is refused.

What may be changed is the list in `crates/admin/src/config/fields.rs`, and a request for any other field is refused. An empty box takes the field's line away.

| Takes effect | Fields |
|---|---|
| At once | `no-quic-warning`, and everything of Admin access but `admin-listen` and `admin-origin` |
| For servers started after | `max-players` |
| At a restart | The rest |

- A field given as a flag is shown and cannot be changed: the flag would win. Started with no config file, all are shown so.
- `data-url`, `users-url`, `redis-url`, `payments`, `secrets`, `certificate`, `private-key`, `game-key`, `agent-secret` and `save` are changed on the machine alone. So are an agent's own, in its own file. So is what names a folder that is served or read, or makes the server less safe: `pack`, `web-root`, `game-id`, `place-id`, `text-filter`, `http-allow-private`, `allow-plain-http-on-network` and `command`. The page lists those in use, in words without their secrets.
- `admin-listen` and `admin-origin` are changed in Settings, with the password asked again and a warning that the panel moves. An `admin-origin` by which the page that asks would no longer be the panel's is refused. `admin-panel` is the machine's alone, as the panel could not turn itself on again.

#### The file's rights

| The user the server runs as may write | A change |
|---|---|
| `server.toml` and its folder | A new file takes the old one's place whole, with the same owner and rights; `server.toml.before` is beside it |
| `server.toml` alone | Is written over the file, which is put back if that fails; `server.toml.before` is in the save folder |
| Not `server.toml` | Is not possible. The page says so and what to change, and every box is held |

Under systemd with `ProtectSystem=strict`, `server.toml` must be named in `ReadWritePaths=` as the save folder is, and be writable by the service's user: `chown root:<group> server.toml && chmod 660 server.toml`, as it may hold secrets.

#### A restart

`POST /v1/admin/restart` takes the password and `warn`, the seconds players are given, an hour at most; `web/restart.js` has its button, which Overview and Settings show. While one is coming the button calls it off.

- The program does it itself, with no help from a service manager and under the same process id: it stops the game servers as [stopping](server-executable.md#the-run-command) does, reads the file and [starts again](server-executable.md#starting-again). The panel's sessions go on, and agents join again.
- A file that reads wrong, a pack of another build than the one that runs, and `admin-panel = false` refuse the restart, and the game goes on.
- If it cannot start all the same, as with a port that is taken, it puts the file it last started with back, keeps the other as `server.toml.not-started`, and starts with the one before. Settings says what was wrong until the next restart, and it is written down.

Everyone who is playing is told by an [announcement](#asking-a-game-server) when the restart is asked for, with 5 minutes, 1 minute, 30 and 10 seconds left, and when it is called off. `Answering` in `crates/server/src/commands/panel.rs` says when, and `run.rs` gives it the coordinator's `announce`.

The threads that read the game's records and the one that watches the machine end with the start that made them, and each start makes its own.

### What is kept

`admin.sqlite` in the save folder holds the user name and hash, sessions, attempts, what was done, which versions of saved data the admin wrote, and a [sample](#performance) a minute of the game and of each machine and server for 7 days. [The log](#the-log) is files beside it.

### The demo

**Proposed.** The documentation site has the panel to try, at `https://placewright.dev/admin-demo/`, with no server behind it. `scripts/admin-demo.sh` makes it: the page of `crates/admin/web` as it is, with `crates/admin/demo` loaded before it. That answers each request for `/v1/admin/` in the page itself, out of a made-up game: `game.js` is the game and how it goes on, `server.js` the routes, `fields.js` the settings, and `start.js` what stands in for `fetch` and fills in the password. Nothing is sent or kept, so a reload begins again.

It may not drift from the panel. Tests of `placewright-admin` fail if a route or a settings field is missing from it, and `crates/server/tests/browser/admin-demo.mjs` compares the shape of its answers with a real panel's, then does on its page what an admin would. A new route needs an answer in `server.js`.

## Checks

- Each guard in [the table](#keeping-others-out) has a test that fails without it, over HTTP against a server process.
- Each action is tested from the panel's route to what a player sees, with `run` and with a coordinator and an agent.
- The page is driven in headless Chrome at a computer's and a phone's width, with a player's name, a log line and a saved value that are markup.
