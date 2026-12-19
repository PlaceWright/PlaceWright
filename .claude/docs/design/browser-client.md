# The browser client

Part of the [headless core design](../core-design.md): the client in a WebAssembly module and the page that starts it. Its transport is in [quic-and-webtransport.md](quic-and-webtransport.md#the-browsers-side).

`placewright-browser` is the client in a WebAssembly module, built for `wasm32-unknown-unknown` with Luau interpreted, and the page that starts it, in `crates/browser/page`. It runs the same `Client` and `WgpuRenderer` the native player runs. What is the browser's own is chosen in `start`, its startup, and handed in:

| | Native player | Browser client |
|---|---|---|
| Clock | The machine's, from the start of the run | The page's, `performance.now()` |
| Output | `print` to standard output, warnings and errors to standard error | The console: `print` to its log, warnings to its warnings, errors to its errors |
| Surface | The window | The page's canvas, through WebGPU |
| Frames | The window's event loop | The page's `requestAnimationFrame`, which calls `BrowserClient::frame` with its time |
| Connection | What the roles' connector gives | `WebTransportConnector` to the server the coordinator gave; with no coordinator, a loopback whose far end never speaks |
| Coordinator | What the roles' link gives: `HttpsCoordinator` for `--join` | `FetchCoordinator`, the coordinator's API through the page's `fetch` |
| Guest key | Kept in the save folder | Kept in the origin's `localStorage`, made from `crypto.getRandomValues` (`getrandom` with `wasm_js`) the first time; see [below](#the-guest-key) |
| Input | The window's events | The page's DOM events; see [below](#input) |

Both hosts give each frame to `Client::frame`: what the server sent, the steps `Pace` says are due, what the client tells the server, and the render step. Then each draws the client's tree. The page sizes the canvas to its box in device pixels and hands the client a new size when it changes.

Luau's C runtime is linked as the [spike](../spikes.md#three-rules-for-the-client-crate) found. The `c_runtime` module makes Rust allocate through the C runtime and initialises the runtime once, from `start`; `unsafe` is allowed in that module alone. The page's `wasi-shim.js` supplies the eight WASI functions, with no file and no socket, and is given the module's memory before `start` is called.

**Joining.** `start(canvas, pack, coordinator)` joins when given a coordinator: `https://host:port`, or the empty string for the one that served the page. The page passes it from its address: `?join` for the page's own coordinator, `?join=<url>` for another, which must allow the page's origin ([`--allow-origin`](http-api.md#pages-from-another-origin)). `start(canvas, pack, coordinator, progress)` loads or makes the guest key, asks the join through `FetchCoordinator` (the challenge, then the join signed in the module with `placewright-login`, each a `POST` of the wire frame to `/v1/join`), waits for the answer within the [time limits](#time-limits), connects to the server's address over WebTransport and sends the ticket, all before the first frame; `progress`, a function, is told `waiting` once the coordinator has answered the challenge, `slow` once the join's answer has taken 3 seconds, and `answered`. Once the server has said which player is the client's, `frame` starts the player's own scripts, as the native player does. `leave` drops the client, which closes its connection; the server tells the coordinator.

A joined client takes the images its picture names from a client [pack](../packs.md), as the native player does: an `ImageFeed` over a loader through `PageFetch`, asked each frame for what the blocks and the sky name. The pack is `?pack=<url>`, by default `pack`, the folder beside the page, which `run --web-root` serves with the page; the default clips stay the compiled ones. **Proposed:** the `?join` parameter, and the pack beside the page by default.

**A place from a pack, without joining.** With `?pack=<url>` and no `?join`, `start` opens the pack at that URL through `PageFetch`, the page's `fetch` behind the loader's one-function `Fetch` trait. `PackScene`, a development aid, loads the start place's view, `placewright://places/start/view`, the rig and every image the place names. It sends the place view's frames from the loopback's far end, so they reach the tree through the client's own receive path, builds the rig anchored on the `SpawnLocation`, and sets the camera behind it. Images reach the renderer through the same `ImageFeed`, and each block draws untextured until its image arrives. The page's status then holds `shown`.

With neither, there is no game server: the client's tree holds only its own camera, so the page shows the empty scene, the background colour, and no client script starts. In every case a script compiled in, `GREETING`, prints from Luau and prints again after a `task.wait`, which shows the frames step the scheduler. The page keeps `window.placewright`: whether the client started, the frames drawn, when the module was ready, the client started and the first frame was drawn, `shown`, whether it has joined, the user it joined as, how many instances the server has told of, how many images have come and how many are awaited, any error, `leave()`, and for checks `characters()`, each player's name and where its character's root part is, and `camera()`, the camera's position, rotation and field of view. Setting its `snapshot` to `"wanted"` makes the next frame replace it with the canvas as a PNG data URL, since a WebGPU canvas can be read only in the task that drew it.

## The loading screen

The page covers the canvas with a loading screen until there is something to see, so a wait never looks like a fault. It shows the page's title, a bar and one line of words:

| While | It says | The bar |
|---|---|---|
| The module is fetched | Downloading the game… | The share of the bytes that have come, where the host sends a length and no compression; otherwise only that work goes on |
| The module is compiled and the client made | Starting… | Work goes on |
| The coordinator is asked | Joining the game… | Work goes on |
| Its answer takes over 3 seconds, as when it starts a game server | Starting the game's server… The first player in waits a little longer. | Work goes on |
| The game server is connected to | Connecting to the game server… | Work goes on |
| The world and its images arrive | Loading the world… | The share of the images that have come |

It fades away when the player is let in, instances have arrived and no image is awaited, or 15 seconds after the player is let in, so an image that never comes does not hold the game back. With only a pack named it goes when the static scene is whole, and with neither at the first frame. A fault turns the bar red, puts the fault's words in place of the line and shows a **Try again** button, which loads the page again. A fault after the screen has gone, a lost connection, brings it back over the game, which stays in sight behind it, titled **Disconnected**. `window.placewright.loaded` says it has gone, and `window.placewright.timings` holds when each step ended, in milliseconds from the page's start (`downloaded`, `compiled`, `waiting`, `slow`, `answered`, `started`, `connected`, `letIn`, `loaded`); the page logs them once loaded. **Proposed:** the look and the words, the button, and the 3 seconds; the title is the page's until the packager gives a game its own name.

### Time limits

Every wait of a join has a limit, a named constant in `placewright_client::limits` that the native player's `--join` shares, and running out is a fault in words a player can act on:

| Wait | Limit | What the player is told |
|---|---|---|
| The coordinator's first answer, the challenge (`REACH_LIMIT`) | 10 s | Cannot reach the game's server. Check your internet connection and try again; if it keeps happening, the server may be down. (what failed) |
| The coordinator's answer to the join, which may start a game server (`JOIN_ANSWER_LIMIT`) | 90 s, over the launcher's 60 s for a server to start | The game's server took too long to answer. Try again in a minute; if it keeps happening, the server may be busy or down. |
| The WebTransport connection (`CONNECT_TIMEOUT_MS`, [the transport's](quic-and-webtransport.md#the-browsers-side)) | 5 s | Cannot connect to the game server. Check your internet connection and try again; a firewall may be blocking it. (the reason) |
| The game server letting the player in, from the join sent (`LET_IN_LIMIT`) | 20 s | The game server did not let you in in time. Try again; if it keeps happening, the server may be busy. |

A fetch that fails at once, as when nothing listens or the coordinator does not allow the page's origin, is the first fault at once. The browser checks only the challenge against `REACH_LIMIT`; the native player's `HttpsClient` has its own 5-second connect. A refusal is shown in its own words: the coordinator's, such as another build's or a full game's, and the game server's as `the game server refused the join: <reason> (code <n>). Try joining again.` A connection closed after the player was let in is `Lost the connection to the game: <reason>. Join again to keep playing.` `Client` holds the let-in limit and the words, so both clients give them. **Proposed:** the limits and the words.

## The guest key

`LocalKeyStore` (`crates/browser/src/storage.rs`) is the `KeyStore` over the origin's `localStorage`, in the item `placewright.guest-key`, which holds the native key file's `plain` form: `placewright guest key 1 plain`, a line end, the seed in 64 lower-case hexadecimal digits and a line end. `keep` writes only when no key is there, then reads back what is there, so a tab that kept one first wins. An item that is there but does not read is an error, left as it is, and the page says to clear the site's data to play as a new guest. A page with no storage it may use, such as one with storage turned off, plays as a guest who lasts as long as the page, and says so on the console.

**Proposed: `localStorage`, not IndexedDB.** `KeyStore` is synchronous and so is `localStorage`; IndexedDB is asynchronous, and would make loading the key a promise for a few bytes. IndexedDB's one advantage, keeping a WebCrypto key that cannot be read out, does not apply: the module signs with the seed itself. Either is readable by every script on the same origin, so anything that runs in a page of that origin, an injected script included, can take the key and be that guest; a game's page should be served from an origin of its own. Clearing the site's data deletes the key, and the next load is a new guest. Two tabs that load together for the first time can each write before the other reads back; one key is kept and the other tab plays as a user nobody can log in as again, which costs nothing kept.

## Input

The page listens for its DOM events and hands each to the module, which turns it into the engine's `InputEvent`s with the native window's tables: `Key::from_code` maps a `KeyboardEvent.code` (the UI Events table the window's key codes are named after too), `MouseButton::from_index` a `MouseEvent.button`. What each method does, in `crates/browser/src/input.rs`:

| Page event | Method | Engine input |
|---|---|---|
| `keydown`, `keyup` on the window | `key(code, down)` | `KeyDown`, `KeyUp`. The page stops the browser's own handling of a key the engine has, unless Control or Meta is held or it is F5 or F12; a repeat is dropped |
| `mousedown` on the canvas, `mouseup` on the window | `button(index, down)` | `MouseButtonDown`, `MouseButtonUp`. The canvas's context menu is turned off |
| `mousemove` on the window | `pointer_moved(x, y, dx, dy, locked)` | `MouseMove`, positions in the canvas's pixels (CSS pixels times the device pixel ratio) |
| `wheel` on the canvas | `wheel(deltaY, deltaMode)` | `MouseWheel`: 100 pixels, 3 lines or 1 page a notch, the sign turned to positive away |
| `blur`, `focus` on the window | `focus(gained)` | `FocusLost`, which releases what is held, and `FocusGained` |

The pointer is held as in the native player: while `MouseBehavior` is not `Default`, after each frame the module holds it at the middle of the canvas (`LockCenter`, shift lock) or where it was (`LockCurrentPosition`, the right button turning the camera), and reports it there with the mouse's movement as the delta. The page then asks for pointer lock once, and exits it when scripts free the pointer. Under pointer lock the delta is the event's `movementX` and `movementY`; without it, because the browser refused it (it wants a click or key press first, and Escape gives it up), the pointer moves and the delta is the change of position. The canvas hides the pointer while it is held or `MouseIconEnabled` is false. The canvas is sized to its box in device pixels each frame, so a resize or a change of zoom reaches the renderer and `ViewportSize`.

**Proposed:** the same key table for page and window by `code` name, the wheel's 100 pixels and 3 lines to a notch, and the browser shortcuts left to the browser.

**Building.** `bash scripts/build-web.sh` builds the module with the `web` profile, which is release with `opt-level = "s"`, link-time optimisation, one code unit and symbols stripped; `--dev` builds the debug one. The `wasm-bindgen` tool, at the version `Cargo.lock` holds, makes the module's JavaScript; the script finds one or installs it into `<target>/tools`. There is no `wasm-opt` pass. The page, the shim and the module go to `<target>/web`, to be served over HTTP from a secure origin, which `localhost` and `127.0.0.1` are.

**The browser check.** `bash scripts/check-web.sh` builds, serves `<target>/web` on 127.0.0.1 at a port the system chooses, and opens it in headless Chrome with `--headless=new --enable-unsafe-webgpu --ignore-gpu-blocklist` and a throwaway profile in `<target>/web-check`, which it drives over the DevTools protocol with Node's own WebSocket. It passes only if the client started, drew 120 frames and printed both greeting lines, nothing was written to the console as an error, and the middle of a screenshot is the background colour. The screenshot is `<target>/web-check/browser-check.png`. When the Baseplate is at `places/01-baseplate/Baseplate.rbxl`, or at the path `BASEPLATE` names, a second check writes a client pack of it to `<target>/web-check/pack`, serves it beside the page and opens the page with `?pack=pack`; it passes only if the scene was shown with its images and the middle of `<target>/web-check/browser-pack-check.png` is not the background colour. Shader messages Chrome logs as warnings count as errors in both checks. It needs the WASI SDK, Node 22 or later and Chrome, found in the usual places or named by `CHROME`. It is not part of `scripts/check.sh`, which must pass on a machine with no browser and no graphics card; `check.sh` lints and builds the browser crate for WebAssembly whenever the WASI SDK is there.

On this machine (Chrome 159, Windows 11) the module is 5.3 MB, 1.7 MB with gzip and 1.3 MB with brotli, and the first frame is drawn about 1 to 1.2 s after the page starts loading from 127.0.0.1 with an empty cache: about 0.7 to 1 s until the module is compiled and 0.3 s to start the client. A first join of the Baseplate from 127.0.0.1, by the page's `timings`: the coordinator answers in about 0.1 s when it starts the game server, 0.02 s with one ready; the player is connected and let in by about 0.45 s; then the first frames that draw the world wait about 5.5 to 7 s for the next `requestAnimationFrame`, while each `frame` call itself takes under 25 ms, so the time is the browser's GPU process making the renderer's pipelines; every image has come 0.1 s after that. Headless Chrome there starts with an empty profile each time.

**From another origin.** The fourth check serves the page and its pack from a file server of the test's own on a second local origin, and opens `client-check.html?join=<coordinator>` there; the coordinator runs with `--allow-origin` for that origin and `--ready-server`, and the client must complete its join as in the second. The fifth opens `fault-check.html` there with `?join=` a coordinator that does not allow the origin, then an address where nothing listens: each must turn the loading screen into a fault whose words start `Cannot reach the game's server`, with the button shown.

**The mixed session** is the third check `scripts/browser-check.sh` runs, given the Baseplate: the browser client and a native client, `placewright-player --join --hidden`, on one game server. `crates/server/tests/browser/mixed.mjs` drives the page over the DevTools protocol, so its input takes the page's own DOM path: it waits for the native player, screenshots the page while that player projects inside the view (`<target>/tmp/browser/mixed/page/mixed-session.png`), walks with W, jumps with Space, turns the camera by dragging with the right button, and reloads the page. The native client walks forwards and back by recorded input and prints where it sees the browser player. It passes if the browser player walked more than 3 studs, rose more than 1, the camera turned more than 10 degrees, each side saw the other's character move, and the reload gave the same user id.

Not in the page yet: sounds, touch, and the pointer's own images, which the native player draws; the page shows the system's pointer. `Renderer::capture` fails in a browser; the page's `snapshot` reads the canvas instead.

**Proposed:** the crate split (`placewright-simulation` for what both sides step, `placewright-client` for the client, `placewright-browser` for the module); the page holding the frame loop; the `web` profile without `wasm-opt`; the browser check as a script of its own that CI may opt into; and the pack scene as a development aid.
