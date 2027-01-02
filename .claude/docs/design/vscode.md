# The VS Code extension

Part of the [headless core design](../core-design.md): the extension in `vscode/`, the link by which it follows a running game, and the source map it has written for the Luau language server. What it is for is in [the editor and project folders](../editor.md#scripts-in-vs-code).

**Proposed:** everything here that is not in that section.

It is a folder of its own at the top of the repo, beside `crates/`, as it is no crate and no crate depends on it. The work is done by `placewright-cli`, which it starts and shows.

| File in `vscode/src` | Holds |
|---|---|
| `extension.ts` | What is made when VS Code starts it |
| `projects.ts`, `places.ts` | Which `placewright.toml` and which of its places is worked on |
| `program.ts`, `command.ts` | Where `placewright-cli` is, and running it |
| `play.ts`, `link.ts`, `positions.ts` | Play, stop and restart; the link; problems; links in the terminal |
| `debug.ts` | [Breakpoints](#breakpoints) |
| `tests.ts`, `plan.ts` | The test view, by [`test --json`](tests-and-stories.md#placewright-cli-test) |
| `source-map.ts` | When the source map is written again |

- **It works on projects,** which have a `placewright.toml`. Of several in what is open it takes the one least deep. A folder with a Rojo project alone is not one, and it stays away from it.
- **The command** is the one in the setting `placewright.command`, or on the `PATH`, or where our installer puts it. It is always started by its whole path: by its name alone, Windows looks in the game's folder first. The setting belongs to the computer, so a project cannot name a program.

## Trust

- **VS Code's:** the extension says that it does not support untrusted folders, so VS Code does not start it in one.
- **Ours:** `dev` runs in a terminal of VS Code's, and asks there [whether a roblox-ts project's folder is trusted](dev-runner.md#roblox-ts). That VS Code trusts a folder is not taken for an answer, and the extension never passes `--trust`.

## Playing

**Play** is a task that runs `dev` in a terminal, which has its colours, its question and its output as they are. Play again, or Restart, asks over the link; so does Stop, and the game closes as by its window's button. A terminal whose game has not closed after 8 seconds is ended.

**Links.** VS Code finds most files and lines in a terminal by itself, but none with a space in its path. Ours finds the longest path before a line number that is there.

**Problems** are what the link tells. They are replaced as it tells again. After the game has ended they stay, and a file's go when it is saved.

## The link

`crates/cli/src/dev/link.rs`. `dev` opens it for a game with a `placewright.toml`, whoever started it, so a game played from any terminal is followed. There is no `--json`: what a program wants of `dev` is on the link, and what a person wants is in the terminal.

- **It is** a TCP connection on `127.0.0.1`, on a port the system chooses. `.placewright/link.json` has `version`, `port` and `secret`, 32 random bytes made for each run. It is written whole, readable by its owner alone on Unix, and goes when `dev` ends. On Windows it has the rights of the folder it is in.
- **Git** ignores `.placewright/` by a `.gitignore` in it, which whatever makes the folder writes with it: `files::own_folder` in `placewright-native`.
- **Who connects** sends the secret as the first line, within 5 seconds, or is cut off with no answer. So a page in a browser, which can connect, gets nothing.
- **Then each line is an object of JSON.** From `dev`: `hello` with `version` and `project`, and then `state`, with all there is, at each change:

| Field | |
|---|---|
| `game` | `playing`, or `waiting` until something is saved |
| `problems` | A list, 200 at most and none twice: `severity`, `file`, `line`, `column`, `message`, and `compiled`, the `file` and `line` of the Luau where `file` is TypeScript |

- **To `dev`:** `{"do":"restart"}` and `{"do":"stop"}`, and what is said of [breakpoints](#breakpoints).
- **Problems** are of three kinds, which go each when it is looked for again: what is wrong in the project's files, the compiler's errors, and the errors of scripts in this run of the game. An error's place is the one in its words, or else the first in its traceback. Where [the line of the TypeScript cannot be told](dev-runner.md#errors-name-the-source), `file` is the Luau.
- **Of a game with several places,** what is wrong in each place's files is told. One that cannot be opened is an error, though the others are played.
- **With [several players](dev-runner.md#several-players),** the errors that the servers and any player find are in the one list, with no word of who found them, and go when all start again.
- **Changes are gathered** for 50 ms, so an error in each frame sends little.
- **The extension** believes the file only as far as it has a port and 64 hexadecimal digits, since it may have come with somebody's folder.

The editor's own link is to go the same way.

## Breakpoints

What the player does is in [the dev runner](dev-runner.md#breakpoints), and with it what can be told of TypeScript. This is how VS Code is joined to it.

- **The adapter** speaks VS Code's [debug adapter protocol](https://microsoft.github.io/debug-adapter-protocol/) and runs inside the extension, so there is no program more and no package of anybody else's.
- **Run and Debug,** or F5, plays the game with `--wait-for-debugger`, and joins one that is played already. No `launch.json` is needed. In one, `launch` does that, and `attach` only joins.
- **Each debugging has a connection of its own,** and its end is the end of it. Only one editor can debug a game at a time; another is told so.
- **A thread, as VS Code has them,** is a side of the game: `Server of <place>` or `Player 1`. Any of them going on has them all go on. At a save the sides go and come anew, and the debugging stays.
- **Stop** in VS Code's debug bar ends a game that Run and Debug started, and leaves one that it joined.
- **Under the mouse** only names and paths are looked at, as anything else could run code of the game's. The watch list and the console take any expression.
- **The extension says what `.luau` files are,** as VS Code lets a breakpoint be set only in a language it knows.

Between the extension, `dev` and the player, over [the link](#the-link):

| To `dev`, from the editor | |
|---|---|
| `{"do":"debug"}` | Asks to be the one that debugs. `{"event":"debugging"}` comes back, with a `problem` if it cannot be |
| `breakpoints` | All that are set: `id`, `file`, `line` and `condition` of each. `dev` gives a player the names of the scripts for the file |
| `go` | A `side`, and `how`: `on`, `over`, `into` or `out` |
| `pause` | A `side` |
| `ask` | A `side`, a `number`, and `what`: a `frame`, what is `inside` a value, or an `expression` |

| From `dev` | |
|---|---|
| `side`, `gone` | A side of the game, by number and name |
| `line` | Where a breakpoint is, or the `problem` with it |
| `stopped` | The `side`, `why`, and `frames`, each with its `name`, `file` and `line` |
| `going` | The side goes on |
| `answer` | To an `ask`, by its `number` |

A player says `{"do":"plays"}` in place of `debug`, and hears and says the same with script names for files and its own numbers for sides.

## Tests

- Listed when the test view is first looked at, and again when a `*.test` or `*.spec` file changes, compiled ones among them. Listing loads the game, in the sandbox that scripts run in, and no window.
- A test's line is found by its class's and method's names in the text of the `.ts` file, as the plan has no lines.
- A row is run with its whole method, as `--test` names methods. With more names than a command line holds, all tests are run.
- A failure is shown at the test in the `.ts` file, with the Luau's line in words, or at the Luau's line where there is no TypeScript.

## The source map

```text
placewright-cli sourcemap [<placewright.toml | place>] [--place <id>] [--output <file>] [--include-non-scripts]
```

The options are called what Rojo calls them, and [the map](project-folders.md#the-source-map) has its form. A file that would be the same is not written again. There is no `--watch`: VS Code tells of what changes, and a process that waits would be one more to end.

- **It is for the language server's extension,** so without that nothing is written unasked. With it the person is asked once. Yes sets `placewright.sourceMap` to `on` and `luau-lsp.sourcemap.autogenerate` to false in the folder's settings, as that extension otherwise runs Rojo and two programs write one file.
- **Where:** at the top of the folder that is open, where the language server looks.
- **When:** a file comes or goes, or one that is not a script changes, and 300 ms pass. The text of a script is no matter of the map's.

## Building it

`bash scripts/vscode.sh` compiles it and packs `target/vscode/placewright-<version>.vsix`, and with `--test` runs its tests, as `scripts/check.sh` does where Node is. The version is the workspace's.

- **What is installed has no package of anybody else's** and fetches nothing. To build it takes the TypeScript compiler (Apache-2.0) and the types of Node and of VS Code (MIT), at the versions and sums of `package-lock.json`, with no scripts of theirs run.
- **`pack.mjs`** writes the `.vsix` itself, a zip with two small files of description, in the place of the usual tool and its hundred or so packages.
- **The tests** run in Node with what the extension uses of VS Code standing in (`test/stand-in.ts`), and so open no window. They say nothing of whether VS Code itself does as the stand-in does.
- **To try it in VS Code** use one of its own: the archive from Microsoft in an empty folder, with its own `--user-data-dir` and `--extensions-dir`. It writes outside those too: it makes itself what opens `vscode://` links, unless it runs with `VSCODE_PORTABLE` naming an empty folder that is there. Changing `urlProtocol` in its `product.json` alone may not do, as its programs hold another copy of that.

**Seen in VS Code 1.151 on Windows:** a folder that is not trusted starts nothing; a script error becomes a problem at its line 2.3 s after Play and goes when it is mended; a roblox-ts project asks for trust in the terminal, and its errors and its compiler's are at their lines in the `.ts` files; tests of `@rbxts/lunit` 4.4.1 are listed, run and fail at their lines; `script.Parent.` and `workspace.` complete in the language server 1.71 with what is in the tree, the world's place file included; and restart and stop work after a long silence; and F5 with no `launch.json` plays the game and stops it at a line of a server script, of a client script with a condition and of a `.ts` file, with their variables, a step, and the same line again after a save.

**Not seen:** a click by hand, macOS, Linux, a folder opened over SSH or in WSL, and editors built from VS Code.
