# Make a game from the command line

`placewright-cli` does what the wizard does, from a project file. Write `placewright.toml` beside your place file or Rojo project:

```toml
[game]
name = "My Game"

[[places]]
id = 1
file = "My Game.rbxl"
start = true

[outputs]
standalone = true        # the single-player game
client = true            # the client, for a hosted game
server = true            # the server files
coordinator = "https://play.example.com:50000"   # where players join; the client needs it
```

Then, in that folder:

```sh
placewright-cli check placewright.toml    # what the project and each place hold
placewright-cli build placewright.toml    # make the outputs, in build/ beside the file
placewright-cli help                      # every command and option
```

## The commands

| Command | Does |
|---|---|
| `check <placewright.toml or place>` | Reads the project and its places, or one place, and says what they hold: scripts, each asset and where it stands, and what is missing |
| `build <placewright.toml>` | Makes the outputs the project asks for. `--out <folder>` writes them elsewhere; `--runtimes <folder>` takes the runtimes from elsewhere. `--free-number` asks Google Play for a build number that is free |
| `assets <placewright.toml>` | Lists your [assets](assets.md#name-a-file-by-its-path), what uses each and which are used nowhere. `assets rename` renames one with all that names it, and `assets upload` and `assets write-ids` are for [using them on Roblox](assets.md#use-your-files-on-roblox) |
| `upload <placewright.toml>` | Sends what was built to [Google Play](#upload-to-google-play), to your testers |
| `tree <place>` | Prints the place's instances. `--properties` adds their properties |
| `run <place>` | Starts the place's scripts with no window and steps them 60 times, or `--steps N`. `--script <file.luau>` runs a script of yours too |
| `test <placewright.toml, place or package>` | Runs the [Lunit tests](#run-your-tests) of a roblox-ts game |
| `dev <project or place>` | [Plays your game while you write it](#play-while-you-write): in a window, started again each time you save |
| `import <place> <folder>` | Writes a place file out as [a folder of text files](#keep-a-place-as-a-folder) |
| `export <project> <file>` | Writes such a folder as [one place file](#make-a-place-file-from-a-folder) |
| `merge-file <common> <ours> <theirs>` | Joins two people's changes to one world file. [Git can run it for you](#merge-worlds-in-git) |
| `serve <folder>` | Serves a folder over HTTP on this machine alone |

`<place>` is a `.rbxl` or `.rbxlx` file, or a [Rojo project](project-file.md#a-place-that-is-a-folder): its `.project.json` or its folder. A project that a `placewright.toml` beside or above it gives a [`world`](project-file.md#code-in-a-folder-world-in-a-place-file) is opened over that.

`build` ends with a line for each thing it `made` and each it `skipped`, with why.

Assets are downloaded in the [wizard](wizard.md) alone. The command uses the files already in the [assets folder](assets.md#where-the-files-are).

A game that sells things needs the payment provider's secret, which is never in the project file. `check` and `build` read it from the environment, as `PLACEWRIGHT_PAYPAL_SECRET` and, for a hosted game that sells through Google Play, `PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT`: the whole text of the key file Google gives you.

## Run your tests

If your game is written in [roblox-ts](https://roblox-ts.com) and has tests for [Lunit](https://github.com/brandondkong/lunit), run them without Studio:

```sh
npx rbxtsc              # compile first
placewright-cli test    # in the folder of your placewright.toml or default.project.json
```

It loads your place, starts its scripts, has one player join, and runs every class in a module named `*.test` or `*.spec`. You see how each test ended, what it printed, and the file and line of each failure. The line is that of the compiled Luau; the TypeScript file is named beside it.

A package with no place of its own is tested by its `package.json`.

| Flag of `test` | Does |
|---|---|
| `--filter <text>` | Runs the tests whose name, `Class.method`, has this in it. Give it again for more |
| `--test <Class.method>` | Runs this test |
| `--tag <tag>`, `--exclude-tag <tag>` | Runs the tests with a tag, or without it |
| `--list` | Names the tests and runs none |
| `--bail` | Stops at the first test that fails |
| `--test-timeout <seconds>` | How long a test may take, in the game's time. 30 unless you say otherwise. One that takes longer fails, and the others still run |
| `--size 1280x720` | The size of the player's screen |
| `--junit <file>` | Also writes the results as XML for a build server |
| `--json` | Writes a line of JSON for each result, for another program |
| `--place <id>` | Tests this place of your `placewright.toml`, and not the start place |

It ends with exit code 0 if all passed, 1 if a test failed or a test file did not load, and 2 if nothing could be tested.

Waiting costs no time: a test that waits 5 seconds is over at once. Data stores are empty at the start and kept in memory.

## See one piece of your interface

If your game has stories for the [UI Labs](https://ui-labs.luau.page) plugin, see them without Studio:

```sh
placewright-cli stories    # in the folder of your placewright.toml or default.project.json
```

A window opens with your stories on the left, the one you choose at three screen sizes, and its controls beside it. Save a file it is made of, and it is shown again with the change. The controls stay as you set them.

A story is a module whose name ends in `.story`. React, Roact, Fusion, Vide, Iris and plain stories work as they are, and so do storybooks. Click a picture to use it with the mouse and the keyboard, and press Escape to leave it.

Your game's own scripts do not run, and only the interface is drawn: no world is behind it. If your game is written in roblox-ts, keep `npx rbxtsc -w` running beside it.

| Flag of `stories` | Does |
|---|---|
| `<story>` | Shows this story first: `placewright-cli stories window` shows `window.story` |
| `--size 1280x720` | Shows it at this size. Give it again for more |
| `--set <control>=<value>` | Sets a control: `--set Title=Shop`, `--set Colour=#ff8800`. One in a group is `Group.Name` |
| `--list` | Names the stories and opens no window |
| `--screenshot <folder>` | Writes a picture of the story at each size, and opens no window. With no story named, it does so for all of them. It ends with exit code 1 if one went wrong |
| `--place <id>` | Takes the stories of this place of your `placewright.toml`, and not the start place |

## Play while you write

```sh
placewright-cli dev
```

Run this in the folder of your `placewright.toml`. Your game opens in a window. Save a script, a model or any other file it is made of, and it starts again with the change, in about a second for a small place. Closing the window, or Ctrl-C, ends it.

- Name another `placewright.toml`, a [Rojo project](project-file.md#a-place-that-is-a-folder) or a place file after `dev` to play that. `--place <id>` plays another place of your game than the start place.
- An error in a script names the file and line to open.
- If a file cannot be read, such as a `.project.json` with a comma missing, `dev` says where, and the game you have open runs on until you put it right.
- Each start is a new game. What your scripts saved with `DataStoreService` is kept.

In the game's folder `dev` makes `.placewright/`, which is for this computer alone and which git ignores. Through a file in it, [our VS Code extension](vscode.md) shows the errors of the game, starts it again and [stops its scripts at breakpoints](vscode.md#stop-at-a-breakpoint).

What comes after `--` goes to the player, such as `placewright-cli dev -- --size 800x600`.

### Look inside the running game

Press **F8** in the game's window to open the inspector.

- **Tree** shows every instance on the server and on your client. What is on one side only, or differs, is marked. Type in the box to search.
- **Choose an instance** to see its properties and attributes as the server has them and as the client has them, and the file it came from.
- **Remotes** lists the remote events and functions as they pass, with their arguments.
- **Pause** stops the game on both sides. **Step** moves it on by one simulation step.

The inspector is only there when you play with `dev`. The games you build do not have it, so your players cannot open it.

### Play as several players

```sh
placewright-cli dev --clients 2 --lag 80
```

This opens a window for each player, up to 8, with a real server between them. `--lag` adds that many milliseconds to the way to the server and back, and also works for one player.

- Teleports go to the other places of your `placewright.toml`. Each place needs its `id`.
- Closing a window is that player leaving. Closing the last one ends the command.
- Saving a file starts all of them again.
- Each line of output says which player or server it is from.

### With roblox-ts

If your project has a `tsconfig.json` and its `package.json` lists `roblox-ts`, `dev` runs its compiler too, so one command takes you from a saved `.ts` file to the running game. You need [Node.js](https://nodejs.org), and to have run `npm install`.

The compiler is a program from the project's own folder, so the first time, `dev` asks whether you trust that folder. **Say yes only if you trust whoever made it:** such a program can do anything on your computer. `--trust` says yes without being asked.

An error names your `.ts` file, with the compiled Luau file and its line after it. roblox-ts keeps no record of which line became which, so the line in the `.ts` file is given only where it is clear.

If you start the compiler yourself, add `--no-compile`.

## Write a source map

```sh
placewright-cli sourcemap --include-non-scripts --output sourcemap.json
```

This writes which file each script of your game came from, in the form `rojo sourcemap` has, for the Luau language server to complete by. [Our VS Code extension](vscode.md#completion-of-what-is-in-your-game) does it for you. Without `--include-non-scripts` only the scripts and what they are in are written, and without `--output` it is printed. `--place <id>` takes another place than the start place.

## Keep a place as a folder

```sh
placewright-cli import "My Game.rbxl" my-game
```

This writes the place out as a project folder in the format of [Rojo](https://rojo.space/docs/v7/), so that it can be kept in git. Your scripts are `.luau` files, mostly in `src`. Your models and parts are `.model.json` files in `world`, one for each model. Terrain, and models with unions, are `.rbxm` files. The place file is not changed.

The folder must be new or empty.

| Flag of `import` | Does |
|---|---|
| `--list` | Names the files it would write, and writes nothing |
| `--over` | Writes over what is in the folder. It removes no file, and names those in `src` and `world` that are not from this place |
| `--group-loose-parts` | Puts the parts that are directly in Workspace in one model called `Parts`. Each has a file of its own otherwise. Your scripts must then look for them there |

Two things in a folder on your disk cannot have one name. So the second `Coin` is called `Coin~2` there, and a `.project.json` file says that its name in the game is `Coin`.

### Make a place file from a folder

```sh
placewright-cli export my-game/default.project.json "My Game.rbxl"
```

This writes the folder as one place file, to open in Roblox Studio. End the name in `.rbxl`, or in `.rbxlx` for a file in XML. It writes over a file of that name.

You can give your `placewright.toml` in place of the `.project.json` file. It then writes the start place, or the one you name by its id with `--place <id>`. Files that you name [by their path](assets.md#use-your-files-on-roblox) and have uploaded are named by their ids there.

A folder that takes its [`world`](project-file.md#code-in-a-folder-world-in-a-place-file) from a place file is written with that world. `export` does not write over that place file: give another name.

It warns you of what a `.rbxl` file has no room for, such as the `CurrentCamera` of a `ViewportFrame`. A `.rbxlx` file keeps it.

## Merge worlds in git

Git merges text by lines. In a world file, two people who change one part in different ways then get a conflict, though their changes fit together. `placewright-cli merge-file` joins the files part by part and property by property instead, and terrain by area. Git can run it for you.

Put these lines in a file called `.gitattributes` at the top of your repository, and commit it:

```
*.model.json    merge=placewright
*.meta.json     merge=placewright
*.project.json  merge=placewright
*.rbxm          merge=placewright
*.rbxmx         merge=placewright
```

Then run these two lines once on each computer, as git takes a command only from a computer's own settings:

```sh
git config --global merge.placewright.name "PlaceWright"
git config --global merge.placewright.driver "placewright-cli merge-file --path %P %O %A %B"
```

`placewright-cli` must be on your `PATH`. If it is not, write its full path there, with `/` between the folders.

`git merge`, `git pull` and `git rebase` now use it. Where both sides changed the same thing, such as where one part stands, git reports a conflict and you read what clashes:

```
placewright: `world/Bridge.model.json` is not joined, and ours is as it was. Both changed:
  Bridge.Deck (Part): CFrame is at 7, 9, 0 in ours and at 0, 1, 0 in theirs, and was at 0, 5, 0
```

The file then holds your version alone, **with no conflict marks in it**: nothing of theirs is in it yet. Put in by hand what you want of theirs, or take their whole file with `git checkout --theirs <file>`. Then run `git add <file>`. In a rebase, "ours" is the branch you rebase onto.

- It may also tell you where two people's terrain meets, so that you can look for a step in the ground there.
- A merge made on a hosting site's page, such as GitHub's, does not use it. Merge on your computer and push.
- Scripts are merged by git as before.
- A `.rbxmx` file that Studio saved is written anew when both sides changed it, so git may show more changed lines than anyone changed.

To join three files yourself, name the one both began from, yours and theirs. The result is written over yours:

```sh
placewright-cli merge-file before.rbxm mine.rbxm theirs.rbxm
```

## Upload to Google Play

For builds that run by themselves. The app must be in Google Play already, with [its first file uploaded by hand](android.md#publish-on-google-play).

```sh
placewright-cli build placewright.toml --free-number --key key.json
placewright-cli upload placewright.toml --key key.json --notes "Faster cars"
```

The key is the JSON file of [the account with Admin on your app](purchases.md#the-keys). In place of `--key` you can set `PLACEWRIGHT_GOOGLE_PLAY_UPLOAD_KEY` to the file's text or its path. Keep it out of your repository.

| Flag of `upload` | Does |
|---|---|
| `--notes <text>` | What is new, which players read. 500 characters at most |
| `--public` | Releases to **every player**, and not to your testers. Only for a game that is public already |
| `--public --part 10` | To 10 in 100 players at first. Run it again without `--part` for the others |
| `--anew` | Sends it even while Google looks at an earlier change. Google then begins again |
| `--out`, `--runtimes` | As for `build` |

## Make the page in Google Play

```sh
placewright-cli store-page placewright.toml
```

This makes what your [page in Google Play](android.md#your-games-page) needs and does not have yet: screenshots from your game, an icon, a banner and a privacy policy, in the folder `store-page`. Look at them, and replace what you do not like. It also says what is still missing in [`[store-page]`](project-file.md#store-page).

Then send it, and look it over in the Play Console:

```sh
placewright-cli store-page placewright.toml --send --key key.json
```

| Flag | Does |
|---|---|
| `--send` | Puts the page in Google Play, in each of your apps. What is there already is not sent again |
| `--replace` | Lets it take the place of what you put there by hand in Play Console |
| `--anew` | As for `upload` |

## Cancel the single-player game's subscriptions

```sh
placewright-cli cancel-subscriptions placewright.toml
```

Before you [close the game or take its relay down](purchases.md#closing-your-game): says how many subscriptions begun in the single-player game may still be charged for, and with `--yes` cancels them all at PayPal. Give your app's secret in the environment variable `PLACEWRIGHT_PAYPAL_SECRET`. A hosted game's are cancelled by its server, below.

## The server's commands

The server you build is a program of its own, `placewright-server.exe` or `placewright-server-linux`. Started with nothing after its name, it does what `server.toml` beside it says. You rarely need more than these:

| Command | Does |
|---|---|
| `admin set-password` | Sets the user name and password of the [admin panel](admin-panel.md), new or forgotten |
| `admin allow-any-address` | Lets the panel be used from any address again |
| `subscriptions cancel-all` | Says how many [subscriptions](purchases.md#closing-your-game) your players have, and with `--yes` cancels them all |
| `run` | Serves the game on one machine, with the settings in `server.toml` |
| `coordinator`, `agent` | The two parts of a game on [several machines](hosting.md#several-machines) |
| `help` | Lists every command and flag |

`admin` and `subscriptions` look for `server.toml` beside the program. `--config <file>` names another, and `--save <folder>` names the save folder itself.

A flag after `run` or `coordinator` wins over the same setting in `server.toml`. These are the admin panel's:

| Flag | In `server.toml` | What it is |
|---|---|---|
| `--admin-listen <ip:port>` | `admin-listen` | Where the panel listens. `127.0.0.1:50443` without it |
| `--admin-origin <origin>` | `admin-origin` | The address you open it at, when [a proxy](admin-panel.md#behind-a-proxy) stands before it |
| `--no-admin-panel` | `admin-panel = false` | No panel, whatever password is set |
| `--data-url <url>` | `data-url` | For `coordinator`: the database every host shares, so that the panel can show saved data and purchases |
