# The native player's loading screen

Part of the [headless core design](../core-design.md): what the [player](rendering.md#the-player)'s window shows from when it opens until the world can be seen, and when a join fails or a connection is lost. It mirrors the [browser's loading screen](browser-client.md#the-loading-screen).

## The window opens first

`run` first starts making the graphics device on a thread of its own, named `graphics` (`graphics::Coming`): the instance, the adapter `--gpu` names and its device, which take 0.5 to 1 s. Then it reads the files it was given, finds the pack and [wires the roles](roles.md#the-players-wiring), which takes a few milliseconds. The game's client content, `pack::Content`, is read on a thread of its own, named `content`: the engine's own pack, made in memory when the game has none, which takes about 0.25 s in a debug build as it compresses its images; the default clips; and the game's icon. Meanwhile the window opens hidden, with the game's name as its title, and is given the icon once it has come. Its surface is made on the window's thread, where the window's handle is to be had, as soon as the graphics thread has made the instance, and handed to that thread, which readies the device to draw to it ([`Graphics::attach`](rendering.md#the-renderers-start)); the window's thread keeps taking its events meanwhile. The renderer is then made with only what the loading screen needs, and the window is shown once its first frame, the loading screen, is drawn, so it never shows a blank or frozen picture. Only after that frame does the join start. The renderer's other pipelines are made on threads of their own meanwhile (`graphics::runner`, a thread for each), so no frame waits for a shader to compile.

The join is `join::Join`, polled once a frame on the window's thread. Nothing in it waits: every coordinator link answers on a thread of its own, the one a game played here runs on included, so its game server reads its place there; a connector's connection opens on its own, and the client is polled as it is in a game. In a game with a [login screen](login-screen.md) and no login kept, the join waits: the screen says `Loading the game's files…` until the content has come, the login screen takes its place, and it comes back at `Joining the game…` once the player has logged in. Once the player is let in, the game starts as soon as the content thread is done, and the screen says `Loading the game's files…` until it is.

Nothing the window's thread does from then until the world is shown is long: the client's frames run under the screen, with the [work that grows with the place](#work-spread-over-frames) spread over them. The world is drawn behind the screen only once, when it is ready to be shown, so the first frame of it is short; until then the screen covers nothing. The window stays responsive throughout, and closing it drops the join, which drops its connection and ends the run cleanly. A failure before there can be a window, such as no graphics adapter or a missing pack, is still shown in the message box of `notice.rs` when the game was started from its icon.

## Work spread over frames

`placewright-view` holds what the player and the browser client do alike in a frame. `WorldView::step` runs the client's frame with the steps that are due, and `WorldView::picture` makes the picture of its tree and gives the renderer what it needs, with the world of it from `Scenery`, which reads any tree and is what the editor shows one with; between the two the host sets its camera and its pointer. The work in them that grows with the place has a budget, `Budget`, on the host's clock. There are four kinds of it (`Work`), done in this order in a frame:

1. Building the [body of the terrain](client-and-server.md#one-frame-of-both-sides), during which the client runs no steps.
2. Meshing the terrain for the renderer, nearest the camera first ([`TerrainCache::read_within`](rendering.md#the-scene)). The player's is meshed on other threads, so that only sending it there and taking it in is in the frame.
3. Decoding images and handing them to the renderer (`ImageFeed::poll_within` and `deliver_within`).
4. Readying the picture on the graphics device, [`Renderer::prepare`](rendering.md#the-renderers-start): the pipelines the threads have made taken in, the terrain's chunks put on the device and the grass near the camera sown. In play the player has [the drawing's thread](rendering.md#the-renderers-start) do this, with a budget of its own as long as the frame's.

Those with work take turns at the budget, a frame each. A kind later in the frame has what the one whose turn it is leaves, once that one has nothing left. The kind whose turn it is does one piece even when the budget is spent. Images and meshes also have 2 ms of every frame for what has come and 2 ms for giving it to the renderer, whoever's turn it is (**Proposed**): a game's scripts fill its first seconds, and its characters would else be plain for as long. What the renderer readies on its own thread waits there for the frame before to be drawn, which on a slow graphics device outlasts the budget, so that thread then readies one piece at least, and goes on for 8 ms by its own clock (`READIES_LEAST`).

| Host | Under the loading screen | In play |
|---|---|---|
| The player | 30 ms (`LOADING_WORK`) | 4 ms (`PLAYING_WORK`), so the terrain a place streams in is built and meshed a little each frame |
| The browser client | 30 ms (`LOADING_WORK`) | 8 ms (`PLAYING_WORK`) |

`Loading`, there too, says after each frame what the world still waits for, as a step of the screen and the share of it done, or that it can be shown.

## What it shows

A dark screen (`#14171c`) with the game's name, or `PlaceWright` for a place file, a bar along which a part slides in the wizard's accent blue (`#4d74ff`), and the step in words, the browser's own:

| While | It says |
|---|---|
| The coordinator is reached, the player logged in and the join asked | Joining the game… |
| Its answer takes over `SLOW_ANSWER` (3 s), as when it starts a game server | Starting the game's server… The first player in waits a little longer. |
| The game server is connected to | Connecting to the game server… |
| The connection is open; the world and its images arrive | Loading the world… |
| The player is let in and the game's files are still being read | Loading the game's files… |
| The world has come and the terrain is being meshed or its body built | Building the terrain… |
| The world is ready but for what the renderer readies to draw it | Preparing the graphics… |

While the world's images are decoded, the bar is filled to the share of the images asked for that have been handed to the renderer, as the browser's is; while the terrain is built, to the share of the most chunks seen waiting, to be meshed or to have their body built, that are done; while the graphics are prepared, to the share of the most pieces seen waiting that are ready. Otherwise a part slides along it. A game played on this machine, alone or taking in friends, goes through the same steps, so it shows `Joining the game…` while its server starts.

The screen goes once a whole frame of the world can be presented: the player is let in, instances have arrived, no image the picture names is awaited or waits to be decoded or handed over, or 15 seconds have passed since the player was let in, the terrain the client has been sent is meshed and its body built, and the renderer has nothing left to ready for the frame. In a place that [streams](client-and-server.md#streaming-the-terrain) that is only the chunks sent with the tree, those near the player; the rest come in play. The client's frames run under the screen meanwhile, so the world and its images arrive as they would in the game; recorded input and `--frames` count from when it goes.

A player who is [teleported](teleports.md) sees the screen again from `Connecting to the game server…` on, until the next place can be seen. An interface brought along by the teleport replaces it as soon as the renderer can draw.

## Its timeline

`--timings` prints the load's timeline on standard error, in seconds from the start: when the pack's index is read, the roles started, the window opened, the graphics device made, on its thread, the renderer made, the first frame drawn, each step the screen shows, the player let in, the game's files read, the steps held and run again, and the world shown; and every frame over 50 ms, with what it spent its time on (`join`, `terrain body`, `client`, `picture and terrain mesh`, `images`, `images to the renderer`, `graphics`, `the last drawing`, `screenshot`); and what the frames of play cost, part by part ([how](rendering.md#what-the-timings-say)). So anyone can see where a load spends its time without changing code.

## Faults

A join that fails, or a connection lost in the game, turns the screen into a fault: the bar turns red (`#d9534f`), and under it a heading, what the player can do, the technical detail small beneath, and two buttons, **Retry**, which joins again from the start, and **Close**, which ends the run. Enter is **Retry** and Escape **Close**; closing the window is **Close**. A lost connection leaves the game in sight behind the screen, as the browser's **Disconnected** does; **Retry** gives up its seat first.

The words are those of [the time limits](browser-client.md#time-limits) and the coordinator's and server's refusals, which stay whole on standard error. `join::Fault` splits them: the bracketed end is the detail, the first sentence the heading (what follows a colon in it goes to the detail, and `Cannot` reads `Can't`), the rest what to do. A coordinator that cannot be reached is told in the browser's words, `limits::cannot_reach`; a lost connection is headed `Lost the connection to the game`; a different build `A different version of the game`, with its words whole beneath. So a refused connection reads **Can't reach the game's server**, then *Check your internet connection and try again; if it keeps happening, the server may be down.*, then the address and the system's error.

A run with `--hidden` has no one to press a button: a fault ends it at once, the words on standard error and a failing exit, after writing the fault screen to `--screenshot` if one was given. `--loading-screenshot` writes the loading screen as it last looked, when it gives way to the world or a fault, so one hidden run joining a closed port gives a picture of each.

## Drawing

The screen is laid out with `egui` alone (the `egui` crate with its default fonts, Ubuntu Light under the Ubuntu Font Licence), which needs no window or graphics of its own: `ui::Ui` turns the window's pointer events into `egui`'s, runs a frame, and hands the triangles and the font image to the renderer as its overlay. The renderer's `Overlay`, `set_overlay` and `set_overlay_image` are plain data and know nothing of `egui`: meshes in the picture's pixels, each with a clip and an overlay image, colours in sRGB with alpha premultiplied. `WgpuRenderer` draws them in a pass of their own over the finished picture, pointer included, in screenshots too. The same layer can draw a game's own screens later. `screen.rs` holds the loading and fault screens themselves.

**Proposed:** all of it: the graphics device made on a thread from the start, the window shown once its first frame is drawn, the pipelines made on threads, the window opened before the join, the content read on a thread while it opens, the coordinator of a game played here on a thread of its own, the join polled on the window's thread, the work spread over frames and its budgets, the world drawn behind the screen once, the steps `Loading the game's files…`, `Building the terrain…` and `Preparing the graphics…` and the bar filled by how far along, `--timings` and what it prints, the look and the words, the fault's heading and detail made from its words, **Retry** and **Close** with Enter and Escape, a lost connection shown over the game, the 15 seconds, `--frames` counted from when the screen goes, `--loading-screenshot`, and `egui` laid out by the player and drawn by the renderer.
