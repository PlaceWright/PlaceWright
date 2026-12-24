# PlaceWright

**A Roblox-compatible game engine.**

PlaceWright loads your place files (`.rbxl` or `.rbxlx`, saved from Studio or built with Rojo) and runs their Luau scripts unchanged on an engine of its own, written in Rust. What comes out is a standalone game that you own and host. It builds a single-player game for Windows, or a client for players plus server files you run on your own machines, and a browser client served by that server.

Keep the tools you already use: Studio, Rojo, roblox-ts or your own editor. If it builds to a place file, PlaceWright can load it.

Not affiliated with Roblox Corporation.

## Status

In development: there is no stable release, and the engine covers only part of the Roblox API so far. What works today:

- **A single-player game** for Windows: an exe and its game pack, which plays your place with its scripts, physics and a character.
- **A client and a self-hosted server:** the client for players on Windows, and the server for Windows or Linux, on one machine or spread over several.
- **A browser client**, served by your server.
- **The wizard**, a window that makes all of these with no command typed, and **the command**, `placewright-cli`, for terminals and scripts.

## Install

Download the latest build from the [Releases](https://github.com/PlaceWright/PlaceWright/releases) page. It runs on Windows 10 or 11, 64-bit.

- **The installer**, `PlaceWright-<version>-setup.exe`, installs for you alone, needing no administrator, into `%LOCALAPPDATA%\Programs\PlaceWright`. It adds PlaceWright to the Start menu and that folder to your `PATH`, so `placewright-cli` works in a new terminal. Uninstall it from Settings, Apps.
- **The zip**, `PlaceWright-<version>-windows-x86_64.zip`, holds the same folder. Unpack it anywhere and run `PlaceWright.exe` from it. Keep the `runtimes` folder beside the two programs: the games are built from it.

The builds are not signed yet, so Windows SmartScreen may say it protected your PC the first time. Choose **More info**, then **Run anyway**.

## Quick start with the wizard

Open **PlaceWright** from the Start menu (or `PlaceWright.exe` in the zip's folder). Its seven steps:

1. **Project:** start a new project, or open a `placewright.toml` made earlier.
2. **Places:** add your place files, by the button or by dropping them on the window. Each one is checked and shows what it holds; choose the start place.
3. **Assets:** see the images, sounds and other assets your places name. Download your own with your API key, or give their files yourself; PNG images and WAV sounds are used in the game so far.
4. **Options:** hide the core menu, the one the button at the game's top left opens, or have the game start in a window rather than fullscreen.
5. **Outputs:** the single-player game, and for a hosted game the client, the server and the browser client. For a hosted game, say where players join, as `https://play.example.com:50000`.
6. **Game:** its name, an icon (a square PNG), a version, and where saves are kept.
7. **Build:** saves the project file and builds, then opens the output folder.

![The wizard's Outputs step](docs/wizard-outputs.png)

## The command line

`placewright-cli` does what the wizard does, from a project file. Write `placewright.toml` beside your place file:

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

`check` also takes a place file alone. `build --out <folder>` writes the outputs elsewhere. Every field of the project file is in [the packager's doc](.claude/docs/packager.md#the-project-file).

## What you get

`build/` holds one folder for each output, each also zipped beside it:

| Folder | What it is | What to do with it |
|---|---|---|
| `single-player/` | The game's exe and its pack | Give it to players: they unpack it and open the exe |
| `client/` | The client's exe, its pack and `join.toml`, which says where to join | Give it to players of your hosted game: opening the exe joins your server |
| `server/` | The server for Windows, `placewright-server.exe`, and for Linux, `placewright-server-linux`; the server pack; the game key; `server.toml`; with the browser client, `web/` | Copy it to the server machine and start the server there. Its zip holds the game key's private half: keep it to yourself |

On the server machine, open `placewright-server.exe` on Windows, or run `./placewright-server-linux run` in the folder on Linux. `server.toml` holds its settings, made from your project; fill in its ports for a firewall, and a certificate for browser players. [Hosting](.claude/docs/hosting.md) covers the ports, the firewall, the game key and spreading the servers over several machines.

The project's `game-key` folder holds the key that ties your client to your server. Keep it with the project: every later build reuses it, and a new key means players need the new client.

## Building from source

You need [Rust](https://rustup.rs) (the version in `rust-toolchain.toml` is installed for you), Git and, on Windows, the Visual Studio C++ build tools. The browser client also needs the [WASI SDK](https://github.com/WebAssembly/wasi-sdk) in `WASI_SDK_PATH`; see `scripts/wasm-env.sh`.

```sh
cargo run -p placewright-wizard              # the wizard
cargo run -p placewright-cli -- help         # the command
bash scripts/check.sh                        # what CI runs: format, lint, build, tests
bash scripts/release.sh                      # the release folder and zip, in target/release/dist
```

`scripts/release.sh` also makes the installer when [Inno Setup](https://jrsoftware.org/isinfo.php) 6 is installed; [the release doc](.claude/docs/release.md) says what it lays out. The design starts at the [project overview](.claude/docs/project-overview.md) and the [roadmap](.claude/docs/roadmap.md).

## Not supported yet

- Assets other than the default ones: images, meshes and sounds your place names by id are reported and left out, and nothing is downloaded.
- Much of the engine API: text and GUIs are not drawn, and many services are missing.
- Players log in as guests only.
- macOS, and Linux players: the client and single-player game are for Windows; Linux runs the server.
- Signed builds: see the [code signing policy](#code-signing-policy).

## Licence

PlaceWright is licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT), at your option. That covers the runtime inside every game you build with it: you may ship those games on any terms you like. Unless you say otherwise, anything you contribute is licensed the same way.

## Code signing policy

The builds are not signed yet. Once they are: free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers:** the [members](https://github.com/orgs/PlaceWright/people) of the PlaceWright organisation on GitHub.
- **Approvers:** its [owners](https://github.com/orgs/PlaceWright/people?query=role%3Aowner).
- Every signed release is built by the [release workflow](.github/workflows/release.yml) on GitHub's own runners from a tagged commit of this repository, and each signing is approved by a person.

**Privacy policy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. A game you build talks only to the server its developer points it at.

## Clean room

PlaceWright is written only from public documentation, the public API dump, observed behaviour and the reflection database bundled with `rbx-dom`. It holds no leaked, decompiled or reverse-engineered code, and none of Roblox's own scripts, avatars or assets: the images, rig and animations it ships are its own.
