# The packager

The packager turns a project file and its place files into a game's [packs](packs.md). It is the library crate `placewright-packager`; the `placewright` command is a thin face on it, and the [M9 wizard](wizard.md) calls the same functions. It is [M8](roadmap.md#m8-packager-m)'s; the outputs themselves (the folder, the attached exe, the server files) are not built yet.

**Proposed:** everything in this doc but the file's name and format, `placewright.toml` in TOML.

## Section map

1. [The project file](#the-project-file)
2. [The library](#the-library)
3. [The commands](#the-commands)
4. [Baking](#baking)
5. [Defaults from Roblox](#defaults-from-roblox)
6. [What each pack holds](#what-each-pack-holds)
7. [Not built yet](#not-built-yet)

## The project file

`placewright.toml`, beside the place files or anywhere: every path in it is read from its own folder.

```toml
[game]
name = "My Game"       # required; names the files built. Not empty, none of / \ : * ? " < > |
id = 0                 # the game id saved data and tickets are kept under; default 0
key = "game-key"       # the folder the game key is kept in; default game-key

[[places]]             # one for each place file
id = 1                 # the id teleports name it by; each its own, 0 to 4294967295
file = "My Game.rbxl"  # .rbxl or .rbxlx
start = true           # players start here; needed when there are several places
max-players = 50       # players one server of it takes, 1 to 700; default 50

[outputs]              # what to build; the defaults are these
standalone = true      # the single-player game
client = false         # the client for a hosted game
server = false         # the server executables and the server pack
browser = false        # the browser client's files; needs server
attach = false         # attach the pack into the single-player exe instead of beside it
```

The single-player output's key is `standalone` because names that say single player are kept to startup by the [tier check guard](design/tier-guard.md).

Fields kept for a later version, accepted and not acted on: `game.icon`, `game.saves`, `outputs.sign` (the developer's signing command), and the tables `[assets]` (the extras list for assets named only in code) and `[avatar]` (avatar settings). Any other field is not an error: it is noted with its line, kept as written, and the note asks for its spelling to be checked.

**Reading and writing.** The file is read with [`toml_edit`](https://crates.io/crates/toml_edit) 0.25 (MIT or Apache-2.0), once with the position of every key and value, for the errors, and once as a document that can be changed. `Project::to_toml` writes the project back into that document: comments, layout, order and every field it does not know are kept; a known field the file gives keeps its place and comment with its new value; a default the file did not give is not added. A file read and written back unchanged is the same text. `toml_edit` was chosen over `toml` with `serde` because `serde` drops what it does not know, which the wizard must keep.

**Errors** name the file, the line where one is to blame, what is wrong and what to do: `placewright.toml:5: places.id must be a whole number from 0 to 4294967295, written without quotes, as id = 0`. A file that is not TOML gives the parser's words and its line; an empty one, or one with no `[game]`, shows a smallest project file. A place file that is not there is named with where it was looked for.

## The library

| Function | Does |
|---|---|
| `project::read(path)`, `project::parse(path, text)` | Reads and checks a project file into a `Project`; `read` also checks each place file is there |
| `Project::to_toml()` | The project as a project file; see above |
| `Project::new(path, name)` | A project with no file behind it yet, for the [wizard](wizard.md) |
| `project::check_name(name)` | Whether a game's name can name the files built |
| `inspect(place)` | Loads a place file and gives a `PlaceReport`: its services and what is directly under each, its scripts, every asset reference with where it is used and [what stands for it](#defaults-from-roblox), the properties a pack cannot carry, and what the loader left out |
| `build(project, build_id, progress)` | Bakes the packs, calling `progress` with step, steps and what before each step; gives `Built`: both sides' pack, the client's, the server's, and each place's report |
| `build::write(project, built, out)` | Writes the packs the outputs need under `out`: `<game name>.pwpack`, one [bundle](packs.md#the-bundle), for single player, which the runtime renamed to the game's name [finds beside it](packs.md#how-a-packaged-game-finds-its-pack); the folders `client-pack` for the client and the browser and `server-pack` for the server, which a host serves piece by piece |
| `build::check(index)` | What is wrong with a pack: `Index::misplaced`, and any asset not under `placewright://`. Empty for every pack `build` makes |

## The commands

```text
placewright check <placewright.toml | place>
placewright build <placewright.toml> [--out <folder>]
```

`check` prints what the project file says (the game, where its key is and whether it is made, each place, the outputs, a note for each field not acted on) and then each place's report; given a place file alone, it prints that place's report. The Baseplate's report lists its 84 instances in 55 services, the instances under each, no scripts, its eight references with the seven defaults mapped and the font set aside, and `unresolved: none`. `build` prints each step to standard error and each pack written with its build and size; `--out` defaults to `build` beside the project file. Both fail with the packager's words and exit 1.

## Baking

For each place, in the project's order:

1. **Scripts to bytecode.** Each `Script`, `LocalScript` and `ModuleScript`'s source is compiled with `placewright_script::compile`, `mlua`'s Luau compiler at its defaults (the same options a script compiled at run time gets), and its `Source` is set to the bytecode as bytes. A script that does not compile stops the build, named by its full name with Luau's words. The runtime runs a `Source` held as bytes as bytecode and one held as text as source; tracebacks keep the script's name and lines.
2. **The baked place:** the whole tree as its game server holds it, written by `placewright_replication::snapshot::write_whole` in the same frames as a [place view](packs.md#kinds-and-sides), but with every service, instance and property, server scripts and `ServerStorage` among them. `placewright_assets::content::read_place` reads it into a new tree as `placewright_place::load` reads a file. It is under `placewright://places/<id>`, kind `place`. The replication frames were chosen over the place file formats because `rbx_binary` reads a `Source` that is not UTF-8 as lossy text, which would break bytecode, and because the client already reads these frames.
3. **The place view**, from the baked tree, so its client scripts are bytecode too: `placewright://places/<id>/view`, kind `place-view`.

Then `placewright://places/start` and `placewright://places/start/view` are made to stand for the start place's two by `alias`, so a runtime reads the start place without knowing its id, and the index's `game` line is set to the game's name.

A value the engine keeps undecoded crosses only if `placewright_classdata::wire` has a form for it; `AssetContentMap` (the Baseplate's `Terrain.VoxelGridAssetContentMap`) was added for the baked place. Any property that still cannot is listed in the report as not carried.

**Bytecode and the build.** Luau bytecode starts with its version byte, and a Luau reads only the versions it knows (3 to 14 in the Luau the engine builds). Luau does not check bytecode for safety, so it may only come from a pack the engine trusts: every pack carries the build id and the loader refuses another build's, and the packager and the runtimes of one release are built from the same source, so a pack's bytecode is always the runtime's own. A release's build id must therefore change whenever the Luau it builds changes. A client runs the bytecode a server sends it in a client script's `Source`, as Roblox's clients do; it joins only servers of its own game and build.

**Checks.** A test bakes a place with a server script, a module, a client script and a falling part, and the Baseplate where it is present (`PLACEWRIGHT_BASEPLATE`, or `places/`), reads the baked place back through the loader from the server pack, and finds the same tree as the file loaded, every script bytecode; it then runs both for 90 steps with a player joining, as `placewright run` does, and finds the same output and the same tree.

## Defaults from Roblox

Every reference in a place's properties (text, `Content` and a font's family) that starts `rbxassetid://`, `rbxasset://`, `rbxthumb://` or `rbxhttp://`, or is a `roblox.com/asset` URL, is resolved:

| Reference | Resolution |
|---|---|
| One of the seven defaults the Baseplate names (`placewright_assets::content::REPLACEMENTS`) | Mapped by an `alias` line to our original image |
| A font Studio ships, `rbxasset://fonts/...` | Not packed: the engine draws no text yet |
| Anything else | Unresolved: reported, and shows as missing. Asset downloads are not built |

Nothing is ever fetched from Roblox, and every asset in a pack is under `placewright://`, which `build::check` holds. For the Baseplate the report's unresolved list is empty, and a test checks that each of its seven defaults resolves in the client pack to our image.

## What each pack holds

| Pack | Holds | Why |
|---|---|---|
| Both sides (single player) | Everything below | One process plays every role |
| Server | The baked place of each place, the rig and the clips | A game server runs the whole place with its server scripts; it builds characters and plays clips. It draws nothing, so no image or sound |
| Client | Every image and sound, the rig, the clips, and each place's view | A client is given the place by replication when it joins, so it needs no baked place and no server script. The view is there for what draws before a server has spoken: the browser's static scene and a loading screen. Its client scripts and modules are bytecode, so the client pack holds no script source at all |

A test cuts both from a baked place and checks the server pack holds no `image` or `sound`, the client pack no `place` or `server-script`, the client's view has no `ServerScriptService` and no source but that of its client script and its replicated module, both bytecode, and that no piece of the client pack holds the server script's names. The `client-script` and `server-script` kinds are not used: scripts travel inside their place.

## Not built yet

- **Slices 5 and 6, the outputs:** the folder with the runtime renamed and the pack beside it and its zip; the attached exe; the client, the server executables with their config file, and the browser's files; stamping the build id (until then the packs carry `BUILD_ID`); making the game key at the first build of a hosted output.
- **The server executable reading a pack's place:** its `place` command still takes a place file; the windowed player plays a pack's start place. Player limits are in the project file alone; the pack does not carry them yet.
- **The browser** reads `placewright://places/0/view`; it is to read `placewright://places/start/view`.
- **Assets that are not defaults:** downloading with the developer's credentials, converting to engine formats, sounds, and the extras list.
- **Slice 8**, the clean machine run.
