# The packager

The packager turns a project file and its places into a game's [packs](packs.md). It is the library crate `placewright-packager`; the `placewright-cli` command is a thin face on it, and the [M9 wizard](wizard.md) calls the same functions. It is [M8](roadmap.md#m8-packager-m)'s.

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
14. [What a store asks for](#what-a-store-asks-for)
15. [Not built yet](#not-built-yet)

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

[[places]]             # one for each place
id = 1                 # the id teleports name it by; each its own, 1 to 9007199254740991.
                       # A game of one place may leave it out, and it is then 1
file = "My Game.rbxl"  # .rbxl or .rbxlx, or a Rojo project: its .project.json or its folder
# world = "World.rbxl"  # for a Rojo project: the place file it is laid over
start = true           # players start here; needed when there are several places
max-players = 50       # players one server of it takes, 1 to 700; default 50

[outputs]              # what to build; the defaults are these
standalone = true      # the single-player game
standalone-windows = true  # make it for Windows; default true
standalone-linux = true    # make it for Linux; default true
standalone-android = false # make it for Android; needs [android]
client = false         # the client for a hosted game
client-windows = true  # make it for Windows, and for Linux; default true
client-linux = true
client-android = false # and for Android; needs [android]
server = false         # the server executables and the server pack
server-windows = true  # with the server program for Windows, and for Linux; default true
server-linux = true
browser = false        # the browser client's files; needs server
attach = false         # attach the pack into the single-player Windows exe instead of beside it
sign = ["signtool", "sign", "/a", "{file}"]   # run on the attached exe; no default
coordinator = "https://play.example.com:50000" # where clients join; the client output needs it
hosting = "run"        # the server on one machine; "agents" for many. Default run
coordinator-for-hosts = "https://10.0.0.2:50000"  # where host machines join, if not coordinator
locked-down = false    # true: the client and the hosts join only a server that holds the game key
admin-panel = true     # the server has its admin panel, once a password is set; default true
admin-port = 50443     # the port it listens on, 1 to 65535, not the one players join at; default 50443
compression = "minimal" # how small the game is made: "none", "minimal", "medium" or "high". Default minimal
# image-compression, sound-compression and mesh-compression set one kind apart, with the same values

[android]              # what Android and Google Play know the game by
standalone-app-id = "com.studio.mygame"     # the single-player game's app id; no default
client-app-id = "com.studio.mygame.online"  # the client's, which must be another; no default
build-number = 1       # goes up with each release, 1 to 2100000000; default 1
key = "android-key"    # the folder the signing key is kept in; default android-key
key-sha256 = "AB:CD:..." # which key that is, its SHA-256; no default, and the wizard fills it in

[store-page]           # the game's page in Google Play; no defaults but the title
title = "My Game"      # 30 characters; default the game's name; also under the app's icon
client-title = "My Game Online" # the client's beside a single-player app; default the title and "Online"
short = "..."          # 80 characters
description = "..."    # 4000 characters
developer = "My Studio"          # who makes the game, for its privacy policy
contact = "help@example.com"     # where players write to
website = "https://example.com"
privacy-policy = "https://example.com/privacy-policy" # where everybody can read the policy
sends = "..."          # what the scripts send to other services, for the policy

[[player-data]]        # saved data about one player that no script names in a way that can be read; no default
store = "Coins"        # the data store; one of the three has {UserId} in it, the player's number
scope = "global"       # default global
key = "player-{UserId}" # left out: every key of the store in the scope

[assets]
folder = "assets"      # the files of the game's own assets, each named for its id or by its path; default assets
ffmpeg = "C:/ffmpeg/bin/ffmpeg.exe"  # what converts videos; default the one on the PATH
extra-ids = [123456, 123457]  # assets to add that no place names in a way that can be read; no default
skipped-ids = [1234567]       # possible assets that are none; no default
fallback-fonts = ["fonts/NotoSansJP.ttf"]  # drawn for characters a text's own font lacks; no default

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
landscape = true       # hold a phone in landscape in fullscreen; default true
chat = true            # the chat system; false leaves all of it out
player-list = true     # the list of players; false leaves it out

[login]                # how players may log in, one at least; the defaults are these
guest = true           # Guest Key: the player gives nothing
steam = false          # Steam Login
google = false         # Google Login; needs google-client
email = false          # Email/Password
google-client = "1-a.apps.googleusercontent.com"      # Google's id for the exes; no default
google-client-secret = "..."                          # the secret with it; no default
google-web-client = "1-b.apps.googleusercontent.com"  # Google's id for the page and on Android; no default

[purchases]            # for a game that sells something; the defaults are these
provider = "paypal"    # who takes the players' money; several are a list, as providers = ["paypal"]
currency = "USD"       # what players pay in
robux = 0.01           # what one Robux is worth in it: 300 Robux is $3.00
experience = 1234567   # the game's id on Roblox, to look what it sells up by; no default
skipped-products = [123456]  # ids the places name that are not to be listed; no default
skipped-passes = [123457]
standalone = true      # whether the single-player game sells anything; default true

skipped-subscriptions = ["EXP-33333333"]
premium = "EXP-11111111"     # the subscription that counts as Roblox Premium; no default

[purchases.paypal]     # what the provider needs, in a table of its name
mode = "live"          # or "sandbox", to try things with no money; default live
client-id = "AbCd1234" # of your app at developer.paypal.com; its secret is never in this file

[purchases.relay]      # what the single-player game sells through; the wizard writes it
host = "cloudflare"    # or "deno"
name = "my-game-ab12cd"                           # what it is called there
address = "https://my-game-ab12cd.me.workers.dev" # where the game finds it
key = "..."            # the public half of the key its receipts are signed with
version = "..."        # what was deployed last

[purchases.relay.cloudflare] # what the host was told, but for its token
account = "0123456789abcdef0123456789abcdef"

[[purchases.products]] # one for each developer product
id = 3754210372
name = "100 coins"
description = "A pouch."
robux = 300            # its price; without one it is not for sale
icon = 123464          # the asset id of its icon
fetched = true         # it is as Roblox gave it, and may be fetched again

[[purchases.passes]]   # one for each game pass, the same
id = 2134157908

[[purchases.subscriptions]] # one for each subscription, the same but for its id and price
id = "EXP-11111111"
name = "The club"
price = "4.99"         # each month in the currency above, or robux in place of it
```

`places.id` is a real place id, up to 2^53 - 1, the largest whole number a script holds exactly. With several places every one needs its own, and the error for one without says to run `check` or open the wizard, which [work the ids out](#which-id-each-place-has). **Proposed:** a game of one place may still say `id = 0`.

`places.file` is a place file or a [project folder](design/project-folders.md), whose path may be that of its `.project.json`, or of the folder where that is called `default.project.json`. A folder with none is an error at its line. What a place is called, for its save folder, its card in the wizard and the [guess of the start place](#which-id-each-place-has), is its file's name, or for a default project its folder's.

`places.world` is a place file that a project folder is [laid over](design/project-folders.md#a-world-in-a-place-file), for a project that holds only code. It is an error at its line where `file` is a place file, where it is not there, and where it is itself a project.

The single-player output's key is `standalone` because names that say single player are kept to startup by the [tier check guard](design/tier-guard.md). `standalone-windows` and `standalone-linux` say which platforms it is made for, as `client-windows`, `client-linux`, `server-windows` and `server-linux` say of the client and of the server's programs; `standalone-android` and `client-android`, off unless the file says so, add Android. An output that is asked for needs one of its platforms. **Proposed:** the eight fields and their names.

`[android]` is what the outputs for [Android](android.md) are made with. `standalone-app-id` and `client-app-id` are what Android and Google Play know each app by. They can never change once published. A phone has one app of an id, and the single-player game and the client may both be installed or published, so each has its own; the same one for both is an error where both are made. An id is needed only for an output that is made, and is checked whenever it is given: two parts or more with dots between, each starting with a letter, of `a` to `z`, digits and `_`, and not under `com.example`, which Google Play refuses. `build-number` is one for both apps, and Google Play takes each number once; `game.version`, which players are shown, is beside it and not in its place. `key` is the folder of [the signing key](#the-outputs), and `key-sha256` the fingerprint of the one the game is signed with: once it is there, `check` and a build stop if the folder has another key or none, rather than make one that can update no copy players have. **Proposed:** the table, its fields, their names and defaults, two ids, and one build number.

`sign` is a command, as a list of words or as text split at spaces; `{file}` stands for the exe's whole path, which is added as the last word if no word holds it. It runs in the project file's folder, only when `attach` is true; one that fails, or cannot be started, stops the build with its output. `coordinator` is `https://` or, for this machine, `http://`, with a host and a port; it is written into the client's join file, and the server's config is made to match it.

`hosting` is how the server output is laid out over machines, named for the server commands it is run with: `run`, `placewright-server run` on one machine, or `agents`, `placewright-server coordinator` on one machine and `agent` on each host machine; see [the outputs](#the-outputs). `agents` needs `coordinator`, which its hosts join too unless `coordinator-for-hosts` names another address they reach the coordinator by, as on a network of their own; it is checked as `coordinator` is. The value names the commands rather than one machine or many because the [tier check guard](design/tier-guard.md) keeps those words to startup. **Proposed:** the two fields, their names and values, and `run` as the default.

`locked-down`, off by default, has the client [trust the game key alone](design/http-api.md#whom-a-client-trusts): a public certificate for the coordinator's domain name does not do instead, so a proxy such as Cloudflare in front of the server does not work for players with the client. It goes in the client's `join.toml` and each host's `server.toml`. `check` warns where it does nothing: with neither the client nor host machines, at an `http://` address, and for players in a browser, which cannot check the game key. **Proposed:** its place in `[outputs]`, and those warnings.

`admin-panel` and `admin-port` are the server's [admin panel](design/admin-panel.md#turning-it-on): whether it has one, and its port on the server's own machine. They go in the `server.toml` of the machine players join at as `admin-panel` and `admin-listen`, where the host may change them with no new build. A port that is not from 1 to 65535 is an error, and so, where there is a server with the panel on, is the port players join at: that of `coordinator`, or 50000. Without `admin-port` it is 50443, or 50444 where players join at 50443, so no file without the field is refused. **Proposed:** the two fields and their names.

`compression` is how small a build makes the game's [images, sounds and meshes](#images-meshes-and-sounds), at what loss: `none`, `minimal`, `medium` or `high`. `image-compression`, `sound-compression` and `mesh-compression` each set one kind, over `compression`. Any other value is an error naming the four. The packager writes the one field where the three kinds are at one level, and the three where they are not. **Proposed:** the fields, their names and values, and `minimal` as the default.

`icon` is a square PNG of at least 16 pixels a side, as 256 by 256; a larger one is scaled down to 256, each pixel the alpha-weighted average of those it covers, but for Android, which is given it whole and shows it at up to 512. `translations` is the file the site's localisation page exports, put in every place as a [table](design/localization.md#a-games-translations). `version` is one to four whole numbers from 0 to 65535 separated by dots; the exes' version information carries it. `player-saves` is where the single-player game and the client keep a player's saves: a folder in that player's own application data, as `"My Studio/My Game"`, or, starting `./`, one beside the game's exe, as `"./saves"`, for a game that keeps everything in its own folder; its parts are separated by `/`, and none may be empty, `.` or `..`, or hold `\ : * ? " < > |`. Without it they go in the player's application data in a folder named for the game. It is carried to the player by the pack index's [`saves` line](packs.md#the-index), and the player's `--save` still overrides it. `saves` is the server output's `save` folder. **Proposed:** the four fields, the icon's rules, the default version 1.0, and two fields for saves: `player-saves` for the player's side and `saves` for the server's, so a file written before `player-saves` keeps its meaning.

`assets.folder` is where [the game's own assets](#the-games-own-assets) are. `assets.ffmpeg` is the developer's `ffmpeg`, from the project file's folder, which [converts videos](design/video.md#converting). `extra-ids` and `skipped-ids` are [the developer's own word](#ids-added-by-hand) on which ids are assets; what is in either that [cannot be an id](#which-numbers-can-be-ids) is an error naming it. **Proposed:** the two fields and their names.

`fallback-fonts` is a list of TrueType or OpenType files, from the project file's folder, [for the characters a text's own font lacks](design/text.md#a-games-own-fallback-fonts), the first that has one before the others. Without it the player's system draws them. A file that is not there or is no font is an error naming it. **Proposed.**

`options` is how the window of the single-player game, the Windows client and the browser client is: whether the [core menu](design/core-menu.md) is hidden, and whether the game starts fullscreen, which in a browser is [at the first press](design/core-menu.md#in-a-browser). `landscape` holds a phone in landscape while the game fills its screen, unless the game sets [`ScreenOrientation`](design/core-menu.md#in-a-browser). `chat` and `player-list` say whether the game has the engine's [chat](design/chat.md#a-game-without-a-chat) and [list of players](design/client-scripts.md#the-list-of-players): without one there is nothing of it, its button in the top bar included, and no script brings it back. The pack index carries it in its [`options` line](packs.md#the-index). `chat` is written in the server's `server.toml` too, where the host may change it with no new build.

`login` is the [ways to log in](design/login-screen.md) the game has. A file with none is refused, as is Google Login with no `google-client`, or as the only way of a game with a browser client or an output for Android and no `google-web-client`. All of it is written in the server's `server.toml`, where [the host may change it](design/login-screen.md#the-ways) with no new build, and in the single-player game's pack. The secret is never in a client's, the page's or the server's pack; [what each is and where to get it](design/login-screen.md#what-a-developer-sets-up). **Proposed:** the names of the fields.

`avatar` is for [a player's own look](design/appearance.md#a-players-own-look). What its lists name are assets like any other, so they are listed, downloaded and packed. `everyone` is one of [the game's outfits](#what-is-known-of-an-asset); a build whose outfit is not there fails and names the file. **Proposed:** the fields and their names, and that players choose unless `choose` is false.

`purchases` is [what the game sells and how players pay](design/purchases.md). A game has one `provider`, or several in the list `providers`, each [for the platforms it serves](design/purchases.md#who-a-player-pays-through) and with its own table, `[purchases.<name>]`. A file has one of the two fields and is written back with the one it has; it gets the list when it has several. The providers are `paypal` and [`google-play`](design/google-play.md); one that is [still to come](design/purchases.md#a-provider) is an error that says so. A provider that needs no relay has what it needs for the single-player game written into that game's pack. The fields of a provider's own table are those the provider declares. `check` lists what the places sell and what is missing for it, an output whose players none of the providers serves among it; a provider that serves no output made is asked for nothing, and is left out of `payments.toml` when it is not told everything; a build of a game that sells says the same in its report, and never fails for it. A provider's secret in this file is an error: [the wizard remembers it](wizard.md#where-keys-are-kept), and `check` and `build` take it from the environment, as `PLACEWRIGHT_PAYPAL_SECRET`. The folder that runs game servers, `server` or `server/host`, has a `payments.toml` with each provider's settings and secret, which `server.toml`'s `payments` names, or a line to fill in where the secret was not given; no other output has either. `purchases.relay` is the [relay](design/purchase-relay.md) of the single-player game, whose pack holds its address and public key: a host's token in this file is an error too, and nothing but the wizard deploys a relay. A [subscription](design/subscriptions.md) has `price` or `robux` and never both, and `premium` is one of those listed. `check` says where nobody can subscribe yet, and when the scripts offer Premium and nothing stands for it. With `purchases.standalone` false the single-player game sells nothing: its pack holds no relay, and nothing asks for one. `build` still builds a game whose relay is missing or out of date, and says so last on its error output, after the report, with all else that keeps something from being bought. **Proposed:** the names of the fields but for what they hold, `providers` and `standalone` among them, which is named as the output is.

A field the packager does not know is not an error: it is noted with its line, kept as written, and the note asks for its spelling to be checked.

**Reading and writing.** The file is read with [`toml_edit`](https://crates.io/crates/toml_edit) 0.25 (MIT or Apache-2.0), once with the position of every key and value, for the errors, and once as a document that can be changed. `Project::to_toml` writes the project back into that document: comments, layout, order and every field it does not know are kept; a known field the file gives keeps its place and comment with its new value; a default the file did not give is not added. A file read and written back unchanged is the same text. `toml_edit` was chosen over `toml` with `serde` because `serde` drops what it does not know, which the wizard must keep.

**Errors** name the file, the line where one is to blame, what is wrong and what to do: `placewright.toml:5: places.id must be a whole number from 1 to 9007199254740991, written without quotes, as id = 1`. A file that is not TOML gives the parser's words and its line; an empty one, or one with no `[game]`, shows a smallest project file. A place file that is not there is named with where it was looked for.

## The library

| Function | Does |
|---|---|
| `project::read(path)`, `project::parse(path, text)` | Reads and checks a project file into a `Project`; `read` also checks each place file is there |
| `project::read_unfinished(path)` | `read`, but places of several may have no id yet and get `NO_ID`, 0: for `check` and the wizard, which tell the ids. An output for Android may have no app id, and Google Login no client id |
| `project::parse_unfinished_among(path, text, providers)` | `parse` of a project still being filled in, with the same two let through, for the wizard to save. A build takes neither |
| `place_ids::of_project(project, reports, settled)` | [The id of each place](#which-id-each-place-has) as the scripts tell it, with how sure it is and why, the ids no place was given and where the scripts disagree; `settled` holds ids not to doubt |
| `place_ids::stated_otherwise(project, entry, report)` | The line that says a Rojo project's `placeId` is not its place's id |
| `place_ids::report(project, reports)`, `untold(project, reports)`, `check_id(text)` | The lines `check` prints of the ids; the teleports whose place cannot be told; and the place id a text gives |
| `purchases::of_project(reports)`, `list(purchases, found)`, `missing(project, found)` | [What the places sell](design/purchases.md#what-is-sold), with where each id is used and the uses whose id cannot be told; that put on the project's list; and what the project's outputs need before anything can be bought |
| `Project::to_toml()` | The project as a project file; see above |
| `Project::new(path, name)` | A project with no file behind it yet, for the [wizard](wizard.md) |
| `project::check_name(name)` | Whether a game's name can name the files built |
| `inspect(place)` | Opens a place file or a project folder, with [`placewright_project::open`](design/project-folders.md#opening-a-place), and gives a `PlaceReport`: its services and what is directly under each, its scripts, every asset reference with where it is used and [what stands for it](#defaults-from-roblox), the properties a pack cannot carry, what the loader left out, and the [warnings](design/project-folders.md#the-interface) of a project folder |
| `assets::of_project(project, reports, seen)` | Every asset the places name and every file in the assets folder, each once, with its kinds, its uses and where it stands; and the files no asset can be |
| `naming::rename(project, from, to)`, `naming::in_tree`, `naming::in_sources` | [Gives a file another path](design/project-assets.md#renaming) in all that names it, and turns paths into other references, as into [the ids they have on Roblox](design/asset-uploads.md) |
| `ids::check(text, sure)`, `ids::read_list(text)` | The id a text gives, or why it gives none; and every id in what is typed or pasted by hand |
| `assets::made(project, reports)`, `assets::refused(project, reports)` | The lines that make ids that cannot be told, and the numbers not taken for ids, each with why |
| `assets::attach(folder, id, file)`, `assets::store(folder, id, bytes, extension)` | Puts a file in the assets folder as an asset's, named for its id and its type |
| `assets::attach_named(folder, reference, file)` | The same for a reference that names no id |
| `build(project, build_id, progress)` | Bakes the packs, calling `progress` with step, steps and what before each step; gives `Built`: both sides' pack, the client's, the server's, and each place's report |
| `outputs::write(project, built, runtimes, out)` | Makes every [output](#the-outputs) the project asks for under `out` from the packs and the [runtimes](#the-runtimes); gives `Written`, what it made and what it skipped, each with why |
| `outputs::report(built, written)` | What a build made, in the lines `placewright-cli build` prints |
| `outputs::Runtimes::check(build)` | Fails if the runtimes folder's `build` file names another build than the packager's |
| `project::read_unfinished_among(path, providers)` | `read_unfinished`, with the providers a project may name given: for the tests of one that is not offered yet |
| `Project::check_android_key()`, `project::fingerprints_in(folder)` | The signing key's fingerprints, or why it is not the one `key-sha256` says; and those of the key in any folder |
| `project::check_android(android, outputs)`, `Project::android_fingerprints()` | The file's rules for `[android]`, with the table and the field to blame; and what the signing key is known by at Google, `None` while it is not made |
| `Project::google_login_on_android()` | What the developer is [still to make in Google Cloud](design/login-screen.md#what-a-developer-sets-up) for Google Login on Android, in sentences |
| `outputs::Runtimes::beside(program)`, `present()` | The runtimes folder a release lays out beside a program, and which runtimes it holds |
| `project::check_outputs(outputs)`, `project::check_coordinator(address)`, `project::check_coordinator_for_hosts(address)` | The file's rules for which outputs go together and for the addresses, for the wizard to check before it writes |
| `icon::read(path)`, `icon::set_exe_icon(exe, png)`, `icon::exe_icon(exe)` | The game's icon as the packs hold it, put on a Windows exe, and read back |
| `version::set_exe_version(exe, name, version)`, `version::exe_version(exe)` | A Windows exe's version information naming the game, and read back |
| `project::check_player_saves(text)`, `project::player_saves_text(saves)`, `project::parse_version(text)`, `project::check_version(text)` | The file's rules for `player-saves` and `version`, for the wizard to check before it writes |
| `build::check(index)` | What is wrong with a pack: `Index::misplaced`, and any asset not under `placewright://`. Empty for every pack `build` makes |

## The commands

```text
placewright-cli check <placewright.toml | place>
placewright-cli build <placewright.toml> [--out <folder>] [--runtimes <folder>] [--free-number [--key <file>]]
placewright-cli upload <placewright.toml> [--key <file>] [--out <folder>] [--runtimes <folder>]
                       [--notes <text>] [--public [--part <percent>]] [--anew]
placewright-cli store-page <placewright.toml> [--runtimes <folder>]
                       [--send [--key <file>] [--replace] [--anew]]
placewright-cli cancel-subscriptions <placewright.toml> [--yes]
placewright-cli build-id
```

`check` prints what the project file says (the game, where its key is and whether it is made, each place, the outputs; with a client or server, where players join, the hosting with the address its hosts join, and the server's save folder; for an output for Android its app id, the build number, and the signing key's folder with its fingerprints once it is made, and what Google Cloud needs for Google Login; the compression, the icon, the translations, the version, where players' saves go, the asset ids added by hand and left out, and a note for each field not acted on) and then each place's report; given a place alone, it prints that place's report. Of a place that is a project folder, the report ends with a warning for each thing that may be wrong in its files, and `check` warns where a `placeId` there differs from the place's id, unless the place was given none. A build's report has the first of these too, and a script that does not compile is named with its file. The Baseplate's report lists its 84 instances in 55 services, the instances under each, no scripts, its eight references with the seven defaults mapped and the font set aside, and `unresolved: none`. It then says [which id each place has](#which-id-each-place-has), beside the project's own. After the places it lists [the project's assets](#the-games-own-assets), each once: its id, its kind, where it stands and every use. `build` prints each step to standard error, then a line `made <path>: <what>, build <id>` for each output and `skipped <output>: <why>` for each it could not make; `--out` defaults to `build` beside the project file, and `--runtimes` to `runtimes` beside the `placewright-cli` program. Both fail with the packager's words and exit 1. `build-id` prints the build id the runtimes must match.

`cancel-subscriptions` [cancels every subscription](design/subscriptions.md#in-a-game-played-alone) of the single-player game, before it is closed.

### Uploading to Google Play

`upload` sends the bundles that a build left in the output folder [to Google Play](design/google-play.md#uploading-the-game), each to its own app, and releases them to the internal testers. For builds that no person is at. **Proposed.**

- **The key** is that of [the wizard's account](wizard.md#two-keys-to-google-play), by `--key` or in `PLACEWRIGHT_GOOGLE_PLAY_UPLOAD_KEY`, which holds the file's text or its path. It is in no message, and no build has it.
- **To the public** only with `--public`, for a game that is public already; `--part 10` gives it to 10 in 100 players.
- **`--anew`** sends it while Google looks at an earlier change, which then begins again.
- **What is being done** goes to standard error and what was released to standard output. An app that is refused is said with what to do, does not keep the other back, and makes the command exit 1. One that is stopped leaves an edit that is not committed, which changes nothing and runs out by itself.
- **`build --free-number`** asks Google for a build number that is free and builds with that, if the project's is used. The project file stays as it is. Without an answer nothing is built.

### The store page

`store-page` makes [what a store asks for](#what-a-store-asks-for) and the project does not have, and says what is still missing. A policy that the developer changed is left as it is. With `--send` it puts the page [in Google Play](design/google-play.md#the-games-page), in each app of the project, by the key that `upload` has; `--replace` lets it take the place of what was put there by hand, and `--anew` is as for `upload`. **Proposed.**

## Baking

For each place, in the project's order:

1. **Scripts to bytecode.** Each `Script`, `LocalScript` and `ModuleScript`'s source is compiled with `placewright_script::compile`, `mlua`'s Luau compiler at its defaults (the same options a script compiled at run time gets), and its `Source` is set to the bytecode as bytes. A script that does not compile stops the build, named by its full name with Luau's words. The runtime runs a `Source` held as bytes as bytecode and one held as text as source; tracebacks keep the script's name and lines.
2. **The baked place:** the whole tree as its game server holds it, written by `placewright_replication::snapshot::write_whole` in the same frames as a [place view](packs.md#kinds-and-sides), but with every service, instance and property, server scripts and `ServerStorage` among them. `placewright_assets::content::read_place` reads it into a new tree as `placewright_place::load` reads a file. It is under `placewright://places/<id>`, kind `place`. The replication frames were chosen over the place file formats because `rbx_binary` reads a `Source` that is not UTF-8 as lossy text, which would break bytecode, and because the client already reads these frames.
3. **The place view**, from the baked tree, so its client scripts are bytecode too: `placewright://places/<id>/view`, kind `place-view`.

Then `placewright://places/start` and `placewright://places/start/view` are made to stand for the start place's two by `alias`, so a runtime reads the start place without knowing its id, the index's `game` line is set to the game's name, and, with `player-saves`, its `saves` line to where the player's side keeps saves.

A value the engine keeps undecoded crosses only if `placewright_classdata::wire` has a form for it; `AssetContentMap` (the Baseplate's `Terrain.VoxelGridAssetContentMap`) was added for the baked place. Any property that still cannot is listed in the report as not carried.

**Bytecode and the build.** Luau bytecode starts with its version byte, and a Luau reads only the versions it knows (3 to 14 in the Luau the engine builds). Luau does not check bytecode for safety, so it may only come from a pack the engine trusts: every pack carries the build id and the loader refuses another build's, and the packager and the runtimes of one release are built from the same source, so a pack's bytecode is always the runtime's own. A release's build id must therefore change whenever the Luau it builds changes. A client runs the bytecode a server sends it in a client script's `Source`, as Roblox's clients do; it joins only servers of its own game and build.

**Checks.** A test bakes a place with a server script, a module, a client script and a falling part, and the Baseplate (`PLACEWRIGHT_BASEPLATE`, or the one in `fixtures/places/`), reads the baked place back through the loader from the server pack, and finds the same tree as the file loaded, every script bytecode; it then runs both for 90 steps with a player joining, as `placewright-cli run` does, and finds the same output and the same tree.

### Images, meshes and sounds

**Proposed.** `placewright_packager::bake` makes each image and mesh of the pack, the engine's own among them, into its [ready forms](packs.md#ready-forms), and writes its sounds again smaller, on every thread of the machine:

- **Which uses.** The places and models are walked for what each image is drawn as, how closely parts collide as each mesh, which meshes are wanted as their files, and where each sound is heard from (`bake::Wants`), by the same rules the scene and the physics go by. An image a script names, or that nothing does, is made ready to be shown whole and over a mesh. Every mesh gets its box and its one hull, and the cuts of the fidelities parts have.
- **Which images.** One of at least 128 by 128 pixels, its sides multiples of four, whose colours in blocks come within 38 dB (peak signal to noise, colour weighed by alpha) of its own. Any other is left as its file. A map over a mesh is kept no larger than the renderer holds one.
- **How small**, by `outputs.compression` or the field of each kind. The sizes are those in the single-player pack of a large game of 2,300 images, 1,500 meshes and 84 sounds:

  | Value | Images | | Sounds | | Meshes ready to draw | | The pack | The build |
  |---|---|---|---|---|---|---|---|---|
  | `none` | Each at its own size, colour in BC7 | 865 MB | As their files are | 54 MB | Corners as the device takes them, 40 bytes each | 136 MB | 1,116 MB | 131 s |
  | `minimal` | Colour with nothing clear in it goes in BC1, half the bytes, where BC1 too comes within 38 dB of the largest copy; all else as `none` | 706 MB | A WAV file, which a FLAC file is by then, becomes Ogg Vorbis at about 192 kbps for two channels; MP3 and Ogg are left | 54 MB | A place in 16 bits an axis, a normal and a tangent in 3 bytes each | 73 MB | 894 MB | 110 s |
  | `medium` | Colour with nothing clear in it always goes in BC1, in an image that is packed at all | 642 MB | A file of over 112 kbps becomes Ogg Vorbis at about 96 | 33 MB | A place in 14 bits, a normal and a tangent in 2 bytes each | 60 MB | 797 MB | 97 s |
  | `high` | As `medium`, and an image of over 256 pixels a side is held at half its width and height where a device takes the half in blocks, and an image is packed however far from it the blocks come | 174 MB | A file of over 72 kbps becomes Ogg Vorbis at about 64, at no more than 32,000 samples a second, and with one channel where every use of it the places hold is a `Sound` under a part or an attachment | 22 MB | A place in 12 bits | 57 MB | 317 MB | 97 s |

  The times are whole builds on 16 threads with nothing kept. The images' sizes count the files of those not packed. A texture says the image's own size, so what lays an image out or cuts it by pixels is told the same whatever the compression. The file of an image in blocks, and of a mesh ready to draw, is in no native pack; see [ready forms](packs.md#ready-forms). With the image files beside the blocks the `none` pack would be 2,567 MB.
- **Sounds.** One channel is given six tenths of the bits of two. A sound is kept as its file where the new one is not at least a tenth smaller, where the engine does not read the new one back with as many samples and the same channels, or where it cannot be encoded. A sound made to be looped, which is one that is not quiet at its end and goes from there to its start in no greater a step than it takes near them, is encoded with its start after its end and the file is made to end before that, so that it still goes round smoothly. Where it comes out with a step there it is given the bits of the next level. A sound made smaller takes its file's place under the same id, in every pack. The encoder is `vorbis_rs`, which builds Xiph's libogg and libvorbis with the aoTuV changes from C; all are BSD-3-Clause, and the packager alone links them. The same sound gives the same file.
- **Meshes.** A mesh in fewer bits is written by `placewright_mesh::Kept`: each number of every corner together, a byte at a time, and each triangle's corners as steps from the one before, in two bytes where the corners can be counted in them. A place is so many parts of the box round the mesh; a normal is folded onto a square. Where in its images a corner lies is in 16 bits where they span no more than 4, and else as it was. Colours, triangles, levels of detail and hulls are never changed. The hulls a mesh collides as are made of its file whatever this is.
- **The encoder** is Intel's, `intel_tex_2`, at its basic settings; its slow ones gain 0.1 dB for four times the time. The pack crate reads the blocks back for the check.
- **For Android** each image is also made in [the blocks a phone reads](packs.md#the-blocks-of-a-phone), in a project with an output for Android, and those go in its apps' packs alone (`Built::android`). Where the table says BC7 it is ASTC of 4 by 4 pixels, and for BC1 ASTC of 8 by 8, where the sides are multiples of eight. The encoder is Arm's, `ctt-astcenc`, at its medium preset, built from C++ with the rest; EAC is our own (`placewright_pack::eac`). An image of 512 pixels a side takes 0.2 to 0.4 s, beside 0.16 for a computer's. The pack of the Baseplate is 17.6 MB with them and 15.0 with a computer's.
- **No more than 1 GB is worked on at once** (`room.rs`), so that a machine of many threads does not run out of memory. Each file is taken to need so many bytes for each of its pixels, from the size its head gives, or so many times its own length, as was measured, and waits until the others leave room for that; one larger than all of it is made alone. So 64 images of 1024 pixels a side are made at once, 16 of 2048 or 4 of 4096. What an earlier build kept does not wait. The first look at the assets folder keeps to the same.
- **What was made is kept** in `baked` in the outputs folder, each under a hash of the file, what was made of it and its kind's compression, so a build makes only what is new, and one with another compression for a kind makes everything of that kind again. What the project no longer comes to is removed. The folder may be deleted.

A quick build, `Effort::Quick`, which tests use, leaves this out.

**Checks.** Tests hold that a baked mesh and its hulls are those made as a game loads, that a texture's blocks read back are the image and its smaller copies, that each compression packs a flat image, a striped one, a clear one and noise as the table says and the pack reads each back to the image at its own size, that a sound is smaller at each level, as long, the same file each time and with one channel only where it is heard from a place alone, that work under way stays within its room and one larger than that is done alone, that a mesh in fewer bits is as near as its bits and has the same triangles, that a tree says where its sounds are heard and which meshes are wanted as files, that a picture drawn from blocks is the one drawn from pixels, and that a mesh collides the same with its hulls in the pack, with some of them, and with damaged ones.

## Defaults from Roblox

Every reference in a place's properties (text, `Content` and a font's family) that starts `rbxassetid://`, `rbxasset://`, `rbxgameasset://`, `rbxthumb://` or `rbxhttp://`, or is a `roblox.com/asset` URL, is resolved:

| Reference | Resolution |
|---|---|
| One of the seven defaults the Baseplate names (`placewright_assets::content::REPLACEMENTS`) | Mapped by an `alias` line to our original image |
| Another file Studio ships that we have an original for (`content::SHIPPED`): the older sky, its sun and moon, the default face, the death sound | Mapped to that original |
| Any other image or sound Studio ships that [the defaults library](#the-defaults-library) covers | Mapped to its original, which goes in the pack |
| A thumbnail of a person | Mapped to our figure |
| What the engine makes itself: the bars of a `ScrollingFrame`, a particle's detail | Not needed |
| Asset 0, as `rbxassetid://0`, which stands for no asset | Not needed |
| A font Studio ships, `rbxasset://fonts/...` | Mapped by family to one of [the engine's own fonts](design/text.md#the-families), which every client pack holds. A `.mesh` in that folder is no font: it is as anything else below |
| Anything else with an asset id | One of [the game's own assets](#the-games-own-assets): the project's file for it, or missing |
| Anything else | [A file named for the reference](#references-with-no-id), or missing |

An `rbxasset://` reference is matched in any case, with any extension or none, with its slashes either way, and with or without the `@2x` or `@3x` of a sharper copy.

A default our originals stand for is never fetched, `check` and `build` fetch nothing, and every asset in a pack is under `placewright://`, which `build::check` holds. For the Baseplate the report's unresolved list is empty, and a test checks that each of its seven defaults resolves in the client pack to our image.

### The defaults library

Our own originals for the files Roblox ships with its programs that games name: sounds, particles, pointers, arrows and other icons, controller buttons and keys, panels and plain shapes. `crates/packager/src/asset_refs/defaults.rs` is the whole table, a row for each original with every default it stands for, and so the list of what is covered. Some rows are assets every pack has, as the character's sounds and the smoke.

- **In a pack only when named.** An original of the library goes in under `placewright://defaults/<group>/<name>`, with an alias for each way the game writes the reference, when a place, a script or a model of the game names a default it stands for. A game that names none has none of it.
- **The developer's own file goes first,** as for [every reference with no id](#references-with-no-id).
- **The list of assets** says `our own placewright://defaults/icons/arrow-up stands for it`.
- **Adding one:** its file in `assets/defaults/<group>`, made as [the asset brief](asset-brief.md#the-defaults-library) says, and a row in the table. A test holds that every row has a file that can be read, every file a row, and no default two rows.
- **Where the files are kept** is known to one function, `defaults::bytes`, which gives an original's file by its content id. They are compiled into the packager.

An image stands in at its own size. What a game draws whole, stretched to its label, comes out right; a panel cut into nine or a part cut out by `ImageRectOffset` is placed by the pixels of the file it was written for. So the panels are all 32 pixels a side with corners of 8, and no sheet of several pictures (`TouchControlsSheet`, `DPadSheet`, `ClassImages`) is covered. Nor is anything that is Roblox's own mark, or the studs and other surfaces, which the engine draws on parts itself.

**Proposed:** the folder, the look and sound of the stand-ins, and which defaults are covered.

## The game's own assets

**Finding them.** The packager looks in every place's properties, as [above](#defaults-from-roblox), in those that hold ids by their numbers (a `HumanoidDescription`, its parts and emotes, a `CharacterMesh`), in every attribute that holds a reference, and in every script's source, disabled ones and modules too. It looks in each model file of the assets folder the same way, and in each font family's faces. The source is read into a tree of expressions with each name tied to its own variable (`luau.rs`), so a comment is not searched and two variables of one name are never mixed up. Nothing is run. Luau's own parser is not used: `mlua` gives compiled bytecode and not the tree.

| In a script | Taken as |
|---|---|
| A string holding a reference with an id, in any of the forms above | An asset; its kind is told from the property it comes to |
| A string holding an `rbxasset://` reference, with slashes or, as older scripts have it, a backslash: `"rbxasset://sounds\\hit.wav"`. One with spaces in it is taken whole when it is all the string and names a default we have an original for | A default |
| A reference joined to its id, as `"rbxassetid://" .. id` | [What the id can be](#ids-joined-to-a-prefix), where that is told; else the line, with why not |
| A number, straight or [followed](#ids-joined-to-a-prefix) from a variable, given to `LoadAsset`, `LoadAssetAsync`, `require`, `Content.fromAssetId`, `Font.fromId`, `AddEmote`, `SetEmotes` or `GetKeyframeSequenceById`, or set to a property that takes an asset | A **possible** asset, marked so |
| A number in an attribute or an `IntValue`, `NumberValue` or `StringValue` whose name ends in `Id` and says it is an asset, as `SoundId` | A possible asset |
| Where a join in a script could not be followed at all: a number that script, or a module it requires, keeps under a name that says it is an asset (`Sounds`, `IconIds`, `Ids`), and an object's under any name ending in `Id` | A possible asset |
| Any other number of 14 or 15 digits, or a text of so many alone, as long as [the ids given now](#which-numbers-can-be-ids) | A possible asset, `by its length alone`. **Proposed** |
| Any other number | Nothing |

A name that says something else, as `UserId`, `GamePassId` or `Prices`, is never taken by its name. One taken by its length alone is passed over when it is a place's id by its use (a teleport, a comparison with `game.PlaceId`), or when a name on the way to it has a word for something else with a long id (user, pass, product, badge, place, universe, experience, seed) and none for an asset: `PlaceIds` is left, `PlaceIcons` taken. So an id whose way to its call is longer than is followed is downloaded all the same, or reported as missing, and `assets.skipped-ids` leaves out one that is no asset. **Proposed:** this rule and its words.

The list has each asset once, however its uses write it, with its kinds, every use (`Workspace.Floor.Decal.TextureContent`, ``script Workspace.Main:2 (from table `Ids`, joined at line 9)``) and where it stands. A use's line is where the id is written; the join's is in the brackets, with its script when that is another.

### Ids joined to a prefix

A join is a text that ends in `rbxassetid://`, or in `id=` of a `roblox.com/asset` URL, with something put after it: by `..` or `..=`, in an interpolated string, by `string.format` or `:format`, or by `table.concat` of a table written there. The prefix may be in a variable or a table itself. What comes after is followed back (`follow/`) to where it is written:

| What it is | What it can be |
|---|---|
| A variable | Everything it is set to, `a or b` and `if` expressions being either |
| `for _, id in ids`, with or without `pairs`, `ipairs` or `next`; the keys, too | Everything in the table |
| `Ids.Sword`, `Ids["Sword"]`, `Ids[1]` | That field, from where the table is written or set later: `Ids.Axe = 5`, `table.insert(Ids, 5)`, `M.Sounds = {}`, `self.ids = {}`, `_G.Ids = {}` |
| `Ids[key]`, the key not known | Everything in the table |
| A function's argument | What every call gives it, from any script, `pcall` and `task.spawn` among them; of a function given to another, or made and given back by one, where that function or its result is called |
| A function's result | What it returns, for the arguments of that call: in `asset(101)` with `return "rbxassetid://" .. id`, 101, of the kind that call's result is used as |
| `require(module)` | What the module returns, found by its path in the place, by a path as text (`"./Ids"`, `"@game/..."`), or, when the path starts from what only running gives, as the one module of that name |
| `TS.import(script, from, "Common", "ids")`, the `require` of roblox-ts, told by its name and by `script` being given first | The same, for the module at that path from the object `from`, which may be `TS.getModule(script, "@rbxts", "name")`: that package in the nearest `node_modules` going up from the script |
| `object.Value`, `object:GetAttribute("SoundId")` | What the place's object at that path holds, or, when the path starts from what only running gives, every one of that name |
| `tostring`, `tonumber`, `math.floor`, `table.freeze`, `setmetatable` and the like | What they are given |

Which branch is taken and in what order things are set is not looked at, so it finds what an id may be at any time.

An id found so is an asset, not a possible one, except where the scan had to guess: one of several unlike things in a table read by a key that is not known, a method matched by its name alone, or a [doubted table](#which-numbers-can-be-ids).

What cannot be told is reported as `asset id made as the script runs`, with the line and what stopped it: a data store, a remote event or function, the web, a text box, arithmetic, an argument of a function nothing calls, a variable or module not found. A join with some ids found and some not says so. A thumbnail's id is followed where it is of an asset; one of a person needs nothing; a line that makes any other is reported, with the name to give its picture.

A value is given up after 20,000 steps, or 60 inside one another. The key a table is read by has 500 of those steps: where they do not tell it, everything in the table is taken. The text before an id in a join, and whether a thing is `game.PlaceId`, are asked of so many expressions that they are given up after 200. A script of 10,000 lines takes under a third of a second in a debug build.

### Which numbers can be ids

Every id passes one check, `ids::check`: those in references, those followed, those only possible and those added by hand.

| Rule | Why |
|---|---|
| Digits alone, space round them let pass: no sign, fraction, exponent, hexadecimal or `inf` | An id is a positive whole number |
| Not 0 | It is used for no asset, and by scripts for none yet |
| At most 999,999,999,999,999, 15 digits (`ids::LARGEST`) | The [API](https://create.roblox.com/docs/cloud/reference/features/assets) holds an id in 64 bits, but a script holds it as a number that is exact only to 2^53, 9,007,199,254,740,992. [Since 2024](https://devforum.roblox.com/t/non-sequential-asset-id-generation-coming-soon/3082004) a new id has 14 digits or more, where the ones before had 11. 15 digits leave room above those, and more is likelier to be something else |
| At least 1,000,000, 7 digits, when it is only possible because of a property or a name (`ids::LEAST_POSSIBLE`) | An index, a price or a size is most often shorter, and ids that short are of the first assets made. One joined to a prefix or given to a call that loads an asset may be as small as 1 |
| At least 10,000,000,000,000, 14 digits, when it is only possible by its length (`ids::LEAST_MODERN`) | Shorter ones are times in milliseconds and other counts |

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
- A file with any other name, in a folder there or in none, is named by its path, as `asset://images/door.png`: see [assets by path](design/project-assets.md).
- A file of a kind no asset can be is listed as not used.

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
| WebM video of VP8 and Vorbis | Yes, as it is, in a `VideoFrame` or a `VideoPlayer` |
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
| Server | The baked place of each place, the game's models and meshes with the hulls they collide as, the rig, the clips, and how long each sound is | A game server runs the whole place with its server scripts; it builds characters and plays clips. It draws and plays nothing, so no image or sound; its scripts are told when a sound ends, so it knows how long each is |
| Client | Every sound, the images and meshes [ready to draw](#images-meshes-and-sounds), the file of each image that is not and of each mesh that is not or that is wanted as its file, the rig, the clips, and each place's view | A client is given the place by replication when it joins, so it needs no baked place and no server script. The view is there for what draws before a server has spoken: the browser's static scene and a loading screen. Its client scripts and modules are bytecode, so the client pack holds no script source at all |

A test cuts both from a baked place and checks the server pack holds no `image` or `sound`, the client pack no `place` or `server-script`, the client's view has no `ServerScriptService` and no source but that of its client script and its replicated module, both bytecode, and that no piece of the client pack holds the server script's names. The `client-script` and `server-script` kinds are not used: scripts travel inside their place.

## The outputs

```text
<out>/single-player/windows/<Game>.exe
                                 the player runtime, renamed: single player
<out>/single-player/windows/<Game>.pwpack
                                 both sides' pack, as a bundle
<out>/<Game>-single-player-windows.zip
                                 that folder, zipped as <Game>/, for players
<out>/single-player/linux/<Game>-linux
                                 the Linux player runtime, both sides' pack attached
<out>/<Game>-single-player-linux.zip
                                 that folder, zipped as <Game>/, for players
<out>/client/<Game>.exe          the player runtime, renamed: the client
<out>/client/<Game>.pwpack       the client pack, as a bundle
<out>/client/<Game>-linux        the Linux player runtime, the client pack attached
<out>/client/join.toml           where to join, and the game key's public half
<out>/<Game>-client.zip          that folder, zipped as <Game>/, for players
<out>/android/<Game>-single-player.apk, <Game>-single-player.aab
                                 the single-player game for Android: to install, and for Play
<out>/android/<Game>-client.apk, <Game>-client.aab
                                 the client for Android, the same
<out>/server/placewright-server.exe, placewright-server-linux
                                 the server runtime for each platform there is one for
<out>/server/server.toml         the settings of `run`, and `command = "run"`
<out>/server/README.txt          how to start it, what server.toml is, the key is private
<out>/server/server-pack/        the server pack, as a folder
<out>/server/game-key/           the game key: game-key.pem and game-key.pub
<out>/server/web/                the browser client's files, with the client pack in pack/
<out>/<Game>-server.zip          that folder, zipped as <Game>-server/, for the host
```

The single-player folder is `single-player`, beside `client` and `server`, whatever the game's name, with a folder in it for each platform the project asks for, `windows` and `linux`. The program in each and its zip carry the game's name, and each zip unpacks to a folder named for the game, as a player receives it, holding that platform's files alone. A Linux runtime's name in the outputs ends with `-linux`, so it is told from the Windows one, which is beside it in the client's folder; the runtimes folder keeps the plain name. **Proposed:** the folder's name `single-player`, a folder and a zip for each platform, and the `-linux` suffix.

**The two players.** Each of the two outputs holds a program for each platform the project asks it for and there is a player runtime for: the client's in one folder and one zip, the single-player game's each in its own folder and zip. The Windows one finds `<Game>.pwpack` beside it. The Linux one always has the pack attached, whatever `attach` says: a player looks for a pack [under its own name](packs.md#how-a-packaged-game-finds-its-pack), and `<Game>-linux` is not `<Game>`. So `<Game>.pwpack` is written only with the Windows program, and the client's zip, when for both platforms, holds the pack twice. The Linux program is otherwise the runtime unchanged: it takes no icon or version information, and its window's icon and title come from the pack. The zip marks it runnable, and so does a build on Linux; copied from a folder built on Windows, it needs `chmod +x`. It loads the system's ALSA and udev libraries. **Proposed:** the pack attached to the Linux program.

With `hosting = "agents"`, the server output is two folders in place of `server/`'s files:

```text
<out>/server/coordinator/        for the coordinator's machine: the server runtimes, the server
                                 pack, the game key's two halves, web/ with the browser output,
                                 server.toml for `coordinator`, and README.txt
<out>/server/host/               for each host machine: the server runtimes, the server pack,
                                 game-key/game-key.pub alone, server.toml for `agent`, README.txt
<out>/<Game>-coordinator.zip     the first, zipped as <Game>-coordinator/
<out>/<Game>-host.zip            the second, zipped as <Game>-host/
```

`<Game>` is the game's name with a hyphen for each space, and one for ` - ` (`Project::file_name`), so no file or folder built has a space in its name; players are shown the name as the project has it. **Proposed:** the hyphen.

Each output's folder is emptied before it is written, so nothing of an earlier build is left in it. In `android/` each file takes an earlier build's place once it is whole, and what this build did not make there goes at the end, so a build that fails leaves the earlier ones.

`THIRD-PARTY-NOTICES.txt`, [the licences of what our programs are made with](release.md#the-notices), is in every folder that holds one of them, and in `web/`, where the page's players can read it. Runtimes without it are said so among what was skipped, and the outputs are made.

- **The game's name and version on its exes.** Each game exe, single player and client, carries version information (`RT_VERSION`): one string table in US English, Unicode, with `FileDescription`, `ProductName` and `InternalName` the game's name, `OriginalFilename` `<Game>.exe`, and `FileVersion` and `ProductVersion` the project's `version`, also as numbers in the fixed part, so Task Manager and the file's properties show the game's name and version. It is written by `editpe`, as the icon is. A runtime that is not a Windows exe, as the tests' runtimes of a few bytes, is copied unchanged unless the game has an icon. **Proposed:** the strings written and their language.
- **The icon.** With `game.icon`, the build puts the icon in every pack, the server's too, as the image `placewright://game/icon`. The server's [admin panel](design/admin-panel.md) shows it, and the player, finding it in its pack at startup, makes it its window's icon. Each game exe, single player and client, is then the runtime with the icon as its main icon resource (`RT_GROUP_ICON` `MAINICON`, one image held as PNG), written in pure Rust by [`editpe`](https://crates.io/crates/editpe) 0.2 (BSD-2-Clause, without its `images` feature, so with no image library), which rebuilds the resource section and keeps every other byte; the runtime in the runtimes folder is not changed. A runtime for Windows that is not a Windows exe stops the build. **Proposed:** the icon's id, and changing the exe for it.
- **Single player.** The runtime is copied with the game's name, version and icon in its resources, so a signature on the runtime does not hold for the game's exe; the packaged game finds `<Game>.pwpack` [beside it](packs.md#how-a-packaged-game-finds-its-pack). The zip holds the folder under its name, DEFLATE, every entry dated 1980-01-01 so the same folder zips to the same bytes, written by `zip.rs` with `miniz_oxide` and `crc32fast`. Packs and zips are written a piece at a time, so none is made whole in memory first; a zip is written as `<zip>.part` and renamed once whole, so one that fails leaves an earlier build's. Each platform's zip holds its folder under the game's name, written the same way. With `attach = true` the exe is the runtime with the bundle appended, there is no `.pwpack` and no zip for either platform, and `sign` is then run on it, never on the Linux program; the runtime finds the pack through the exe's headers, so the certificate table signing appends does not hide it.
- **The client.** The same player, renamed, with the client pack beside it and `join.toml`:

  ```toml
  coordinator = "https://play.example.com:50000"
  game-key = "<hex of the public half>"
  ```

  Opened with no arguments, the player [joins](packs.md#how-a-packaged-game-finds-its-pack) the coordinator it names, trusting it only if it holds that key or, unless the file has `locked-down = true`, has a public certificate for its domain name.
- **The server.** Each server runtime the project asks for that is present, the server pack, the game key's two halves, `server.toml` and `README.txt`, so `placewright-server` in that folder, double-clicked or run with no arguments, serves the game as `run`; see [started with no command](design/server-executable.md#started-with-no-command) and [the config file](design/server-executable.md#the-config-file). The README says to double-click `placewright-server.exe` on Windows or run `./placewright-server-linux` on Linux, naming only the runtimes present, what `server.toml` is, how to host for other machines when the config serves this machine alone, the ports to let in otherwise, that `game-key.pem` is private, and how to set the admin panel's password and open it, there or over SSH, or how to turn it on. The packager writes the config from the project: `command = "run"`; the port of `coordinator` (50000 without one); `listen` and `server-bind` on every interface, and `server-host` the coordinator's host, unless that host is this machine's (`localhost`, `127.x`, `::1`), when both are `127.0.0.1`; `plain-http = true` for an `http://` coordinator; `save` from `game.saves`; `max-players` of the start place; `ready-server = false`; `web-root = "web"` with the browser output; `page-origin`, the coordinator's address, with the browser output and Steam Login; `google-client-secret` with Google Login, as a comment when the project has none. `admin-panel`, and `admin-listen` on `127.0.0.1` with the panel's port. `server-ports`, `allow-origin`, `certificate`, `private-key`, `no-quic-warning` and `admin-origin` are written as comments to fill in. The zips mark a Linux program runnable (Unix mode 755 in the central directory, made by "Unix"), so the Linux server runs where the zip is unpacked; the server's zip holds the game key's private half and is for the host alone.
- **The server for many machines.** Each folder's `server.toml` holds only fields its command takes, so neither leaves any out, and `command`, so a double-click starts the folder's command; its `README.txt` says how to start it on each platform and what to do first. The coordinator's: `command = "coordinator"`, `pack` (for the game's build), `game-key`, `save`, `listen` and the coordinator's fields as for `run`, and a comment that the first start makes the agents' secret as `<save>/agent-secret`. The host's: `command = "agent"`, `pack`, `game-key` (the folder holding the public half alone), `save`, `coordinator` (`coordinator-for-hosts`, or `coordinator`), `agent-secret = "agent-secret"`, the copy beside the config that the developer puts there by hand, and `server-bind` on every interface, or `127.0.0.1` when players join on this machine; `server-host` is left as a comment to fill in on each host, since each machine has its own, and an agent on every interface without it [refuses to start](design/server-executable.md#the-agent-command); `server-ports`, `max-servers`, `data-url` and `redis-url` are comments. The packager never makes the agents' secret, and the host's folder and zip never hold `game-key.pem`. **Proposed:** the two folders, their names, and a README in each.
- **The browser client.** In the server's folder, as `--web-root` expects: the page, with the game's name as its title, the module and the client pack as `pack`, where the page looks for it.
- **Android.** An APK to install directly and an AAB to upload to Google Play, for each of the single-player game and the client the project asks for, made and signed by [`placewright-apk`](design/android-outputs.md) from the template in the runtimes folder. They have the pack that the same output for a computer has, `THIRD-PARTY-NOTICES.txt` and, for the client, `join.toml`, each as an asset; the game's name, version, build number and app id; and its icon, or the template's for a game with none. The client's are not in `client/`, whose zip is for computers. **Proposed:** the folder `android` for both outputs, and the names of the files.
- **The signing key for Android** is made once, at the first build that has a template to sign, in the folder `android.key` (by default `android-key` beside the project file), and every later build reuses it. The report then gives its fingerprints and says to back the folder up, as no copy installed from the APK can be updated without it, and to keep it private. The line for it names `android.key-sha256`, which keeps every later build to this key. It is in no output, and one that is damaged stops the build and is never written over.
- **The game key** is made once, at the first build of a client or server output, in the project's key folder (`game.key`, by default `game-key` beside the project file), and every later build reuses it: the client output carries its public half, the server output both halves. A lost key means a new one, and both sides built again.

A platform whose runtime is not in the runtimes folder is left out of an output and said so; an output with none for any platform is skipped and said so, and the others are made. A platform the project does not ask an output for is neither made nor said. The browser output is skipped with the server's.

**A window program.** The player for Windows is built in release as a window program (`windows_subsystem = "windows"`), so a game opened from its icon opens no console; built with debug assertions, as `cargo run` and the tests build it, it is a console program and its output shows. A release player started from a console with nothing redirected attaches to that console (`AttachConsole`), so its output still shows there; with its output sent to a pipe or a file, as a test or a launcher sends it, it writes there. The [missing-files box](packs.md#how-a-packaged-game-finds-its-pack) is unchanged. The server stays a console program.

## The runtimes

The runtimes are prebuilt per platform and the same for every game, so a developer needs no compiler. The packager reads them from a folder:

```text
runtimes/build                              the build id they are: one line
runtimes/windows-x86_64/placewright-player.exe, placewright-server.exe
runtimes/linux-x86_64/placewright-player, placewright-server    (renamed with -linux in the outputs)
runtimes/<the platform built on>/placewright-dev-player         what `placewright-cli dev` plays with; in no game
runtimes/android/placewright-player.zip     the template of the Android player
runtimes/web/                               what scripts/build-web.sh writes
runtimes/THIRD-PARTY-NOTICES.txt            the licences of what they are made with
```

`--runtimes` names it; by default it is `runtimes` beside the `placewright-cli` program, as a release of the packager would lay it out. A `build` that is not the packager's own build id is refused, since a pack's bytecode is only for the Luau it was compiled with.

`bash scripts/fill-runtimes.sh [--dist] [--linux] [--web] [--android]` fills `<target>/release/runtimes` from release builds on this machine and writes `build` with `placewright-cli build-id`. When that id is another than the folder had, what this run does not build again, the other platform's runtimes, the Android template and the browser client's files, is removed, so nothing of another build stays under the new id. The [wizard](wizard.md#state) built in a source checkout runs it before each build. With `--dist` the player and the server are the ones a release ships, [built for speed](release.md#the-programs-a-game-ships-with) over many times as long. On Windows it links the C runtime into each program (`-C target-feature=+crt-static`, set for that build alone), so no Visual C++ runtime need be installed; with `--linux` it also builds the Linux server and player in a container, on Windows or Linux, so that they [run on old and new distributions](release.md#which-linux-systems); with `--web` it runs `build-web.sh` and copies its folder; with `--android` it runs `android-build.sh` and makes its `target/android/template.apk` a [template](design/android-outputs.md#the-template). It needs [the Android tools](android.md#building-the-app), which a developer with a release does not. **Proposed:** the file's name, and one template with no processor in its name, as it can hold several.

What the Windows runtimes load, all shipped with Windows: the player `kernel32`, `ntdll`, `user32`, `gdi32`, `advapi32`, `bcrypt`, `bcryptprimitives`, `crypt32`, `dwmapi`, `imm32`, `ole32`, `oleaut32`, `opengl32`, `setupapi`, `shell32`, `uxtheme`, `ws2_32` and the API set `api-ms-win-core-synch`; the server `kernel32`, `ntdll`, `advapi32`, `bcrypt`, `bcryptprimitives`, `combase`, `shell32`, `userenv`, `ws2_32` and the same API set. Direct3D 12 and Vulkan are loaded by `wgpu` when it starts, from Windows' own drivers.

## The build id

Every pack of one build carries the game's build id, `<runtime build>-game-<hex>`: the runtime's [build id](design/tickets-and-build-id.md#the-build-id), then the first 12 hex digits of the SHA-256 of the whole pack's index, written with the runtime's id, which names every piece by its hash, the game's name and every alias. The same project built from the same files gives the same id; any change to a place, an asset or the game's name gives another. The address of its [privacy policy](#what-a-store-asks-for), the contact address and the [keys about a player](#which-saved-data-is-about-a-player) are no part of it, so giving one turns no player away. The client and server packs, cut from that pack, carry the same id.

The runtime is not changed, so the id lives in the pack and is read at startup: the player reads the index of the pack it found and the server that of its server pack, and each calls `placewright_roles::build::set_game` before anything joins or serves. From then on `build::id()` is that id, and it is what a client says and what a coordinator and a game server compare, with the same words for another build as before. A loader expecting a runtime's build takes a pack of that build or of a game's build of it (`placewright_pack::build_fits`), and `set_game` refuses an id that is not this runtime's or a game's build of it. A process given no pack, as in development, keeps the runtime's id.

**Proposed:** the id's form and its 12 digits, the hash of the index as the game's content, the id kept in the pack and set at startup.

## Checks of the outputs

- `crates/packager/tests/all/outputs.rs`, with runtimes made up of a few bytes: every output's files where they belong, the runtime copied unchanged, one build id on every pack, a changed place another; the join file and config made from the project; the key made once and kept; an output whose runtime is missing skipped with its reason and the rest made; the Linux player with its pack attached in both players' outputs, runnable in their zips, and each of those outputs made with either platform's player alone; the single-player game made for the one platform the project asks for, and only that one's runtime said to be missing; the client for one platform and the server for the other; runtimes of another build refused; the attached exe being the runtime and the bundle, and the sign command run with its whole path.
- The same file, on Windows, uses a small program of Windows' own as the player runtime: the game's exe, beside its pack and attached, carries the icon made 256 pixels and version information with the game's name and version, given and default, which Windows itself reads back the same (`Get-Item`'s `VersionInfo`), still runs, and the attached pack is still found; the icon is in every pack. A runtime that is not an exe stops a build with an icon, and the server's config keeps saves where the project says.
- `crates/packager/tests/all/android.rs`, with the small template of `crates/apk`, builds a project for every platform and reads back what is in each APK and bundle; finds the signing key in no output, and the game key and a payment secret in none but the server's; and covers the key kept across builds, a build that fails, a missing template and each wrong field.
- `crates/player/tests/all/packaged.rs` plays the Baseplate's single-player output, made with the test's own player as the runtime (on Linux the `-linux` program), its pack attached with a certificate table after it, and finds the same as the place file; and the player with that pack beside it, the chat and the list of players left out. It writes no zip, which the test above covers.
- `crates/packager/tests/all/outputs.rs` also lays out a server for many machines: each folder's files and config, the host holding the public half alone and no secret, the hosts joining where players do without `coordinator-for-hosts`, loopback addresses for a coordinator on this machine, and a build without `coordinator` refused.
- The packager's and the wizard's tests bake with `build_with` at `Effort::Quick`, which compresses less and is otherwise the same build; `a_build_for_players_is_a_quick_bake_made_smaller` bakes with `build`, as a release does, and finds every asset the same and the packs smaller; that the client's pack and the single-player game's hold no file of an image they have in blocks and give the blocks for each of its names; and that the blocks read back are the file's image.
- `python scripts/outputs-check.py [--linux] [--web]` runs `fill-runtimes.sh`, builds every output from the Baseplate twice, the second build with one more place, and the server for many machines from a third project, under `<target>/outputs-check`, and checks: each Windows runtime loads only DLLs Windows ships; both single-player forms play from their folders with a bare environment (`PATH` only Windows' own folders, `--hidden --frames 150 --save`); the server output's executable, started with no arguments as a double-click starts it, serves the game from its `server.toml` and prints its banner, the first build's client joins it from its join file, and the second build's client is refused with `This copy of the game is a different version from the server's`; the packaged coordinator, given only `--save`, makes the agents' secret, which is copied into the host's folder, two packaged hosts started from it with their own `--save` join it, a host given a wrong secret is refused, and that build's client joins and is placed on a host; the server's zip lists the Linux server, `placewright-server-linux`, as `-rwxr-xr-x`, and the single-player game's Linux zip and the client's zip the Linux player, when there is a runtime for it; with `--web`, the browser output's page draws the start place from its own pack in headless Chrome, and, with the server output's own executable serving over plain HTTP, its browser output joins and a browser output of the second build, from another origin, shows the words for another version on its loading screen (`a_packaged_server_lets_its_own_browser_in_and_refuses_another_builds` in `crates/server/tests/browser.rs`). The start place's id is 5, so the page finds it through `placewright://places/start/view`.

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

## What a store asks for

`store_page` makes what Google Play asks of a game from what the project and its scripts say. The [wizard](wizard.md#the-store-page) and `placewright-cli store-page` both stand on it. **Proposed:** the table `[store-page]`, the names of the files, and all that is said below of what is made.

The files are in `store-page/` beside the project file, for the developer to look at and to replace:

| File | Is |
|---|---|
| `icon.png` | 512 by 512, from the game's icon; without one, the first letters of its name on a colour |
| `banner.png` | 1024 by 500, which Google calls the feature graphic: the game's name over `view.png`, a screenshot, a picture or a colour |
| `screenshot-1.png` and on | 2 to 8, each side 320 to 3840 pixels, the longer at most 2.3 times the shorter |
| `view.png` | The game's world with nothing else on the screen, for the banner |
| `privacy-policy/index.html` | The privacy policy, in a folder that a web host takes as it is |
| `sent.txt` | Sums of what was last sent to each app, by which [what is there from elsewhere](design/google-play.md#the-games-page) is told |

- **Pictures** (`store_page::pictures`) keep to [Google's rules](https://support.google.com/googleplay/android-developer/answer/9866151). A picture the developer gives, PNG or JPEG, is cut to the shape, brought to the size and written without alpha where Google takes none. One that is smaller than it should be is said to be.
- **Screenshots** (`store_page::shots`) are of the game itself. The runtimes' player runs the start place with no window, as a phone of 1920 by 1080 pixels shows it, walks a little way and looks round by touch, and takes six; then a script of ours takes everything off the screen but the world, for `view.png`. Nothing of it is saved in the game. A place whose assets are in a folder elsewhere is put beside them for the run.
- **The privacy policy** (`store_page::policy`) is made from `Uses`: the outputs, the ways to log in, the chat, the admin panel, what the game sells and through whom, and whether the scripts save anything or send web requests, and to which hosts. **Every sentence is there because the engine or the project does what it says**, so a change to what the engine keeps of players, or for how long, changes the policy in the same commit. What scripts send elsewhere only the developer knows, and is asked: `sends`. The page is one for the single-player and the hosted game. It is a template and no legal advice, which is said wherever it is shown.
- **A policy that was changed by hand** is told by a sum at its end, and is never written over without the developer's word. One of ours that the project has gone past is made again.
- **The server shows it.** With the file there, a build puts it in the server's folder as `privacy-policy.html`, and the server has it for everybody at [`/privacy-policy`](design/http-api.md).
- **The game opens it.** An address that begins with `https://` goes in the pack, and the [core menu](design/core-menu.md) has a row for it. One that will not do stops no build.
- **Answers** (`store_page::answers`) are what to choose in Play Console on data safety, content rating, audience and the short questions, for each of the two apps, from the same `Uses`. They are shown and not sent.

**Deleting an account** is in the policy as the engine [does it](design/account-deletion.md): the menu, the page on the server, and the developer's address for who can use neither, with what is kept after and why. The answer for Google's **Delete account URL** is the server's `/delete-account` where players log in and the server is reached by `https`, and else the part of the policy about it.

### Which saved data is about a player

`player_keys` finds the keys of data stores that scripts make of a player's number, by [following](#the-games-own-assets) the store and the key of each call of a data store back to where they are written, as asset ids are. `player.UserId`, and a variable or field named `userId`, `playerId` or the like that cannot be followed, stand for the number: so `store:SetAsync("player-" .. player.UserId, ...)` gives the key `player-{UserId}` of that store. Joins, `tostring`, `string.format`, tables, modules and functions are followed. A store or scope with the number in it is the player's own, with every key. They go in the server's pack and the single-player game's as [`player-keys`](packs.md#the-index), with those of `[[player-data]]`.

- **A key that cannot be told,** where a script writes, is given with its line by `check`, by the wizard's stage Privacy policy, and by `build` as a warning while the project has no `[[player-data]]`. A key that is known and holds no number is the game's own, and nothing is said of it.
- Only what fits whole is ever erased, so a key that is found wrongly erases nothing of anybody else.

**Proposed:** the table and its fields, and the names that are taken for a player's number.

## Not built yet

- **`options.landscape` on Android**: the app is held in landscape whatever it says.
- **The defaults library for a place played with no pack:** only a build puts its originals in.
- **Places by id for joining:** clients ask for place 0 of game 0, so a game is served at place 0; the start place's own id names it within the packs.
- **The Linux runtimes' file mode in a folder** copied from Windows, which the zip carries.
- **The server executable reading more of its pack:** the rig and clips; player limits beyond the start place's.
- **Ids the scan could tell and does not:** those in a text that is split or decoded (`string.split`, `JSONDecode`), sent through a `BindableEvent`, put in a value by a script (`value.Value = 5`), or given through a framework that finds modules by name.
- **Assets the developer may fetch but does not own**, as free ones: the list does not tell them from their own.
- **Slice 8**, the clean machine run.
- **A signed runtime:** the resource section is rebuilt for the game's name, version and icon, and the signature no longer holds, so each game exe must be signed again; `sign` runs only on the attached exe.
