# The dev runner

Part of the [headless core design](../core-design.md): `placewright-cli dev`, which plays a game from its source and starts it again when a file is saved. What it is for, and the slices still to be built on it, are in [the editor and project folders](../editor.md#the-dev-runner). It is `crates/cli/src/dev/`.

```text
placewright-cli dev [<placewright.toml | place>] [--place <id>] [--player <file>]
                    [--trust | --no-compile] [-- <player options>]
```

**Proposed:** the flags but `--place`, every time and limit here, and what each section says of a choice that [the design](../editor.md#the-dev-runner) leaves open.

## The parts

| File | Holds |
|---|---|
| `mod.rs` | The command line, and `Dev`: one channel that everything which happens comes to, and what is done about it |
| `watch.rs` | `Known`, what the game is made of; `Settle`, when a burst of changes is over; `Watcher`, over [`notify`](https://docs.rs/notify) (CC0-1.0) |
| `player.rs` | The player's process: found, started, closed, its output handed on |
| `compiler.rs` | The roblox-ts compiler's process, and asking for trust |
| `link.rs` | What a code editor is told of the game, and what it asks for: [the link](vscode.md#the-link) |
| `names.rs`, `typescript.rs` | Which file a script in an error came from, and which TypeScript that was made of |

## Starting again

- **The player is a process of its own,** started anew each time, so nothing of one run is left in the next, and a player that crashes takes nothing with it. Keeping its graphics device would save half a second.
- **The place is opened here first,** while the old game runs on. That tells what to watch, where each script came from and what is wrong. If it cannot be opened, the problem is said with its file and line, and the game that runs is left as it was. An error inside a script is no such problem: the game starts and the script fails, as in Studio.
- **Then the old game is closed, and the new one started.** Both would have the same saved data, so the old one has gone first. It closes as by its window's button, with `BindToClose`, and has 3 seconds for it.
- **When the window is closed, `dev` ends.** When the player ends by a fault, `dev` says so, goes on watching, and starts the game at the next change.

## What is watched

`Opened::files`, the project file, the world's place file, `placewright.toml`, and all of the assets folder and of `animations/`.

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

## Errors name the source

The player knows a script by its name in the tree, and the engine [knows nothing of folders](project-folders.md#opening-a-place). So `dev` reads what the player writes to standard error, and puts the file in the place of each `<script>:<line>`. What scripts `print` is left as it is.

- A copy is known by what it is a copy of: `Players.<name>.PlayerScripts.X` is `StarterPlayerScripts.X`, and so for `PlayerGui`, `Backpack` and a script in a character.
- Of scripts with one name, all the files are named. A script inside a model file keeps its name, with the model's file after it.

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

Not seen: a window on the screen coming back where it was, as checks open none; macOS.
