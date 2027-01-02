# Hosting a server

Build with the server and the client among your outputs, and with the address where players will join, such as `https://play.example.com:50000`. You need no domain and no certificate for players with the client: an IP address will do. Players in a [browser](#browser-players) need both, or a [proxy](#behind-cloudflare) that brings them.

## Start it

1. Copy `build/server` to the server machine.
2. Open its firewall, below, and set `server-ports` in `server.toml` to match.
3. Start it: double-click `placewright-server.exe` on Windows, or run `./placewright-server-linux` in the folder on [Linux, old or new](install.md#linux).
4. Open the client from `<Game>-client.zip` on another machine, and join.

As it starts, it says which version of PlaceWright it runs, with a link to the exact source code on GitHub, and which build of your game, here and in its log. Once it serves, it says where players join, which ports the game servers use and where the [admin panel](admin-panel.md) is, with the addresses in colour. Ctrl+C stops it. Every setting in `server.toml` has a comment beside it, [how players log in](login.md#changing-it-later) among them. A change takes effect when you start the server again.

To see who is playing and run the game from a web page, set a password for [the admin panel](admin-panel.md).

## Ports

| What | Protocol | Port |
|---|---|---|
| Players joining | TCP | The one in your address, such as 50000 |
| The game servers | UDP | The range in `server-ports`, such as `"50001-50020"` |

Let both in through the machine's firewall, and forward both on a router in front of it. The [admin panel](admin-panel.md#open-it) needs no port opened. Each game server takes one port of the range, and up to `max-players` players, so 20 ports with 50 players each is room for 1,000. When every port is in use, a player is told that the game is full for now.

A player whose UDP does not get through still joins, over a WebSocket on the TCP port. The game is less smooth for them, so open the UDP ports if you can. The server's log says which way each player came, and warns you when most of them come by WebSocket.

`server-host` is the name or address players reach the machine by. The build fills it in from your address.

A player who sends more than a game server takes is slowed down, and the others play on. A server takes as many connections as its `max-players` and 128 more for those who are joining. When all are taken, whoever holds the most connections without joining gives one up, so one machine cannot keep your players out. One over which nobody has joined after 20 seconds is closed, and so is a player's who is minutes behind, or whose game sends what the server cannot read.

What one player can write into the server's log is limited too. Past a few lines of a kind in a minute, the log counts the rest and says how many it left out. An error at one line of a script is written up to 100 times a minute.

## Keep these safe

- **The `save` folder** holds your players' data and accounts, and the admin panel's password and log. Keep it between updates, and back it up.
- **`game-key/game-key.pem`** proves that your server is your game's. Never share it, or the server's zip.

To update the game, build again, replace the server's folder but keep `save`, make again any change you made to `server.toml`, and hand out the new client: an older one is told to update.

## Your privacy policy

If you [made a privacy policy](android.md#your-games-page), the build puts it in the server's folder, and everybody can read it at `https://<your host>:<port>/privacy-policy`. Google Play takes that address only if your server has [a certificate from a public authority](#browser-players) or is [behind a proxy](#behind-cloudflare) that has one. To change the policy, change `privacy-policy.html` there: you need not start the server again.

## Players who want to be deleted

Players [delete their account](deleting-accounts.md) in the game's menu or at `https://<your host>:<port>/delete-account`. For one who cannot log in, you do it in the admin panel.

## Browser players

Add the browser client in the Outputs step. Players then open `https://<your host>:<port>/`.

A browser needs a certificate from a public authority for your host name, such as [Let's Encrypt](https://letsencrypt.org)'s. Name its files as `certificate` and `private-key` in `server.toml`. The same certificate serves players with the client, unless your game is [locked down](#locked-down). The browser must have WebGPU. Chrome is the one we test with and recommend.

To try it on your own machine with no certificate, set `plain-http = true` and open `http://localhost:<port>/`.

### When it runs slowly in a browser

The game picks its own graphics quality, and starts low on a phone or a tablet. One that cannot keep up 60 pictures a second is given an even 30, with more detail. To see how it runs on a device, add `?stats` to the page's address: it shows the frames a second, the time the processor and the graphics take, the quality level and the graphics card in use.

**On a laptop with two graphics cards,** Chrome and Edge on Windows usually use the slower one built into the processor, and [a page cannot change that](https://developer.chrome.com/docs/web-platform/webgpu/troubleshooting-tips). A player can:

1. Open Windows **Settings**, then **System**, **Display**, **Graphics**.
2. Add the browser, such as `chrome.exe`, or choose it in the list.
3. Set it to **High performance**, then close every window of the browser and open it again.

`?stats` then names the other card. The client that players download asks for the faster card itself.

## Behind Cloudflare

You can put your server behind Cloudflare, or any proxy that carries HTTPS and WebSocket. It gives you the certificate that browsers need, and players do not see your server's address. Players then all come by WebSocket, as Cloudflare carries no UDP, so the game is less smooth than with the UDP ports open.

1. Turn on the proxy for your domain name in Cloudflare, pointed at your server.
2. Use one of the HTTPS ports Cloudflare carries: 443, 2053, 2083, 2087, 2096 or 8443. Give it in where players join, such as `https://play.example.com:8443`, and build.
3. In Cloudflare, set SSL/TLS to **Full**. **Full (strict)** needs `certificate` and `private-key` in `server.toml`.
4. Set `no-quic-warning = true` in `server.toml`, as you know why players come by WebSocket.

With a **Cloudflare Tunnel** no port is opened. Build with the tunnel's address, such as `https://play.example.com`. In `server.toml`, set `plain-http = true` and `listen = "127.0.0.1:50000"`, and point the tunnel at `http://127.0.0.1:50000`.

Leave [Locked Down](#locked-down) off, and turn off for this name anything that asks visitors to prove they are human: your client cannot.

## Locked Down

Your client joins a server that proves it holds your game's key. At a domain name, it also accepts an ordinary certificate for that name, as a website has, so that a proxy or a bought certificate works. Whoever controls your domain, or the proxy, could then stand in for your server.

Turn on **Locked Down** in the Outputs step, or set `locked-down = true`, and the client accepts the game's key and nothing else. A proxy such as Cloudflare then does not work for players with the client. Players in a browser are not covered either way, since a browser cannot check your game's key. Leave it off if you are unsure.

## Several machines

One machine, the **coordinator**, lets players in. The others, the **hosts**, run the game servers. Choose many machines in the Outputs step, or set `hosting = "agents"`.

1. Copy `server/coordinator` to the coordinator's machine and start it as above. The first start makes `agent-secret` in its `save` folder.
2. Copy `server/host` to each host machine. Put a copy of `agent-secret` in it, beside `server.toml`. Treat it as a password.
3. In each host's `server.toml`, set `server-host` to that machine's own address, and `server-ports`.
4. Start each host.

The coordinator's machine lets in TCP on its port. Each host lets in UDP on its `server-ports`.

Before you open the game, join from outside your network until players are on every host, and check that saved data follows you from one to another. See [Before you release](what-works.md#before-you-release).

Hosts share nothing by default. Give every host the same:

- **`data-url`**, a Postgres database, so that data stores follow players from one machine to another;
- **`redis-url`**, a Redis server, so that `MessagingService` and `MemoryStoreService` reach from one game server to another. A server on one machine needs it for this too.

The coordinator has the [admin panel](admin-panel.md) for the whole game. Give it the same `data-url`, so that the panel can show saved data and purchases.

## Chat

`chat` in `server.toml` turns the game's chat on or off. Change it there or in the [admin panel](admin-panel.md), and start the server again: you need no new build, and players keep the client they have.

**What players write is filtered from the start,** in the chat and wherever a script asks `TextService` to. PlaceWright comes with a list of slurs, swearing and sexual words, in English, and shows each as `####`. To change that, set `text-filter` in `server.toml`:

| `text-filter` | What it does |
|---|---|
| Left out | The built-in words are hidden |
| `"words.txt"` | Hides the words in your file too, one on each line. A line such as `-word` lets a built-in one through |
| `"https://..."` | Asks a service of yours about each text instead |
| `"none"` | Hides nothing |

A list of words catches the plain cases, and people find ways round it. If many people play your game, use a moderation service.

## Web requests

A script's `HttpService` requests reach the internet, but not your server's own machine or network, unless `server.toml` has `http-allow-private = true`. `secrets` there names a file of the keys that scripts may send.

The [full list of flags and details](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/hosting.md) is in the repository.
