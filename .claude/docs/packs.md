# Packs and the asset loader

A pack is what a game carries besides the engine: its images, rig, clips and places. This is its layout, the loader that reads it from disk or over HTTP, and what reaches the client through it. The layout is fixed in [M7](roadmap.md#m7-browser-client-l) because streaming to the browser is what constrains it; [the packager](packager.md) bakes a game into it.

**Proposed:** everything in this doc. It is built and tested, and waits on the owner.

## Section map

1. [Layout](#layout)
2. [The index](#the-index)
3. [The bundle](#the-bundle)
4. [Kinds and sides](#kinds-and-sides)
5. [The loader](#the-loader)
6. [What reaches the client through it](#what-reaches-the-client-through-it)
7. [How a packaged game finds its pack](#how-a-packaged-game-finds-its-pack)
8. [Making a pack](#making-a-pack)
9. [The browser client's part](#the-browser-clients-part)
10. [Where M8 picks up](#where-m8-picks-up)

## Layout

A pack is an index and pieces. Each piece is a file of its own, named by the SHA-256 of its bytes as stored:

```text
<pack>/index
<pack>/pieces/<64 hex digits>
```

The same pack can also be one file, a [bundle](#the-bundle), for the single-player exe. Both forms hold the same index and the same piece bytes; only where a piece sits differs.

| Need | How the layout meets it |
|---|---|
| Fetched on demand from any static host | A piece is a plain file at a fixed path, so any file host or CDN serves it with a plain `GET`; nothing on the host runs |
| Cached for ever | A piece's name is its hash, so its bytes never change under it: a host can serve `pieces/` as immutable. Only `index` changes between builds and must not be cached long |
| A changed build refetches only what changed | A changed asset is a new piece under a new name and a changed index; every other piece keeps its name and stays cached. A test checks this |
| Integrity on load | The loader checks each piece's size and hash against the index before handing it over, and the index carries its own hash on its last line |
| The build id tied in | The index names its build; a loader told its own build refuses another, but for a [game's build](packager.md#the-build-id) of it |
| Client and server packs as subsets | Every asset has a [kind](#kinds-and-sides) that decides which sides carry it, so a side's pack is the index filtered by kind, with the same pieces. The check is a function a test calls |
| Compression a browser decodes cheaply | Per piece: images are PNG or JPEG and videos WebM, already compressed; text, sounds, fonts and meshes are raw DEFLATE when that saves an eighth. Both decode in pure Rust inside the module, with no browser API |
| Read from a folder and from one file attached to the exe | The [bundle](#the-bundle) ends with a trailer, found from the end of whatever file holds it, or, in a signed Windows exe, from where its headers say the signature starts |
| Versioned | The index's first line and the bundle's trailer carry the format version; a newer one is refused with words for the player |

Separate files were chosen over ranges into one file because a file per piece needs nothing of the host, caches by URL in browsers and CDNs, and maps directly to content addressing. Range requests are less reliably cached and some static hosts mishandle them. The loader still reads ranges, for the bundle; a host that ignores `Range` and sends the whole file still works, at the cost of the download.

Alternatives passed over: one archive (zip or tar) fetched whole, which a multi-gigabyte game cannot be in a browser; a zip read by ranges, whose central directory has no hashes and whose names are not content addresses; the browser's own `Content-Encoding`, which a static host sets only for files it chooses, so compression is ours, per piece. SHA-256 was chosen over BLAKE3 as the hash every tool and browser has.

## The index

Text, one record a line, written in a fixed order so that one pack always writes the same index:

```text
placewright-pack 2
build dev-0.0.0-wire1
sides client server
game <name>
saves data|beside <folder>
id <game id>
place <place id> <most players> [start]
options [hide-core-menu] [windowed] [no-chat] [no-player-list]
piece <hash> <stored size> <encoding> <size> [at <offset>]
asset <kind> <hash> <content id>
alias <content id> <reference>
end <hash>
```

- `game`: the game's name, as its project file gives it. Only a pack the [packager](packager.md) made has one; a packaged game keeps its saves and titles its window by it. **Proposed.**
- `saves`: where the game's player side, the single-player game and the client, keeps a player's saves, when its project chooses (`game.player-saves`): `data` and a folder in the player's application data, or `beside` and a folder beside the game's exe, its parts separated by `/`. A client pack carries it and a server pack does not. The browser client reads the index with the same parser and does not use it. **Proposed.**
- `options`: what the game's project chose other than the defaults: `hide-core-menu` leaves the [core menu](design/core-menu.md) out, and `windowed` starts the game in a window and not fullscreen; `no-chat` and `no-player-list` leave the engine's [chat](design/chat.md#a-game-without-a-chat) and [list of players](design/client-scripts.md#the-list-of-players) out. A client pack carries all four and a server pack the last two. The native player and the browser client both follow it.
- `id`: the game's id, which `game.GameId` tells and its saved data is kept under; left out for 0.
- `place`: each place of the game, with the most players a server of it takes; `start` marks the one players join in. Every side's pack names them all, since a [teleport](design/teleports.md) may go to any.
- `piece`: a piece's hash, how many bytes are stored, `none` or `deflate`, and how many bytes it holds decoded. `at` is its offset in a bundle; a folder has none. Pieces are sorted by hash.
- `asset`: a content id, such as `placewright://sky/side`, its [kind](#kinds-and-sides) and its piece. Two assets with the same bytes share one piece. Sorted by id.
- `alias`: a reference a place uses that stands for an asset, such as `rbxassetid://6444884337` for `placewright://sky/side`. A loader asked for either gets the asset. Sorted by reference.
- A reference to a thumbnail, `rbxthumb://`, is found whatever its size: under its own alias, `rbxthumb://type=T&id=N`, else as the image of the asset it is of, the game's icon, or our figure for a person (`Index::resolve`).
- `end`: the SHA-256 of every byte before its line. An index cut short or changed is refused.
- The version is read from the first line before anything else, so an index of a newer version is named as one whatever else changed: `the game's files are a newer version (pack version 3) than this copy of the game reads (up to 2). Get the current version of the game and try again`.

Text matches the rig and clip formats: written by hand in a test, readable in a diff, and read with no dependency. The index of the engine's own client pack is 40 KB.

## The bundle

```text
[piece][piece]...[index][trailer: 32 bytes]
trailer = "PWPACK" | version u16 | index offset u64 | index length u64 | pack length u64
```

Little-endian, offsets from the bundle's first byte. A reader fetches the last 32 bytes, then the index, then each piece by its `at`. The trailer is last so that a bundle appended to an executable still works: `placewright_assets::FileFetch::attached(path)` finds where the pack ends, reads the trailer there and counts every span from `end - pack length`; the loader's request for the last 32 bytes is answered with the pack's, not the file's.

Where the pack ends, `placewright_pack::bundle::attached_end` reads from the file's first 4 KB:

- **A Windows exe signed after the pack is attached.** Signing appends a certificate table after everything in the file, so the pack is no longer last. The PE optional header's fifth data directory, the security directory, holds the table's file offset and size; with a size above 0, the pack ends at that offset. Signing starts the table on an 8-byte boundary, so up to 7 zero bytes may sit between the trailer and the table: `bundle::find_trailer` looks for the trailer at each. A test builds an exe-shaped file with a pack, 0, 3 or 7 bytes of padding and a fake certificate table, and reads every asset back.
- **Anything else**, an unsigned exe and a Linux (ELF) program among them: ELF has no signature table appended to the file, so the pack ends the file.

The packager attaches the pack, and a developer who wants their own name on the file signs the exe after that. **Proposed:** the reader's 4 KB of headers and its 7 bytes of padding.

## Kinds and sides

| Kind | Holds | Client pack | Server pack |
|---|---|---|---|
| `image` | A PNG, or a JPEG as the game was given it: written again as a PNG it would only grow. The packager makes a PNG of any other type. Each is decoded as it is loaded, a JPEG by `zune-jpeg` | Yes | No |
| `font` | A font file, TrueType or OpenType, whole, or [the faces of a game's own family](design/text.md#fonts-of-a-games-own); see [text](design/text.md#fonts-in-the-pack) | Yes | No |
| `mesh` | A [mesh file](design/meshes.md) as the game was given it; a server's parts [collide as it](design/physics.md#meshes) | Yes | Yes |
| `sound` | A WAV, an Ogg Vorbis or an MP3 file; see [sound](design/sound.md#clips-in-a-pack) | Yes | No |
| `video` | A WebM file of VP8 and Vorbis; see [video](design/video.md#the-file) | Yes | No |
| `sound-lengths` | How many seconds each sound is, a line each under every name it has; see [sound](design/sound.md#between-the-sides) | No | Yes |
| `rig` | A rig in the [rig format](design/rig-and-animation.md#the-rig-format) | Yes | Yes |
| `animation` | A clip in the [clip format](design/rig-and-animation.md#the-clip-format), or the instances of a [game's own animation](design/rig-and-animation.md#a-games-own-animations) as the frames of a `place` | Yes | Yes |
| `model` | A [game's own model](design/game-models.md), as the frames of a `place` | No | Yes |
| `details` | [What is known](design/game-models.md#what-a-pack-says-of-assets) of the game's assets, bundles, outfits and users, and what players may choose to look like, as JSON | Yes | Yes |
| `client-script` | A client script's source; not used, as scripts travel inside their place | Yes | Yes |
| `server-script` | A server script's source; not used | No | Yes |
| `place` | A [baked place](packager.md#baking): the whole tree as its game server holds it, scripts as bytecode | No | Yes |
| `place-view` | A place as a client is first told of it | Yes | No |

The index's `sides` line says which sides a pack is for: both for single player, one for each of a hosted game's packs. `Index::subset(side)` gives a side's index, `Pack::subset(side)` its pieces too, and `Index::misplaced()` lists every asset of a kind none of the pack's sides carries: empty for a pack that is right. That is the check M8 slice 4 runs. A loader told its side refuses a pack that is not for it.

A `place` is the same frames for the whole tree, every service, instance and property, written by `snapshot::write_whole` and read by `placewright_assets::content::read_place` or `placewright_replication::snapshot::read_place`.

A `place-view` is the [`ToClient::Changes`](design/client-and-server.md#the-messages) frames a game server sends a client that joins, one after another, written by `placewright_replication::snapshot::write` and applied to an empty tree by `snapshot::apply`. It holds what a client is told and nothing else, so no server script's source. It lets a client show a place before any server has told it anything, which the browser's static Baseplate needs.

## The loader

`placewright-pack` is client-safe: no files, threads, sockets or clock.

### The host's one function

```rust
pub trait Fetch {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply);
}

pub enum Span { At { start: u64, len: u64 }, Last { len: u64 } }

pub enum FetchError { NotFound, Status(u16), Truncated { expected: u64, got: u64 }, Failed(String) }
```

`fetch` starts fetching and returns at once. When the answer comes, from any thread or task, the host calls `reply.send(Ok(bytes))` or `reply.send(Err(..))`. `Span::At` is `Range: bytes=start-(start+len-1)` and `Span::Last` is `Range: bytes=-len`. A location is the pack's location and a path joined with `/`: a URL for HTTP, a path for a file. A host that answers a span with the whole file is fine: the loader cuts the span out.

| Host | Fetch | Where |
|---|---|---|
| Native, files | `FileFetch`: reads in order on one thread of its own, so a slow disk holds no frame | `placewright-assets` |
| Native, HTTP | `HttpFetch`: plain HTTP/1.1, one thread a fetch, `Range` for a span, a body sized by `Content-Length`, chunked or ended by the close, at most 4 GiB of it; every address of the host is tried, each for 10 s at most; read limit 20 s | `placewright-assets` |
| In memory | `MemoryFetch`: answers within the call | `placewright-pack` |
| Browser | The page's `fetch`, in the browser client's crate | The browser client |

### The loader's interface

```rust
let mut loader = Loader::new(fetch, Location::Folder(url))   // or Location::Bundle(url)
    .expect_build(BUILD_ID)
    .expect_side(Side::Client);
loader.request("placewright://sky/side");                    // or a place's reference
let loaded: Vec<Loaded> = loader.poll(now_seconds);          // each { id, result: Result<Vec<u8>, LoadError> }
```

- `request` notes an id and never fetches inside the call; asking twice gives one answer. The index is fetched first; requests made before it comes wait for it.
- `poll(now)` starts what can start (at most `MAX_IN_FLIGHT`, 6, at once: what a browser allows one host over HTTP/1.1), takes the answers that have come, checks them and hands over each asset that is done, decoded. It goes round until nothing more happens, so answers that come within the call, as from memory, are handed over by the same poll. It never waits. `now` is the host's clock in seconds and only has to count up.
- `index()`, `failure()` and `pending()` say where it stands.

### Failures and retries

| Failure | Error | Tried again |
|---|---|---|
| The id is in no asset or alias | `Unknown` | No |
| A file is not there (404, or no file) | `Missing` | No: a piece's name never changes, so it will not appear |
| Fewer bytes than the index or `Content-Length` says | `Truncated` | Yes |
| A piece's hash or decoded size is wrong, or the index fails its own check | `Corrupt` | Yes: a proxy may have damaged it |
| Nothing within `ATTEMPT_TIMEOUT`, 30 s | `TimedOut` | Yes; a late answer is dropped |
| Status 5xx, 408 or 429, or the connection failed | `Failed` | Yes |
| Another 4xx | `Failed` | No |
| An index of a newer version | `Index(Newer)` | No |
| A pack of another build, or not for this side | `WrongBuild`, `WrongSide` | No |

A failure that is tried again waits `RETRY_DELAYS`, 1, 3 and 9 seconds, before the second, third and fourth tries; `MAX_ATTEMPTS` is 4. Each error's words name the file and how many times it was tried. When the index cannot be had, every asset asked for fails with its error.

### Telling what is fetched

A loader made with `report_to(&fetches)` notes in a `Fetches` each asset it asks for and how it ended. One `Fetches` is shared by every loader of a client, which hands it to its runtime each frame: it is what [`ContentProvider`](design/web-services.md#contentprovider) reads.

### While an image loads

Parts appear plain and fill in, as on Roblox while textures stream: `placewright_scene::images::ImageFeed` asks for each image a picture names the first time it is named, and gives it to the renderer once it has come. Until then a surface naming it is not drawn, so the part shows its own colour, and a sky face shows the clear colour. An image that cannot be had is warned of once and stays undrawn.

## What reaches the client through it

| Content | How it reached the client before | Now |
|---|---|---|
| The grid, the spawn mark, the six sky faces, the sun and the moon | Drawn in code by `placewright_scene::placeholders` at startup and given to the renderer under the place's references | Images in the pack under our own ids, the place's references as aliases, fed to the renderer by the `ImageFeed` |
| The default character's images | Drawn in code by `placewright_scene::avatar` at startup | Images in the pack under their `placewright://avatar/...` ids, fed the same way |
| The default clips | Compiled into the rig crate | The client loads them from the pack before its scripts start and adds each with `Runtime::add_animation`; one that cannot be had is warned of and the compiled clip plays |
| A game's own animations | None did | In the pack, both sides. A side asks for each as something first names it; see [a game's own animations](design/rig-and-animation.md#a-games-own-animations) |
| The default rig | Compiled into the rig crate; the server builds characters from it and a client receives them | In the pack, both sides. The client has no use for it while a server sends its character; the browser's static Baseplate builds it with `Rig::build` |
| The characters' sounds | Nothing played one | Sounds in the pack under `placewright://sounds/`, each of which the client fetches when a `Sound` first names it; see [sound](design/sound.md) |
| The terrain materials' images | Nothing drew terrain | The PNG files in `assets/terrain`, compiled into `placewright-assets` and put in the pack as they are under `placewright://terrain/<name>`, and those for steep faces in `assets/terrain/sides` under `<name>-side`; a client asks for those of the materials its terrain's ground is made of, as it first draws it; see [terrain](design/rendering.md#terrain) |
| The fonts | Nothing drew text | The files in `assets/fonts`, compiled into `placewright-assets` and put in the pack under `placewright://fonts/<file>`; a client is to ask for each when text first needs it; see [text](design/text.md#fonts-in-the-pack) |

What stays compiled in, and why:

- **The default scripts**: both sides carry their own copy by [decision](design/client-scripts.md#the-default-scripts), and the replicator recognises them by their exact source.
- **The rig and clips in the rig crate**: the game server builds characters and plays clips from them until it reads a server pack (M8), and the client keeps them as a fallback.
- **The drawing code for the images**: it makes the engine's own pack. A player given no pack makes it in memory at startup, with quick PNG compression and the other pieces as they are; once the packager attaches a pack to the exe (M8), the player can stop linking it.
- **The pointer images**: the window system needs them before anything is loaded, and they are the engine's own interface, not a game's content.

The player's `--pack <folder | file.pwpack | http://...>` reads a pack; a packaged game finds its own, [as below](#how-a-packaged-game-finds-its-pack); without one, it reads the engine's own, made in memory. Before its window opens it waits, at most `START_WAIT` (10 s), for the game's icon and the default clips; its [loading screen](design/loading-screen.md) waits for the images the first picture names, and everything later streams in.

## How a packaged game finds its pack

The single-player game is the prebuilt player renamed to the game's name. Started with no place file and no `--join`, it looks, in order, for:

1. the pack `--pack` names;
2. a pack attached to its own executable ([the bundle](#the-bundle));
3. a pack beside its executable under its name: `MyGame.pwpack` beside `MyGame.exe`, `MyGame.pwpack` beside `MyGame` on Linux. The packager's Linux program, `MyGame-linux`, shares a folder with the Windows one, so it is [given its pack attached](packager.md#the-outputs) instead.

With none it fails with words for the player, "The game's files are missing: `MyGame.pwpack` should be in the same folder as `MyGame.exe`. Unpack the whole game again, keeping its files together.", on standard error and, when it was started with no arguments at all, as one would from its icon, in a Windows message box. A game that was played and then left shows none, whatever its scripts reported. A place file given on the command line is played as before, and the pack is then only `--pack`. Joining, the player still looks, for its client content. `crates/player/src/session/pack.rs` holds the order, `pack::find`.

**A client of a hosted game** is the same player beside its client pack, with `join.toml` beside it naming the coordinator and the game key's public half (see [the client output](packager.md#the-outputs)). Started with no place file and no `--join`, the player reads that file first and joins as `--join <coordinator> --game-key <key>` would, its content from the pack beside it. A file that does not read, or lacks either field, is an error for the player.

**The game's build.** Whatever pack it found, the player reads its index before anything else and makes the index's build the one it says and compares (`placewright_roles::build::set_game`), so that a copy of another build of the same game is refused; see [the build id](packager.md#the-build-id).

From the pack it reads the place it starts in and gives it to the game server, and reads the client's content as any client pack. A packaged game's saves, its guest key among them, go where the index's `saves` line says, read once at startup: a folder in the user's application data, or one beside the executable. Without one they go in a folder named for the game in the user's application data, `%APPDATA%\MyGame` on Windows. `--save` overrides either. Its window is titled with the name: the index's `game`, else the executable's name. `pack::save_folder` holds the choice.

**The start place.** `pack::start_place` asks for `placewright://places/start` (`placewright_pack::ids::START_PLACE`), which the packager makes stand for the start place's [baked place](packager.md#baking), and the game server reads it on its own thread, given the pack as `PlaceFrom::Pack`, with `placewright_assets::content::read_place` in `start_server` in `crates/player/src/session/roles.rs`. Before the window opens, the player reads only the pack's index, about 5 ms, for the build, the game's name and where its saves go. A test has the packager build the Baseplate from a project file and checks that `placewright-player --pack <it>` plays it as the place file plays: the same tree on the server and the same scene told to the client.

**Proposed:** `.pwpack` as the extension of the pack beside the exe; the order; `join.toml` and its two fields; the words and the message box; the save folder from the index's `saves`, else named for the game, else for the executable; the title named the same way; `placewright://places/start` for the start place.

## Making a pack

`placewright_assets::content::engine()` gives the engine's own assets as a `PackBuilder`, `content::add_place_view` adds a place as a client is first told of it, and `PackBuilder::build(build, sides)` makes the `Pack`. `Pack::folder()` and `Pack::bundle()` give the files; `write_folder` and `write_bundle` put them on disk. Writing a folder keeps pieces already there, so one folder can hold the pieces of several builds.

```text
placewright-cli pack <out> [--place <place>] [--side client|server] [--bundle]
placewright serve <folder> [--port N]
```

`pack` writes a pack of the engine's assets and, with `--place`, the place's view, stamped with this build's id, and lists what it holds. `serve` serves a folder over HTTP on 127.0.0.1, with `Range` and open CORS, until stopped: for reading a pack, or the browser client's page, during development. It is not for serving players.

The engine's own pack with the Baseplate's view is 243 assets in 240 pieces, 23,877,592 bytes:

| Asset | Stored bytes |
|---|---|
| The three sky faces, each | 184,059 to 187,393 |
| The moon, the sun | 23,839; 8,110 |
| The spawn mark, the grid | 5,731; 2,796 |
| The eight avatar images | 866 to 3,827 each, 13,332 in all |
| The 21 terrain materials' colour images | 254,157 to 517,444 each, 9,783,836 in all |
| Their normal and roughness maps | 20,004 to 183,371 each, 3,585,289 in all |
| The seven side images | 275,221 to 518,740 each, 3,160,260 in all |
| Their normal and roughness maps | 18,950 to 175,301 each, 1,202,067 in all |
| The 56 fonts | 15,767 to 302,907 each, 5,382,117 in all (11,314,100 decoded) |
| The rig | 1,397 (5,293 decoded) |
| The 36 clips | 24,971 (143,161 decoded); treading water is 7,955 of it |
| The figure for a person | 11,904 |
| The nine sounds of a character | 14,156 to 132,344 each, 446,246 in all |
| The Baseplate's view | 3,015 (8,266 decoded) |

The server pack is the rig and clips, how long each sound is, and a game's meshes. The sky faces are large because their grain does not compress, and the terrain images because they are photographic detail, stored as the PNG files in `assets/terrain` are.

## The browser client's part

The browser client reads a pack when the page's address holds `?pack=<url>`:

1. `PageFetch`, in `crates/browser/src/fetch.rs`, implements `Fetch` over the page's `fetch`. A span becomes a `Range` header. A 404 answers `FetchError::NotFound`, another failure status `FetchError::Status(code)`, a rejected promise `FetchError::Failed`, and a body shorter than its `Content-Length` `FetchError::Truncated`.
2. `PackScene`, in `crates/browser/src/scene.rs`, makes a `Loader` over the URL with `expect_build(BUILD_ID)` and `expect_side(Side::Client)` and polls it each frame with the page's clock in seconds.
3. It asks for `placewright://places/start/view`, the start place's view, which `placewright-cli pack --place` and the packager both name, and sends its frames from the loopback's far end, so they reach the client's tree through its normal receive path.
4. It asks for `placewright://rigs/default`, parses it with `Rig::parse`, builds it with `Rig::build`, anchored and standing on the spawn location, and sets the camera behind it.
5. Each frame, as the player does: `ImageFeed::want_frame(&frame)`, for the images the blocks, the sky and the terrain name, `poll(now)`, `deliver(renderer)`, then draw.

**Joining.** Before a joining client asks to join, `game_build` in `crates/browser/src/lib.rs` loads the index of its client pack (by default `pack` beside the page) and calls `placewright_roles::build::set_game` with its build, as the native player does, so a page of another build of the game is refused with the usual words on its loading screen. A pack with no index there, as in development without one, leaves the runtime's id; any other failure is a fault in words.

The scene is a development aid until the client joins a server. `scripts/check-web.sh` makes a pack with `placewright-cli pack <folder>/pack --side client --place <place>` for the Baseplate, a place with every material and one with terrain, and checks the page draws each; by hand, the folder is served with `placewright serve <folder>`.

## Where M8 picks up

[The packager](packager.md) builds on this layout: it bakes each place to a `place` and a `place-view` under `placewright://places/<id>`, makes `placewright://places/start` and `placewright://places/start/view` stand for the start place's, names the game in the index, maps the defaults a place names by `alias`, cuts the client and server packs with `Pack::subset`, checking each with `Index::misplaced`, stamps the [game's build id](packager.md#the-build-id) on all three, and writes the [outputs](packager.md#the-outputs). The server executable reads its server pack's start place. Still to come:

- Assets of the game's own baked to an engine format; [images, sounds, videos and meshes](packager.md#the-games-own-assets) are packed as they are, as `placewright://assets/<id>`.
- Dropping the drawing code from the player, now that the outputs carry a pack.
