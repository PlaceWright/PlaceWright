# The packager

The packager turns a project file and its place files into a game's [packs](packs.md). It is the library crate `placewright-packager`; the `placewright-cli` command is a thin face on it, and the [M9 wizard](wizard.md) calls the same functions. It is [M8](roadmap.md#m8-packager-m)'s.

**Proposed:** everything in this doc but the file's name and format, `placewright.toml` in TOML, and [which id each place has](#which-id-each-place-has), where what is proposed is marked.

## Section map

1. [The project file](#the-project-file)
2. [The library](#the-library)
3. [The commands](#the-commands)
4. [Baking](#baking)
5. [Defaults from Roblox](#defaults-from-roblox)
6. [The game's own assets](#the-games-own-assets)
7. [Downloading assets](#downloading-assets)
8. [What each pack holds](#what-each-pack-holds)
9. [The outputs](#the-outputs)
10. [The runtimes](#the-runtimes)
11. [The build id](#the-build-id)
12. [Checks of the outputs](#checks-of-the-outputs)
13. [Which id each place has](#which-id-each-place-has)
14. [Not built yet](#not-built-yet)

## The project file

`placewright.toml`, beside the place files or anywhere: every path in it is read from its own folder.

```toml
[game]
name = "My Game"       # required; names the files built. Not empty, none of / \ : * ? " < > |
id = 0                 # the game id saved data and tickets are kept under, 0 to
                       # 9007199254740991; default 0
key = "game-key"       # the folder the game key is kept in; default game-key
icon = "icon.png"      # a square PNG: the game's exes and its window; no default
translations = "words.csv"  # the game's translations, a CSV file; no default
version = "1.2.3"      # the game's version, on its exes; default 1.0
player-saves = "My Game"  # where the single-player game and the client keep saves; see below
saves = "save"         # where the hosted server keeps saved data, from its folder; default save

[[places]]             # one for each place file
id = 1                 # the id teleports name it by; each its own, 1 to 9007199254740991.
                       # A game of one place may leave it out, and it is then 1
file = "My Game.rbxl"  # .rbxl or .rbxlx
start = true           # players start here; needed when there are several places
max-players = 50       # players one server of it takes, 1 to 700; default 50

[outputs]              # what to build; the defaults are these
standalone = true      # the single-player game
client = false         # the client for a hosted game
server = false         # the server executables and the server pack
browser = false        # the browser client's files; needs server
attach = false         # attach the pack into the single-player exe instead of beside it
sign = ["signtool", "sign", "/a", "{file}"]   # run on the attached exe; no default
coordinator = "https://play.example.com:50000" # where clients join; the client output needs it
hosting = "run"        # the server on one machine; "agents" for many. Default run
coordinator-for-hosts = "https://10.0.0.2:50000"  # where host machines join, if not coordinator

[assets]
folder = "assets"      # the files of the game's own assets, each named for its id; default assets
ffmpeg = "C:/ffmpeg/bin/ffmpeg.exe"  # what converts videos; default the one on the PATH
extra-ids = [123456, 123457]  # assets to add that no place names in a way that can be read; no default
skipped-ids = [1234567]       # possible assets that are none; no default

[avatar]               # how players look; the defaults are these, and no lists
choose = true          # players choose how they look
originals = true       # among our own hair, faces and clothes
colors = true          # and a colour of skin
size = true            # and a height and width
hair = [123458]        # the game's own to choose from, by asset id
faces = [123459]
shirts = [123460]
pants = [123461]
accessories = [123462]
everyone = 123463      # the outfit everyone wears, under what is chosen; no default

[options]              # the single-player game and both clients; the defaults are these
hide-core-menu = false # leave the core menu and its button out; default false
fullscreen = true      # start filling the screen; default true
chat = true            # the chat system; false leaves all of it out
player-list = true     # the list of players; false leaves it out
```

`places.id` is a real place id, up to 2^53 - 1, the largest whole number a script holds exactly. With several places every one needs its own, and the error for one without says to run `check` or open the wizard, which [work the ids out](#which-id-each-place-has). **Proposed:** a game of one place may still say `id = 0`.

The single-player output's key is `standalone` because names that say single player are kept to startup by the [tier check guard](design/tier-guard.md).

`sign` is a command, as a list of words or as text split at spaces; `{file}` stands for the exe's whole path, which is added as the last word if no word holds it. It runs in the project file's folder, only when `attach` is true; one that fails, or cannot be started, stops the build with its output. `coordinator` is `https://` or, for this machine, `http://`, with a host and a port; it is written into the client's join file, and the server's config is made to match it.

`hosting` is how the server output is laid out over machines, named for the server commands it is run with: `run`, `placewright-server run` on one machine, or `agents`, `placewright-server coordinator` on one machine and `agent` on each host machine; see [the outputs](#the-outputs). `agents` needs `coordinator`, which its hosts join too unless `coordinator-for-hosts` names another address they reach the coordinator by, as on a network of their own; it is checked as `coordinator` is. The value names the commands rather than one machine or many because the [tier check guard](design/tier-guard.md) keeps those words to startup. **Proposed:** the two fields, their names and values, and `run` as the default.

`icon` is a square PNG of at least 16 pixels a side, as 256 by 256; a larger one is scaled down to 256, each pixel the alpha-weighted average of those it covers. `translations` is the file the site's localisation page exports, put in every place as a [table](design/localization.md#a-games-translations). `version` is one to four whole numbers from 0 to 65535 separated by dots; the exes' version information carries it. `player-saves` is where the single-player game and the client keep a player's saves: a folder in that player's own application data, as `"My Studio/My Game"`, or, starting `./`, one beside the game's exe, as `"./saves"`, for a game that keeps everything in its own folder; its parts are separated by `/`, and none may be empty, `.` or `..`, or hold `\ : * ? " < > |`. Without it they go in the player's application data in a folder named for the game. It is carried to the player by the pack index's [`saves` line](packs.md#the-index), and the player's `--save` still overrides it. `saves` is the server output's `save` folder. **Proposed:** the four fields, the icon's rules, the default version 1.0, and two fields for saves: `player-saves` for the player's side and `saves` for the server's, so a file written before `player-saves` keeps its meaning.

`assets.folder` is where [the game's own assets](#the-games-own-assets) are. `assets.ffmpeg` is the developer's `ffmpeg`, from the project file's folder, which [converts videos](design/video.md#converting). `extra-ids` and `skipped-ids` are [the developer's own word](#ids-added-by-hand) on which ids are assets; what is in either that [cannot be an id](#which-numbers-can-be-ids) is an error naming it. **Proposed:** the two fields and their names.

`options` is how the window of the single-player game, the Windows client and the browser client is: whether the [core menu](design/core-menu.md) is hidden, and whether the game starts fullscreen, which in a browser is [at the first press](design/core-menu.md#in-a-browser). `chat` and `player-list` say whether the game has the engine's [chat](design/chat.md#a-game-without-a-chat) and [list of players](design/client-scripts.md#the-list-of-players): without one there is nothing of it, its button in the top bar included, and no script brings it back. The pack index carries it in its [`options` line](packs.md#the-index).

`avatar` is for [a player's own look](design/appearance.md#a-players-own-look). What its lists name are assets like any other, so they are listed, downloaded and packed. `everyone` is one of [the game's outfits](#what-is-known-of-an-asset); a build whose outfit is not there fails and names the file. **Proposed:** the fields and their names, and that players choose unless `choose` is false.

A field the packager does not know is not an error: it is noted with its line, kept as written, and the note asks for its spelling to be checked.

**Reading and writing.** The file is read with [`toml_edit`](https://crates.io/crates/toml_edit) 0.25 (MIT or Apache-2.0), once with the position of every key and value, for the errors, and once as a document that can be changed. `Project::to_toml` writes the project back into that document: comments, layout, order and every field it does not know are kept; a known field the file gives keeps its place and comment with its new value; a default the file did not give is not added. A file read and written back unchanged is the same text. `toml_edit` was chosen over `toml` with `serde` because `serde` drops what it does not know, which the wizard must keep.

**Errors** name the file, the line where one is to blame, what is wrong and what to do: `placewright.toml:5: places.id must be a whole number from 1 to 9007199254740991, written without quotes, as id = 1`. A file that is not TOML gives the parser's words and its line; an empty one, or one with no `[game]`, shows a smallest project file. A place file that is not there is named with where it was looked for.

## The library

| Function | Does |
|---|---|
| `project::read(path)`, `project::parse(path, text)` | Reads and checks a project file into a `Project`; `read` also checks each place file is there |
| `project::read_unfinished(path)` | `read`, but places of several may have no id yet and get `NO_ID`, 0: for `check` and the wizard, which tell the ids |
| `place_ids::of_project(project, reports, settled)` | [The id of each place](#which-id-each-place-has) as the scripts tell it, with how sure it is and why, the ids no place was given and where the scripts disagree; `settled` holds ids not to doubt |
| `place_ids::report(project, reports)`, `untold(project, reports)`, `check_id(text)` | The lines `check` prints of the ids; the teleports whose place cannot be told; and the place id a text gives |
| `Project::to_toml()` | The project as a project file; see above |
| `Project::new(path, name)` | A project with no file behind it yet, for the [wizard](wizard.md) |
| `project::check_name(name)` | Whether a game's name can name the files built |
| `inspect(place)` | Loads a place file and gives a `PlaceReport`: its services and what is directly under each, its scripts, every asset reference with where it is used and [what stands for it](#defaults-from-roblox), the properties a pack cannot carry, and what the loader left out |
| `assets::of_project(project, reports, seen)` | Every asset the places name and every file in the assets folder, each once, with its kinds, its uses and where it stands; and the files named for no asset |
| `ids::check(text, sure)`, `ids::read_list(text)` | The id a text gives, or why it gives none; and every id in what is typed or pasted by hand |
| `assets::made(project, reports)`, `assets::refused(project, reports)` | The lines that make ids that cannot be told, and the numbers not taken for ids, each with why |
| `assets::attach(folder, id, file)`, `assets::store(folder, id, bytes, extension)` | Puts a file in the assets folder as an asset's, named for its id and its type |
| `assets::attach_named(folder, reference, file)` | The same for a reference that names no id |
| `build(project, build_id, progress)` | Bakes the packs, calling `progress` with step, steps and what before each step; gives `Built`: both sides' pack, the client's, the server's, and each place's report |
| `outputs::write(project, built, runtimes, out)` | Makes every [output](#the-outputs) the project asks for under `out` from the packs and the [runtimes](#the-runtimes); gives `Written`, what it made and what it skipped, each with why |
| `outputs::report(built, written)` | What a build made, in the lines `placewright-cli build` prints |
| `outputs::Runtimes::check(build)` | Fails if the runtimes folder's `build` file names another build than the packager's |
| `outputs::Runtimes::beside(program)`, `present()` | The runtimes folder a release lays out beside a program, and which runtimes it holds |
| `project::check_outputs(outputs)`, `project::check_coordinator(address)`, `project::check_coordinator_for_hosts(address)` | The file's rules for which outputs go together and for the addresses, for the wizard to check before it writes |
| `icon::read(path)`, `icon::set_exe_icon(exe, png)`, `icon::exe_icon(exe)` | The game's icon as the packs hold it, put on a Windows exe, and read back |
| `version::set_exe_version(exe, name, version)`, `version::exe_version(exe)` | A Windows exe's version information naming the game, and read back |
| `project::check_player_saves(text)`, `project::player_saves_text(saves)`, `project::parse_version(text)`, `project::check_version(text)` | The file's rules for `player-saves` and `version`, for the wizard to check before it writes |
| `build::check(index)` | What is wrong with a pack: `Index::misplaced`, and any asset not under `placewright://`. Empty for every pack `build` makes |

## The commands

```text
placewright-cli check <placewright.toml | place>
placewright-cli build <placewright.toml> [--out <folder>] [--runtimes <folder>]
placewright-cli build-id
```

`check` prints what the project file says (the game, where its key is and whether it is made, each place, the outputs; with a client or server, where players join, the hosting with the address its hosts join, and the server's save folder; the icon, the translations, the version, where players' saves go, the asset ids added by hand and left out, and a note for each field not acted on) and then each place's report; given a place file alone, it prints that place's report. The Baseplate's report lists its 84 instances in 55 services, the instances under each, no scripts, its eight references with the seven defaults mapped and the font set aside, and `unresolved: none`. It then says [which id each place has](#which-id-each-place-has), beside the project's own. After the places it lists [the project's assets](#the-games-own-assets), each once: its id, its kind, where it stands and every use. `build` prints each step to standard error, then a line `made <path>: <what>, build <id>` for each output and `skipped <output>: <why>` for each it could not make; `--out` defaults to `build` beside the project file, and `--runtimes` to `runtimes` beside the `placewright-cli` program. Both fail with the packager's words and exit 1. `build-id` prints the build id the runtimes must match.

## Baking

For each place, in the project's order:

1. **Scripts to bytecode.** Each `Script`, `LocalScript` and `ModuleScript`'s source is compiled with `placewright_script::compile`, `mlua`'s Luau compiler at its defaults (the same options a script compiled at run time gets), and its `Source` is set to the bytecode as bytes. A script that does not compile stops the build, named by its full name with Luau's words. The runtime runs a `Source` held as bytes as bytecode and one held as text as source; tracebacks keep the script's name and lines.
2. **The baked place:** the whole tree as its game server holds it, written by `placewright_replication::snapshot::write_whole` in the same frames as a [place view](packs.md#kinds-and-sides), but with every service, instance and property, server scripts and `ServerStorage` among them. `placewright_assets::content::read_place` reads it into a new tree as `placewright_place::load` reads a file. It is under `placewright://places/<id>`, kind `place`. The replication frames were chosen over the place file formats because `rbx_binary` reads a `Source` that is not UTF-8 as lossy text, which would break bytecode, and because the client already reads these frames.
3. **The place view**, from the baked tree, so its client scripts are bytecode too: `placewright://places/<id>/view`, kind `place-view`.

Then `placewright://places/start` and `placewright://places/start/view` are made to stand for the start place's two by `alias`, so a runtime reads the start place without knowing its id, the index's `game` line is set to the game's name, and, with `player-saves`, its `saves` line to where the player's side keeps saves.

A value the engine keeps undecoded crosses only if `placewright_classdata::wire` has a form for it; `AssetContentMap` (the Baseplate's `Terrain.VoxelGridAssetContentMap`) was added for the baked place. Any property that still cannot is listed in the report as not carried.

**Bytecode and the build.** Luau bytecode starts with its version byte, and a Luau reads only the versions it knows (3 to 14 in the Luau the engine builds). Luau does not check bytecode for safety, so it may only come from a pack the engine trusts: every pack carries the build id and the loader refuses another build's, and the packager and the runtimes of one release are built from the same source, so a pack's bytecode is always the runtime's own. A release's build id must therefore change whenever the Luau it builds changes. A client runs the bytecode a server sends it in a client script's `Source`, as Roblox's clients do; it joins only servers of its own game and build.

**Checks.** A test bakes a place with a server script, a module, a client script and a falling part, and the Baseplate (`PLACEWRIGHT_BASEPLATE`, or the one in `fixtures/places/`), reads the baked place back through the loader from the server pack, and finds the same tree as the file loaded, every script bytecode; it then runs both for 90 steps with a player joining, as `placewright-cli run` does, and finds the same output and the same tree.

## Defaults from Roblox

Every reference in a place's properties (text, `Content` and a font's family) that starts `rbxassetid://`, `rbxasset://`, `rbxgameasset://`, `rbxthumb://` or `rbxhttp://`, or is a `roblox.com/asset` URL, is resolved:

| Reference | Resolution |
|---|---|
| One of the seven defaults the Baseplate names (`placewright_assets::content::REPLACEMENTS`) | Mapped by an `alias` line to our original image |
| Another file Studio ships that we have an original for (`content::SHIPPED`): the older sky, its sun and moon, the default face, the death sound | Mapped to that original |
| A thumbnail of a person | Mapped to our figure |
| What the engine makes itself: the bars of a `ScrollingFrame`, a particle's detail | Not needed |
| Asset 0, as `rbxassetid://0`, which stands for no asset | Not needed |
| A font Studio ships, `rbxasset://fonts/...` | Mapped by family to one of [the engine's own fonts](design/text.md#the-families), which every client pack holds |
| Anything else with an asset id | One of [the game's own assets](#the-games-own-assets): the project's file for it, or missing |
| Anything else | [A file named for the reference](#references-with-no-id), or missing |

A default our originals stand for is never fetched, `check` and `build` fetch nothing, and every asset in a pack is under `placewright://`, which `build::check` holds. For the Baseplate the report's unresolved list is empty, and a test checks that each of its seven defaults resolves in the client pack to our image.

## The game's own assets

**Finding them.** The packager looks in every place's properties, as [above](#defaults-from-roblox), in those that hold ids by their numbers (a `HumanoidDescription`, its parts and emotes, a `CharacterMesh`), in every attribute that holds a reference, and in every script's source, disabled ones and modules too. It looks in each model file of the assets folder the same way, and in each font family's faces. The source is read into a tree of expressions with each name tied to its own variable (`luau.rs`), so a comment is not searched and two variables of one name are never mixed up. Nothing is run. Luau's own parser is not used: `mlua` gives compiled bytecode and not the tree.

| In a script | Taken as |
|---|---|
| A string holding a reference with an id, in any of the forms above | An asset; its kind is told from the property it comes to |
| A reference joined to its id, as `"rbxassetid://" .. id` | [What the id can be](#ids-joined-to-a-prefix), where that is told; else the line, with why not |
| A number, straight or [followed](#ids-joined-to-a-prefix) from a variable, given to `LoadAsset`, `LoadAssetAsync`, `require`, `Content.fromAssetId`, `Font.fromId`, `AddEmote`, `SetEmotes` or `GetKeyframeSequenceById`, or set to a property that takes an asset | A **possible** asset, marked so |
| A number in an attribute or an `IntValue`, `NumberValue` or `StringValue` whose name ends in `Id` and says it is an asset, as `SoundId` | A possible asset |
| Where a join in a script could not be followed at all: a number that script, or a module it requires, keeps under a name that says it is an asset (`Sounds`, `IconIds`, `Ids`), and an object's under any name ending in `Id` | A possible asset |
| Any other number | Nothing, however long |

A name that says something else, as `UserId`, `GamePassId` or `Prices`, is never taken by its name.

The list has each asset once, however its uses write it, with its kinds, every use (`Workspace.Floor.Decal.TextureContent`, ``script Workspace.Main:2 (from table `Ids`, joined at line 9)``) and where it stands. A use's line is where the id is written; the join's is in the brackets, with its script when that is another.

### Ids joined to a prefix

A join is a text that ends in `rbxassetid://`, or in `id=` of a `roblox.com/asset` URL, with something put after it: by `..` or `..=`, in an interpolated string, by `string.format` or `:format`, or by `table.concat` of a table written there. The prefix may be in a variable or a table itself. What comes after is followed back (`follow/`) to where it is written:

| What it is | What it can be |
|---|---|
| A variable | Everything it is set to, `a or b` and `if` expressions being either |
| `for _, id in ids`, with or without `pairs`, `ipairs` or `next`; the keys, too | Everything in the table |
| `Ids.Sword`, `Ids["Sword"]`, `Ids[1]` | That field, from where the table is written or set later: `Ids.Axe = 5`, `table.insert(Ids, 5)`, `M.Sounds = {}`, `self.ids = {}`, `_G.Ids = {}` |
| `Ids[key]`, the key not known | Everything in the table |
| A function's argument | What every call gives it, from any script, `pcall` and `task.spawn` among them |
| A function's result | What it returns, for the arguments of that call: in `asset(101)` with `return "rbxassetid://" .. id`, 101, of the kind that call's result is used as |
| `require(module)` | What the module returns, found by its path in the place, by a path as text (`"./Ids"`, `"@game/..."`), or, when the path starts from what only running gives, as the one module of that name |
| `TS.import(script, from, "Common", "ids")`, the `require` of roblox-ts, told by its name and by `script` being given first | The same, for the module at that path from the object `from`, which may be `TS.getModule(script, "@rbxts", "name")`: that package in the nearest `node_modules` going up from the script |
| `object.Value`, `object:GetAttribute("SoundId")` | What the place's object at that path holds, or, when the path starts from what only running gives, every one of that name |
| `tostring`, `tonumber`, `math.floor`, `table.freeze`, `setmetatable` and the like | What they are given |

Which branch is taken and in what order things are set is not looked at, so it finds what an id may be at any time.

An id found so is an asset, not a possible one, except where the scan had to guess: one of several unlike things in a table read by a key that is not known, a method matched by its name alone, or a [doubted table](#which-numbers-can-be-ids).

What cannot be told is reported as `asset id made as the script runs`, with the line and what stopped it: a data store, a remote event or function, the web, a text box, arithmetic, an argument of a function nothing calls, a variable or module not found. A join with some ids found and some not says so. A thumbnail's id is followed where it is of an asset; one of a person needs nothing; a line that makes any other is reported, with the name to give its picture.

A value is given up after 20,000 steps, or 60 inside one another. The text before an id in a join, and whether a thing is `game.PlaceId`, are asked of so many expressions that they are given up after 200. A script of 10,000 lines takes under a third of a second in a debug build.

### Which numbers can be ids

Every id passes one check, `ids::check`: those in references, those followed, those only possible and those added by hand.

| Rule | Why |
|---|---|
| Digits alone, space round them let pass: no sign, fraction, exponent, hexadecimal or `inf` | An id is a positive whole number |
| Not 0 | It is used for no asset, and by scripts for none yet |
| At most 999,999,999,999,999, 15 digits (`ids::LARGEST`) | The [API](https://create.roblox.com/docs/cloud/reference/features/assets) holds an id in 64 bits, but a script holds it as a number that is exact only to 2^53, 9,007,199,254,740,992. [Since 2024](https://devforum.roblox.com/t/non-sequential-asset-id-generation-coming-soon/3082004) a new id has 14 digits or more, where the ones before had 11. 15 digits leave room above those, and more is likelier to be something else |
| At least 1,000,000, 7 digits, when it is only possible because of a property or a name (`ids::LEAST_POSSIBLE`) | An index, a price or a size is most often shorter, and ids that short are of the first assets made. One joined to a prefix or given to a call that loads an asset may be as small as 1 |

The values one table gives a join are judged together. When more than a quarter are no ids, those left are marked possible, must have 7 digits, and say so: `2 of the 5 values it gives there are no asset ids`. Among ids of 7 digits or more, a shorter one counts as none.

A number that fails is reported with why, as `not taken as an asset id: Workspace.Main:3: 12 is too small to be taken as an asset id`, so it can be added by hand if it is one after all.

**Proposed:** the bounds, the quarter, and their being constants rather than settings.

### Ids added by hand

`assets.extra-ids` holds ids the developer knows and the scan cannot tell. Each is listed, downloaded and packed like any other, its use given as `added by hand`. `assets.skipped-ids` holds ids that were only possible and are none: with no file, one is `left out`, and is neither downloaded nor reported as missing. It does nothing to an asset that is more than possible.

### The files

**The assets folder** is the whole record of what is supplied: `assets` beside the project file, or `assets.folder`. A file is an asset's when its name, less one extension, is the id: `123456.png`, `123456.ogg`, `123456`. Nothing is written in the project file for it, so files can be put there by hand, by the [wizard](wizard.md) or by [downloading](#downloading-assets), and all are used alike.

- The type is told from the file's first bytes, whatever its extension, by `placewright_pack::FileType`.
- Two files for one id stop the build, which names both.
- A file taken over by another, attached or downloaded, is kept beside it as `<name>.replaced`, which is not read.
- A file whose id no place names is packed too.
- A file named for no asset is listed as not used.

#### References with no id

A reference that names no id takes a file in a folder of the assets folder named for its scheme (`placewright_pack::ids::file_of`), whatever the file's extension and in any case:

| Reference | File |
|---|---|
| `rbxasset://textures/Star.png` | `rbxasset/textures/Star.png` |
| `rbxgameasset://Images/My Potion` | `rbxgameasset/Images/My Potion.png` |
| `rbxthumb://type=GamePass&id=5&w=150&h=150` | `rbxthumb/GamePass-5.png` |

Such a file goes before what the engine has of its own. Where there is none, the list says what file to give, and of an `rbxasset://` reference that it is one of the files Roblox ships with its own programs, which PlaceWright does not use. **Proposed:** the folders and the names.

#### What is known of an asset

Four folders of the assets folder hold what Roblox's platform would tell a game, each file named for its id. What the game answers with them is in [models of a game's own](design/game-models.md#what-a-pack-says-of-assets).

| File | Holds |
|---|---|
| `details/<id>.json` | An object whose fields go over those worked out from the asset's own file, its name and type, as `GetProductInfo` gives them. A sound may have `Title`, `Artist` and `AudioType` |
| `bundles/<id>.json` | An object as `GetBundleDetailsAsync` gives it |
| `outfits/<id>.rbxm` or `.rbxmx` | A saved `HumanoidDescription`: the outfit of that id |
| `users/<id>.rbxm` or `.rbxmx` | The same, for how that user looks |

What an outfit or a user wears are assets of the project too. **Proposed:** the folders and their names.

**Into the packs.** A file the engine can use is made into what a pack holds by `placewright_place::supply`, as `placewright://assets/<id>`, with an `alias` for `rbxassetid://<id>` and for each other way the places write it:

| File | In the game |
|---|---|
| PNG or JPEG image | Yes, as it is, [wherever the engine draws an image](features/assets.md#where-an-image-is-drawn) |
| BMP, TGA, GIF or WebP image | Yes, made into a PNG; of one that moves, the first picture |
| WAV, Ogg Vorbis or MP3 sound | Yes, as it is, in a `Sound` |
| FLAC sound | Yes, made into a WAV of the same samples |
| Font file, or a font family's JSON | Yes, in [text](design/text.md#fonts-of-a-games-own) |
| Mesh file | Yes, in a `MeshPart` or a `SpecialMesh`; one that does not [read](design/meshes.md#reading-a-mesh-file) is not used, and the report says why |
| List of a `SurfaceAppearance`'s images (its `TexturePack`) | Not needed: the place names each image itself |
| Model file with an animation or an animation graph in it | Yes, on both sides, as [its instances](design/rig-and-animation.md#a-games-own-animations). The animations a graph plays are listed with the assets the game needs |
| Model file with the parts of a union in it | Yes: the union is [made from them](design/meshes.md#unions). The unions and meshes those parts name are listed with the assets the game needs |
| Model file with a decal or clothing in it, where an image is wanted | Yes, as the image it names |
| Any other model file: a model, a package, an accessory, a module | Yes, on a server, as [a model](design/game-models.md) with its unions made and its scripts compiled |
| WebM video of VP8 and Vorbis | Yes, as it is, in a `VideoFrame` |
| Any other video, as MP4 or MOV | Yes, [converted](design/video.md#converting) to one by the developer's own `ffmpeg`; without it the report says what to do |
| FBX or glTF model | No: an asset's id stands for the mesh or the model file imported from it |
| KTX or DDS texture | No: it is packed for one kind of graphics card |

`build` gives a line for each asset that is missing or whose file is not used, with why, and builds without it.

## Downloading assets

The crate `placewright-download` fetches assets the project has no file for; the [wizard](wizard.md) calls it. Only the ids in the list above are asked for, by the developer's machine, from the service itself.

**The endpoints** are documented Open Cloud ones, and no other is used:

| Endpoint | Scope | For |
|---|---|---|
| [`GET https://apis.roblox.com/asset-delivery-api/v1/assetId/{id}`](https://create.roblox.com/docs/cloud/reference/features/assets) | `legacy-asset:manage` | An address of the content, good for a short time |
| `GET https://apis.roblox.com/assets/v1/assets/{id}` | `asset:read` | Whose the asset is, to choose among keys and to say whose a refused one is. Without the scope this is left out |
| [`GET https://apis.roblox.com/cloud/v2/groups/{id}`](https://create.roblox.com/docs/cloud/reference/features/groups) | None listed | A group's name |

There is no download without a key: the service [answers 401](https://devforum.roblox.com/t/creator-action-required-new-asset-delivery-api-endpoints-for-community-tools/3574403) to a request with none. The key goes in the `x-api-key` header to that service alone; the content's own address is fetched without it. The `User-Agent` is `PlaceWright/<version>`.

**Keys.** A key made on a user's account [has that user's permissions](https://create.roblox.com/docs/cloud/auth/api-keys), in their groups too, so one may be enough. There may be several, each with a name. An asset is asked for with each in turn until one gives it, the key that last worked for its owner first. A key refused outright is asked with no more in that run. Developers report on the forum that this endpoint refuses a key owned by a group; that has not been tried here.

**Manners.** Four assets at once. An answer of 429 holds every request for as long as it asks, up to 60 seconds; a longer wait ends the run. What may pass (429, a server's error, the connection) is tried 3 times more, after 1, 3 and 9 seconds. Three assets in a row lost to the connection end the run.

**Failures** say their cause: no key, the key refused, the key without the scope (the service answers 403 `Scope not authorized.`, and the message says how to add it), not permitted (the service's `User is not authorized to access Asset.`, whatever its status; the message says to supply a file of one's own, and by the owner, where it is known, that it is one of Roblox's own assets, user 1's, which PlaceWright does not use, or names whose it is and says a key of theirs would do), not found, moderated, told to wait, the service's error, the connection, or the disk. A run ended or stopped keeps all it had fetched, and the next asks only for what is missing.

**The cache.** Everything downloaded is kept once for the user, for all their projects, and a good copy is never asked for again, as an asset's content does not change under its id:

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\PlaceWright\assets` |
| macOS | `~/Library/Caches/PlaceWright/assets` |
| Others | `$XDG_CACHE_HOME/PlaceWright/assets`, or `~/.cache/PlaceWright/assets` |

A copy is `<id>`, with `<id>.record` holding its size, SHA-256 and type, written last. One that does not match its record, or has none, is fetched again. No failure is kept there, and no file the developer supplied by hand. The project gets its own copy in its assets folder, so it builds the same on another machine and with the cache cleared.

**Tests** use a stand-in service on this machine and made-up ids and keys; none asks the real one. `crates/download/tests/fetch.rs` covers the requests as documented, the key kept from the content's host, each refusal, an address that ran out, every type of file, waiting, the cache shared, damaged and cleared, and two owners with two keys, one and none. `crates/packager/tests/all/assets.rs` covers the list, the ids added by hand, the folder and the packs; `crates/packager/tests/all/supplied.rs` each type of file from the folder to the packs, with [a place that has them all](assets-place.md); `crates/packager/tests/all/place_ids.rs` the ids of places, which `fixtures/places/11-teleport`, a lobby and an obby whose project file gives no ids, is for trying by hand; `crates/packager/tests/all/ids.rs` each way an id is joined, what is not taken, and how long a large script takes.

## What each pack holds

| Pack | Holds | Why |
|---|---|---|
| Both sides (single player) | Everything below | One process plays every role |
| Server | The baked place of each place, the game's models and meshes, the rig, the clips, and how long each sound is | A game server runs the whole place with its server scripts; it builds characters and plays clips. It draws and plays nothing, so no image or sound; its scripts are told when a sound ends, so it knows how long each is |
| Client | Every image and sound, the rig, the clips, and each place's view | A client is given the place by replication when it joins, so it needs no baked place and no server script. The view is there for what draws before a server has spoken: the browser's static scene and a loading screen. Its client scripts and modules are bytecode, so the client pack holds no script source at all |

A test cuts both from a baked place and checks the server pack holds no `image` or `sound`, the client pack no `place` or `server-script`, the client's view has no `ServerScriptService` and no source but that of its client script and its replicated module, both bytecode, and that no piece of the client pack holds the server script's names. The `client-script` and `server-script` kinds are not used: scripts travel inside their place.

## The outputs

```text
<out>/single-player/<Game>.exe   the player runtime, renamed: single player
<out>/single-player/<Game>.pwpack
                                 both sides' pack, as a bundle
<out>/single-player/<Game>-linux the Linux player runtime, both sides' pack attached
<out>/<Game>.zip                 that folder, zipped as <Game>/, for players
<out>/client/<Game>.exe          the player runtime, renamed: the client
<out>/client/<Game>.pwpack       the client pack, as a bundle
<out>/client/<Game>-linux        the Linux player runtime, the client pack attached
<out>/client/join.toml           where to join, and the game key's public half
<out>/<Game> client.zip          that folder, zipped as <Game>/, for players
<out>/server/placewright-server.exe, placewright-server-linux
                                 the server runtime for each platform there is one for
<out>/server/server.toml         the settings of `run`, and `command = "run"`
<out>/server/README.txt          how to start it, what server.toml is, the key is private
<out>/server/server-pack/        the server pack, as a folder
<out>/server/game-key/           the game key: game-key.pem and game-key.pub
<out>/server/web/                the browser client's files, with the client pack in pack/
<out>/<Game> server.zip          that folder, zipped as <Game> server/, for the host
```

The single-player folder is `single-player`, beside `client` and `server`, whatever the game's name; the exe in it and the zip carry the name, and the zip unpacks to a folder named for the game, as a player receives it. A Linux runtime's name in the outputs ends with `-linux`, so it is told from the Windows one beside it; the runtimes folder keeps the plain name. **Proposed:** the folder's name `single-player`, and the `-linux` suffix.

**The two players.** The single-player and client outputs hold a program for each platform there is a player runtime for, in one folder and one zip. The Windows one finds `<Game>.pwpack` beside it. The Linux one always has the pack attached, whatever `attach` says: a player looks for a pack [under its own name](packs.md#how-a-packaged-game-finds-its-pack), and `<Game>-linux` is not `<Game>`. So `<Game>.pwpack` is written only with the Windows program, and a zip for both platforms holds the pack twice. The Linux program is otherwise the runtime unchanged: it takes no icon or version information, and its window's icon and title come from the pack. The zip marks it runnable, and so does a build on Linux; copied from a folder built on Windows, it needs `chmod +x`. It loads the system's ALSA and udev libraries. **Proposed:** the pack attached to the Linux program.

With `hosting = "agents"`, the server output is two folders in place of `server/`'s files:

```text
<out>/server/coordinator/        for the coordinator's machine: the server runtimes, the server
                                 pack, the game key's two halves, web/ with the browser output,
                                 server.toml for `coordinator`, and README.txt
<out>/server/host/               for each host machine: the server runtimes, the server pack,
                                 game-key/game-key.pub alone, server.toml for `agent`, README.txt
<out>/<Game> coordinator.zip     the first, zipped as <Game> coordinator/
<out>/<Game> host.zip            the second, zipped as <Game> host/
```

Each output's folder is emptied before it is written, so nothing of an earlier build is left in it.

- **The game's name and version on its exes.** Each game exe, single player and client, carries version information (`RT_VERSION`): one string table in US English, Unicode, with `FileDescription`, `ProductName` and `InternalName` the game's name, `OriginalFilename` `<Game>.exe`, and `FileVersion` and `ProductVersion` the project's `version`, also as numbers in the fixed part, so Task Manager and the file's properties show the game's name and version. It is written by `editpe`, as the icon is. A runtime that is not a Windows exe, as the tests' runtimes of a few bytes, is copied unchanged unless the game has an icon. **Proposed:** the strings written and their language.
- **The icon.** With `game.icon`, the build puts the icon in the packs a client reads as the image `placewright://game/icon`, and the player, finding it in its pack at startup, makes it its window's icon. Each game exe, single player and client, is then the runtime with the icon as its main icon resource (`RT_GROUP_ICON` `MAINICON`, one image held as PNG), written in pure Rust by [`editpe`](https://crates.io/crates/editpe) 0.2 (BSD-2-Clause, without its `images` feature, so with no image library), which rebuilds the resource section and keeps every other byte; the runtime in the runtimes folder is not changed. A runtime for Windows that is not a Windows exe stops the build. **Proposed:** the icon's id, and changing the exe for it.
- **Single player.** The runtime is copied with the game's name, version and icon in its resources, so a signature on the runtime does not hold for the game's exe; the packaged game finds `<Game>.pwpack` [beside it](packs.md#how-a-packaged-game-finds-its-pack). The zip holds the folder under its name, DEFLATE, every entry dated 1980-01-01 so the same folder zips to the same bytes, written by `zip.rs` with `miniz_oxide` and `crc32fast`. With `attach = true` the exe is the runtime with the bundle appended, there is no `.pwpack` and no zip, and `sign` is then run on it, never on the Linux program; the runtime finds the pack through the exe's headers, so the certificate table signing appends does not hide it.
- **The client.** The same player, renamed, with the client pack beside it and `join.toml`:

  ```toml
  coordinator = "https://play.example.com:50000"
  game-key = "<hex of the public half>"
  ```

  Opened with no arguments, the player [joins](packs.md#how-a-packaged-game-finds-its-pack) the coordinator it names, trusting it only if its certificate holds that key.
- **The server.** Each server runtime present, the server pack, the game key's two halves, `server.toml` and `README.txt`, so `placewright-server` in that folder, double-clicked or run with no arguments, serves the game as `run`; see [started with no command](design/server-executable.md#started-with-no-command) and [the config file](design/server-executable.md#the-config-file). The README says to double-click `placewright-server.exe` on Windows or run `./placewright-server-linux` on Linux, naming only the runtimes present, what `server.toml` is, how to host for other machines when the config serves this machine alone, the ports to let in otherwise, and that `game-key.pem` is private. The packager writes the config from the project: `command = "run"`; the port of `coordinator` (50000 without one); `listen` and `server-bind` on every interface, and `server-host` the coordinator's host, unless that host is this machine's (`localhost`, `127.x`, `::1`), when both are `127.0.0.1`; `plain-http = true` for an `http://` coordinator; `save` from `game.saves`; `max-players` of the start place; `ready-server = false`; `web-root = "web"` with the browser output. `server-ports`, `allow-origin`, `certificate` and `private-key` are written as comments to fill in. The zips mark a Linux program runnable (Unix mode 755 in the central directory, made by "Unix"), so the Linux server runs where the zip is unpacked; the server's zip holds the game key's private half and is for the host alone.
- **The server for many machines.** Each folder's `server.toml` holds only fields its command takes, so neither leaves any out, and `command`, so a double-click starts the folder's command; its `README.txt` says how to start it on each platform and what to do first. The coordinator's: `command = "coordinator"`, `pack` (for the game's build), `game-key`, `save`, `listen` and the coordinator's fields as for `run`, and a comment that the first start makes the agents' secret as `<save>/agent-secret`. The host's: `command = "agent"`, `pack`, `game-key` (the folder holding the public half alone), `save`, `coordinator` (`coordinator-for-hosts`, or `coordinator`), `agent-secret = "agent-secret"`, the copy beside the config that the developer puts there by hand, and `server-bind` on every interface, or `127.0.0.1` when players join on this machine; `server-host` is left as a comment to fill in on each host, since each machine has its own, and an agent on every interface without it [refuses to start](design/server-executable.md#the-agent-command); `server-ports`, `max-servers`, `data-url` and `redis-url` are comments. The packager never makes the agents' secret, and the host's folder and zip never hold `game-key.pem`. **Proposed:** the two folders, their names, and a README in each.
- **The browser client.** In the server's folder, as `--web-root` expects: the page, the module and the client pack as `pack`, where the page looks for it.
- **The game key** is made once, at the first build of a client or server output, in the project's key folder (`game.key`, by default `game-key` beside the project file), and every later build reuses it: the client output carries its public half, the server output both halves. A lost key means a new one, and both sides built again.

A platform whose runtime is not in the runtimes folder is left out of an output and said so; an output with none for any platform is skipped and said so, and the others are made. The browser output is skipped with the server's.

**A window program.** The player for Windows is built in release as a window program (`windows_subsystem = "windows"`), so a game opened from its icon opens no console; built with debug assertions, as `cargo run` and the tests build it, it is a console program and its output shows. A release player started from a console with nothing redirected attaches to that console (`AttachConsole`), so its output still shows there; with its output sent to a pipe or a file, as a test or a launcher sends it, it writes there. The [missing-files box](packs.md#how-a-packaged-game-finds-its-pack) is unchanged. The server stays a console program.

## The runtimes

The runtimes are prebuilt per platform and the same for every game, so a developer needs no compiler. The packager reads them from a folder:

```text
runtimes/build                              the build id they are: one line
runtimes/windows-x86_64/placewright-player.exe, placewright-server.exe
runtimes/linux-x86_64/placewright-player, placewright-server    (renamed with -linux in the outputs)
runtimes/web/                               what scripts/build-web.sh writes
```

`--runtimes` names it; by default it is `runtimes` beside the `placewright-cli` program, as a release of the packager would lay it out. A `build` that is not the packager's own build id is refused, since a pack's bytecode is only for the Luau it was compiled with.

`bash scripts/fill-runtimes.sh [--linux] [--web]` fills `<target>/release/runtimes` from release builds on this machine and writes `build` with `placewright-cli build-id`. On Windows it links the C runtime into each program (`-C target-feature=+crt-static`, set for that build alone), so no Visual C++ runtime need be installed; with `--linux` it also builds the Linux server and player in WSL, offline as [hosting](hosting.md#building-on-linux) describes, in `PLACEWRIGHT_WSL_DIR` (default `~/placewright-linux`, holding the toolchain in `rust/`, the vendored crates in `vendor/` and the source in `src/`, into which the working tree is copied first), and, if the player does not build there, as without the ALSA and udev headers, says why and keeps the server; with `--web` it runs `build-web.sh` and copies its folder.

What the Windows runtimes load, all shipped with Windows: the player `kernel32`, `ntdll`, `user32`, `gdi32`, `advapi32`, `bcrypt`, `bcryptprimitives`, `crypt32`, `dwmapi`, `imm32`, `ole32`, `oleaut32`, `opengl32`, `setupapi`, `shell32`, `uxtheme`, `ws2_32` and the API set `api-ms-win-core-synch`; the server `kernel32`, `ntdll`, `advapi32`, `bcrypt`, `bcryptprimitives`, `combase`, `shell32`, `userenv`, `ws2_32` and the same API set. Direct3D 12 and Vulkan are loaded by `wgpu` when it starts, from Windows' own drivers.

## The build id

Every pack of one build carries the game's build id, `<runtime build>-game-<hex>`: the runtime's [build id](design/tickets-and-build-id.md#the-build-id), then the first 12 hex digits of the SHA-256 of the whole pack's index, written with the runtime's id, which names every piece by its hash, the game's name and every alias. The same project built from the same files gives the same id; any change to a place, an asset or the game's name gives another. The client and server packs, cut from that pack, carry the same id.

The runtime is not changed, so the id lives in the pack and is read at startup: the player reads the index of the pack it found and the server that of its server pack, and each calls `placewright_roles::build::set_game` before anything joins or serves. From then on `build::id()` is that id, and it is what a client says and what a coordinator and a game server compare, with the same words for another build as before. A loader expecting a runtime's build takes a pack of that build or of a game's build of it (`placewright_pack::build_fits`), and `set_game` refuses an id that is not this runtime's or a game's build of it. A process given no pack, as in development, keeps the runtime's id.

**Proposed:** the id's form and its 12 digits, the hash of the index as the game's content, the id kept in the pack and set at startup.

## Checks of the outputs

- `crates/packager/tests/all/outputs.rs`, with runtimes made up of a few bytes: every output's files where they belong, the runtime copied unchanged, one build id on every pack, a changed place another; the join file and config made from the project; the key made once and kept; an output whose runtime is missing skipped with its reason and the rest made; the Linux player with its pack attached in both players' outputs, runnable in their zips, and each of those outputs made with either platform's player alone; runtimes of another build refused; the attached exe being the runtime and the bundle, and the sign command run with its whole path.
- The same file, on Windows, uses a small program of Windows' own as the player runtime: the game's exe, beside its pack and attached, carries the icon made 256 pixels and version information with the game's name and version, given and default, which Windows itself reads back the same (`Get-Item`'s `VersionInfo`), still runs, and the attached pack is still found; the icon is in the game's and the client's packs and not the server's. A runtime that is not an exe stops a build with an icon, and the server's config keeps saves where the project says.
- `crates/player/tests/all/packaged.rs` plays the Baseplate's single-player output, made with the test's own player as the runtime (on Linux the `-linux` program), its pack attached with a certificate table after it, and finds the same as the place file; and the player with that pack beside it, the chat and the list of players left out. It writes no zip, which the test above covers.
- `crates/packager/tests/all/outputs.rs` also lays out a server for many machines: each folder's files and config, the host holding the public half alone and no secret, the hosts joining where players do without `coordinator-for-hosts`, loopback addresses for a coordinator on this machine, and a build without `coordinator` refused.
- The packager's and the wizard's tests bake with `build_with` at `Effort::Quick`, which compresses less and is otherwise the same build; `a_build_for_players_is_a_quick_bake_made_smaller` bakes with `build`, as a release does, and finds every asset the same and the packs smaller.
- `python scripts/outputs-check.py [--linux] [--web]` runs `fill-runtimes.sh`, builds every output from the Baseplate twice, the second build with one more place, and the server for many machines from a third project, under `<target>/outputs-check`, and checks: each Windows runtime loads only DLLs Windows ships; both single-player forms play from their folders with a bare environment (`PATH` only Windows' own folders, `--hidden --frames 150 --save`); the server output's executable, started with no arguments as a double-click starts it, serves the game from its `server.toml` and prints its banner, the first build's client joins it from its join file, and the second build's client is refused with `This copy of the game is a different version from the server's`; the packaged coordinator, given only `--save`, makes the agents' secret, which is copied into the host's folder, two packaged hosts started from it with their own `--save` join it, a host given a wrong secret is refused, and that build's client joins and is placed on a host; the server's zip lists the Linux server, `placewright-server-linux`, as `-rwxr-xr-x`, and the single-player and client zips the Linux player, when there is a runtime for it; with `--web`, the browser output's page draws the start place from its own pack in headless Chrome, and, with the server output's own executable serving over plain HTTP, its browser output joins and a browser output of the second build, from another origin, shows the words for another version on its loading screen (`a_packaged_server_lets_its_own_browser_in_and_refuses_another_builds` in `crates/server/tests/browser.rs`). The start place's id is 5, so the page finds it through `placewright://places/start/view`.

## Which id each place has

A teleport names a place by its id, and a place file does not hold its own. The ids are worked out from the scripts of the place files alone (`place_ids/`): nothing is run, and Roblox is never asked, since a game may never have been published. The developer is shown each id with how sure it is and why, in `check` and in the [wizard](wizard.md), and can give another; what the project file says is what is used.

**A game of one place needs no ids:** every teleport goes to that place, whatever id it names. `check` lists the ids its scripts name, and nothing is asked.

**What is read.** The reading of the scripts and the following of values are those [assets are found with](#ids-joined-to-a-prefix).

| In a script | Says |
|---|---|
| The first argument of `Teleport`, `TeleportAsync`, `TeleportToPlaceInstance`, `TeleportToPrivateServer`, `TeleportToSpawnByName`, `TeleportPartyAsync`, `ReserveServer` or `ReserveServerAsync` of `TeleportService`, called straight or through `pcall`, `xpcall` or `task.spawn` | The place goes to that id, so it is another place's |
| `game.PlaceId == id`, or `~=` | The place may be that id |
| `Names[game.PlaceId]`, `table.find(ids, game.PlaceId)` | The ids of the game's places |
| A number of 7 digits or more under a name with the word `place`, as `DUNGEON_PLACE_ID`, or in a table, attribute or value object named so | A place's id, unless its own name says another thing's |

The names beside an id are the variable, field, key, module or object it is kept in, and a text beside it, as in `{ Name = "Lobby", Id = 123 }` and `[123] = "Lobby"`. The nearest that says anything is taken. A number whose own name says it is another thing's id is no place's, even in a table called `PLACES`: `experienceId`, `universeId` and `gameId`, which are the whole game's, and the id of a badge, pass, product, group, user, player, owner or creator. A name that has the word `place` too is a place's, and an id a teleport is given or `game.PlaceId` is compared with, not as one of a table's, is a place's whatever it is called. A teleport to `game.PlaceId` is to the place itself and says nothing.

**Which place has which id** is decided by these, the strongest first. Each place matched leaves fewer ids and places, so they are gone through again after every match, and no two places get one id.

| Clue | How sure |
|---|---|
| A script only that place has compares `game.PlaceId` with one id | Sure |
| The same with several ids, one of which it does not teleport to | Likely |
| With two places, the id the other teleports to | Likely; a guess when the other names several, or the id's name is more like the other's file |
| The name beside the id has the words of the place's file name, or one has all of the other's | Likely |
| The two share a word; the place holds something of that very name; or the id is called `lobby`, `hub`, `main`, `menu`, `start` or `spawn` and players start in the place | A guess |
| It is what is left, a place not being an id it teleports to: of a table every place has with one id for each place | Likely |
| The same with no such table; or nothing teleports to it, and the start place is left | A guess |
| No script names the place and every teleport was read | Any number does, and one is offered |

A script that several places have, of the same name and source, says nothing of any one of them. Words every file name shares (`Sky Quest Lobby`, `Sky Quest Arena`), and plain ones (`place`, `id`, `game`, `world`, `config`), are left out, and numbers that differ (`Dungeon1`, `Dungeon2`) make names unlike. A file with only plain words, as `game`, is known by them, and only an id whose own name has the same ones beside `place` and `id` is called as it is: `gamePlaceId` or `GAME_PLACE_ID`, not `GameConfig`. A place that fits several ids is given none, and the ids are named.

**What `check` says:** for each place, the project's id, the scripts' id, how sure and why; then the ids no place has, with where they are named; where scripts disagree; and the teleports whose id is made as the game runs, with the line and why, as `cannot be told`. A place with no id, one the scripts say has another, and an id no place has are warnings. None of them fails the check.

**Proposed:** the names of the levels and which clue gives which; the 7 digits; which names say an id is not a place's; when plain words count; the start place's names; a number offered to a place no script names; and warnings that do not fail.

## Not built yet

- **Places by id for joining:** clients ask for place 0 of game 0, so a game is served at place 0; the start place's own id names it within the packs.
- **The Linux runtimes' file mode in a folder** copied from Windows, which the zip carries.
- **The server executable reading more of its pack:** the rig and clips; player limits beyond the start place's.
- **Ids the scan could tell and does not:** those in a text that is split or decoded (`string.split`, `JSONDecode`), sent through a `BindableEvent`, put in a value by a script (`value.Value = 5`), or given through a framework that finds modules by name.
- **Assets the developer may fetch but does not own**, as free ones: the list does not tell them from their own.
- **Slice 8**, the clean machine run.
- **A signed runtime:** the resource section is rebuilt for the game's name, version and icon, and the signature no longer holds, so each game exe must be signed again; `sign` runs only on the attached exe.
