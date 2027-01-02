# The dev runner

Part of the [headless core design](../core-design.md): `placewright-cli dev`, which plays a game from its source and starts it again when a file is saved, with an [inspector](#the-inspector) in the game's window and, if asked, [several players](#several-players). What it is for, and the slices still to be built on it, are in [the editor and project folders](../editor.md#the-dev-runner). The command is `crates/cli/src/dev/`, and the player it runs, with the inspector, is `crates/inspect`.

```text
placewright-cli dev [<placewright.toml | place>] [--place <id>] [--player <file>]
                    [--clients <n>] [--lag <ms>] [--trust | --no-compile]
                    [-- <player options>]
```

**Proposed:** the flags but `--place`, `--clients` and `--lag`, every time and limit here, and what each section says of a choice that [the design](../editor.md#the-dev-runner) leaves open.

## The parts

| File | Holds |
|---|---|
| `mod.rs` | The command line, and `Dev`: one channel that everything which happens comes to, and what is done about it |
| `watch.rs` | `Known`, what the game is made of; `Settle`, when a burst of changes is over; `Watcher`, over [`notify`](https://docs.rs/notify) (CC0-1.0) |
| `player.rs` | The player's processes: found, started, closed, their output handed on |
| `compiler.rs` | The roblox-ts compiler's process, and asking for trust |
| `link.rs` | What a code editor is told of the game, and what it asks for: [the link](vscode.md#the-link) |
| `names.rs`, `typescript.rs` | Which file a script in an error came from, and which TypeScript that was made of |

## Starting again

- **The player is a process of its own,** started anew each time, so nothing of one run is left in the next, and a player that crashes takes nothing with it. Keeping its graphics device would save half a second.
- **The place is opened here first,** while the old game runs on. That tells what to watch, where each script came from and what is wrong. If it cannot be opened, the problem is said with its file and line, and the game that runs is left as it was. An error inside a script is no such problem: the game starts and the script fails, as in Studio.
- **Then the old game is closed, and the new one started.** Both would have the same saved data, so the old one has gone first. It closes as by its window's button, with `BindToClose`, and has 3 seconds for it.
- **When the window is closed, `dev` ends.** When the player ends by a fault, `dev` says so, goes on watching, and starts the game at the next change.

## What it runs

**`placewright-dev-player`,** which is `placewright-player`'s library with the [inspector](#the-inspector) and [lag](#lag) added. It is beside the command, or among the [runtimes](../packager.md#the-runtimes), where the packager leaves it out of every game. Where only `placewright-player` is found, or `--player` names one, the game is played without the inspector, `dev` says so, and `--clients` and `--lag` are refused.

**The player is given the whole game,** the `placewright.toml` and `--place <id>`, and not a place alone. So places that share one folder with different `world`s are each played with their own, `game.GameId` and `game.PlaceId` are the project's, and [`TeleportService`](teleports.md) goes to the other places. `placewright_project::game` reads what playing needs, which is less than a build does:

- A place with no `id` among several can be played with `--place` left out, if it is the start place, and nobody can go to it.
- A place played by itself, with no `placewright.toml`, has id 0, and there is nowhere to go.
- A save in a place that is not being played starts the game again too, as its players may go there.
- Only the start place's roblox-ts project, or that of `--place`, is compiled.

## What is watched

Of each place of the game, `Opened::files`, the project file, the world's place file, and all of the assets folder and of `animations/`; and `placewright.toml`. Only a place with a changed file is opened again here.

- **Folders are watched, never a single file,** since many programs save by giving a new file the old one's name, which leaves a watch on the file with the old one. On Windows and macOS the game's folder is one watch with all in it. On Linux each folder is a watch, so only those that were read have one, and `node_modules` is not among them unless the project names it.
- **A burst is over when nothing has changed for 100 ms.** Then the place is opened once.
- **A change beside the game's files may add one,** so the place is opened again, and the game is started again only if the list of its files is another or one of them changed. An editor's own file, written beside a script and removed, starts nothing.
- **After a place that could not be opened** any change in the game's folder is a reason to try again. `.git` and `.placewright` never are.

## The processes end with the command

| Program | How it ends, however `dev` does |
|---|---|
| The player | It has `--until-input-ends`, and `dev` holds the other end of its input, which the system closes with `dev`. The game then closes as it always does, and the process ends within 5 seconds whatever its scripts do. A line before the end says that its output is still read; without one it prints no more, as printing to nobody would end it before it has saved |
| The compiler | `placewright_native::leash`: a job on Windows that is killed when its last handle closes, and elsewhere a process group with a shell in it that waits on a pipe and kills the group. What the compiler starts ends too |

Ctrl-C is heard by `dev` alone, which closes the game first. A second one waits for nothing.

`--keep-window <file>` has the player write where its window is as it closes, and open there the next time, without taking the keyboard from the editor that the file was saved in.

## The inspector

F8 opens and closes a panel at the right of the game's window. The game keeps its size and is drawn under it. **Proposed:** the key, the side, and its width of 440 points, which its edge changes.

| Part | Shows |
|---|---|
| The bar | Pause or resume, one step, and the time of the game |
| Tree | The instances of the server and of this window's client as one tree. What is on one side alone, or has another value there, is marked. A box searches names and classes |
| Properties | Of the instance chosen: each property and attribute, with the server's value and the client's, those that differ marked and, if asked, alone; its tags; and the file it came from, with the part of it, to copy |
| Remotes | What passes: when, which way, which remote, which player and the arguments |

With [several players](#several-players) a list chooses whose client is set beside the server's tree, and which game server, once they are in different places. Each window can look at every one.

**An instance is one on both sides** by the id it was replicated with. One that a client made has no twin.

**A step** is one simulation step of each server, and then one of each client. While the game is paused its [clock](android-player.md#a-game-stands-still) stands still, as on a phone that is put away: nothing is simulated, no `task.wait` ends, and no time has been missed when it goes on. A script's own time limit is not looked at during a step.

**A click on the panel and what is typed in its boxes are not the game's.** All else still is, so a player can walk with the panel open. A game that has locked the mouse does without it from when the panel is opened or clicked until a click on the game.

### How a tree is read

- **Everyone reads their own.** A tree is never locked or shared. Each game server has an `Asked` beside it, which its own thread turns to between two turns; each window looks at its own client between two frames. What they are asked is a question in words, such as the children of an instance, and so is the answer.
- **A `Hub`** passes questions and answers on. It is in the process that has the servers, and does nothing unless it is called.
- **Reading changes nothing.** A look is given the tree as `&DataModel`. A test takes two games through the same steps, one looked at all along, and wants the same trees with the same revisions.
- **Closed, it asks nothing.** A server's turn then has one look into an empty channel, measured at 7 ns, and a window's frame 12 ns. The remotes are noted down only while some inspector shows them, until 10 seconds after the last ask, 1,000 at most. Open, on a small place, the panel takes 43 µs of a frame before it is drawn.

### A built game has none

A game that is built must not hold the inspector, nor answer one. What makes sure of it:

| What | Test |
|---|---|
| `placewright-player` and `placewright-server` do not have the crate in them: no crate depends on `placewright-inspect` | `crates/dev/tests/inspector_guard.rs` |
| The words that open its connection are in neither program, and are in `placewright-dev-player`, so looking for them does tell | `crates/player/tests/all/uninspected.rs`, `crates/server/tests/uninspected.rs`, `crates/inspect/tests/all/apart.rs` |
| The player's library drops every tool it is given where the game is not [from its source](../core-design.md), so the dev player plays a pack without them | `a_built_game_is_given_no_tool` |
| The packager copies the player and the server by name, and never the dev player | `crates/packager/src/shipping/outputs.rs` |

**A game that is run by `dev` cannot see it either.** It is no instance, adds nothing to what scripts can name, and is drawn by the window and not in the tree. A script can tell that time stood still no more than it can on a phone.

**Between processes,** with several players, the servers' process listens on `127.0.0.1` alone. Whoever connects must first say the opening words and a secret of 32 random bytes, which is compared in constant time; anyone else is closed without a word. The secret and the address are in a file in a folder that only the user may look into, which goes when `dev` ends. With one player there is one process, and nothing listens for it.

## Several players

`--clients <n>`, from 2 to 8, runs the servers in a process of their own and a window for each player, all from one `placewright-dev-player`:

```text
placewright-dev-player <game> --serve <file>                     the coordinator and every server
placewright-dev-player <game> --with <file> --player 2 --of 3    a window
```

- **The servers write `<file>`** once they can be joined: the [join code](http-api.md#join-codes) and where the inspector is. `dev` then opens the windows. They join over QUIC on this computer, as friends of a [hosted game](roles.md#taking-in-friends) do, so what passes between the sides is really sent.
- **Each player** is a guest of their own, whose key is kept in `players/<n>` in the save folder, so they are the same players the next time. A guest's name and `UserId` are by who joins first the first time, so the window of player 1 may be `Guest2`.
- **A teleport** goes to another server in the same process.
- **The windows** are laid side by side over the screen's free area, in rows when there are more than three, and do not take the keyboard. Where one was moved to, it comes back to after a save.
- **Closing a window** is a player leaving. The command ends with the last, or when the servers' process does.
- **At a save** all the windows are closed together, then the servers, and everything starts again in the start place.
- **Output** has `[server] ` or `[player 2] ` before each line. `{player}` in an option after `--` is the player's number, as in `--input walk-{player}.txt`.

**Proposed:** two kinds of process and not one for each server; 8 at most; and all of these choices.

### Lag

`--lag <ms>`, up to 10,000 and with any number of players, is what is added to the way to the server and back. `placewright_transport::Lagging` wraps the servers' listener and holds each message back for half of it, by the game's clock and in order, in both directions. It is at the server's end because the server measures the round trip, which `Player:GetNetworkPing` is told from. Nothing is lost and nothing varies.

A message is taken at the first turn after it is due, so an answer takes a little more: with 80 ms, `InvokeServer` took 117 ms and the ping was 80 to 81; without, 16 to 17 ms.

## Errors name the source

The player knows a script by its name in the tree, and the engine [knows nothing of folders](project-folders.md#opening-a-place). So `dev` reads what the player writes to standard error, and puts the file in the place of each `<script>:<line>`. What scripts `print` is left as it is.

- A copy is known by what it is a copy of: `Players.<name>.PlayerScripts.X` is `StarterPlayerScripts.X`, and so for `PlayerGui`, `Backpack` and a script in a character.
- Of scripts with one name, in one place or in several, all the files are named. A script inside a model file keeps its name, with the model's file after it.

**TypeScript.** roblox-ts 3.0.0 writes no source map, so the compiler cannot say which line it was. An error is given as `src/server/main.server.ts:6 (out/server/main.server.luau:10)`:

- **The file** is the one of the same name under `rootDir`, by `rootDir` and `outDir` in `tsconfig.json`; `init` is `index`.
- **The line** is given where it can be told: of the words in the line of Luau, take those that the TypeScript has at all; if one line alone has every one of them, it is that. Otherwise the file is named with no line. So it is missing for a statement spread over lines or written twice, and for what the compiler makes up. Where two statements have the same words but for some the Luau lacks, it could be wrong, which is why the Luau's own line is always beside it.

## roblox-ts

- **A project is one** if a folder from the place's own up to its game's has a `tsconfig.json` and a `package.json` that wants `roblox-ts`.
- **The compiler is the project's own,** `rbxtsc` in the nearest `node_modules`, run by `node` with `-w --rojo <the place's project file>`. Its words are handed on. A game is never started on half of what it writes: from `Starting` to `Found <n> errors` in its output `dev` waits, and it does not start a game that was never compiled without errors. With errors, the compiler writes nothing and the game runs on.
- **Trust** is asked once for a game's folder and kept in `trusted-folders.txt` in the user's settings for PlaceWright (`placewright_native::trust`). A folder inside a trusted one is trusted. Refused, the game is played as it was last compiled. With nobody at a terminal to ask, `dev` stops, unless it is given `--trust`.
- **`--no-compile`** is for a project whose compiler is started some other way, such as with a `tsconfig` of another name. Errors still name the TypeScript.

## Measured

From the saved file to the restarted game, with release builds on a 16-core machine with an RTX 5090 that other builds were running on, hidden. Each is the median of a batch, with the quickest and the slowest.

| Game | Its server script runs | Its world is shown |
|---|---|---|
| The Baseplate as a folder, with a server and a client script; 20 restarts | 1.0 s (0.9 to 1.4) | 1.1 s (1.0 to 1.5) |
| A roblox-ts game of three files, from the saved `.ts`; two batches of 5 | 1.6 s (1.5 to 1.7), 2.0 s (1.8 to 2.1) | |
| The large place; 8 restarts | 3.4 s (2.8 to 4.1) | 4.4 s (3.7 to 5.1) |

While other builds took most of the machine, the Baseplate took 1.8 s, and 2.4 at the worst of 10, a roblox-ts restart up to 6.7 s, and the large place once 9.4 s.

- Of the Baseplate's second, 0.1 is the wait for the burst to be over, 0.15 closing the old game and 0.5 making the graphics device.
- Of the large place's, 1.4 is `dev` opening it and about as long the player opening it again.
- **The large place** is 50,000 parts in 1,000 models, a `.model.json` each, 17 MB in all, imported from a place made for this.

Not seen: a window on the screen coming back where it was, or several laid side by side, as checks open none; macOS.
