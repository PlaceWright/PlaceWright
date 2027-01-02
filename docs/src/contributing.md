# Contributing

Outside contributions are welcome: bug reports, places that do not run as they should, fixes, missing features and better docs.

## Report a problem

Open an [issue](https://github.com/PlaceWright/PlaceWright/issues). It helps most to say:

- what you did, what you expected Roblox to do, and what PlaceWright did;
- the version, and whether it was the single-player game, the client or the browser;
- the smallest place or script that shows it. Attach only what you may share, as the issue is public.

For a question, or to talk an idea over first, [join the Discord server](https://discord.gg/bHky4EwvVD).

## Find something to work on

- [What works](what-works.md) is the short account of what is built. The [feature list](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/features/index.md) goes feature by feature, and the [known gaps](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/design/known-gaps.md) lists what is missing.
- A small fix can go straight to a pull request. For a new feature or a large change, open an issue first, so that nobody's work is wasted.

## Set up your system

You need 64-bit Windows or Linux.

### 1. Install the tools

| Tool | For |
|---|---|
| [Git](https://git-scm.com) | The source. On Windows it brings Git Bash, which the scripts run in |
| [Rust](https://rustup.rs) | Everything. The right version is installed the first time you run `cargo` in the repository |
| Visual Studio C++ build tools (Windows) | Linking, and compiling Luau. Choose **Desktop development with C++** in the installer |
| A C++ compiler and the ALSA and udev headers (Linux) | The same, and the player's sound and gamepads |
| [Python 3](https://www.python.org) | The checks of the docs, which are skipped without it |
| [Node](https://nodejs.org) 22.2 or later, with npm | The tests of the purchase relay and of the VS Code extension, which are skipped without it |

On Debian and Ubuntu:

```sh
sudo apt-get install build-essential libasound2-dev libudev-dev python3
```

Then install the test runner:

```sh
cargo install cargo-nextest --locked
```

### 2. Get the source and play a place

[Fork the repository](https://github.com/PlaceWright/PlaceWright/fork) and clone your fork, with your GitHub name in place of `YOUR-NAME`:

```sh
git clone https://github.com/YOUR-NAME/PlaceWright
cd PlaceWright
cargo run -p placewright-player -- fixtures/places/01-baseplate/Baseplate.rbxlx
```

The first build compiles everything and takes a while; later ones compile only what changed. A window opens with a character standing on the Baseplate. Any `.rbxl` or `.rbxlx` file or Rojo project of yours can go in its place, and `fixtures/places/` has one for most features. Add `--release` after `cargo run` for a player that runs at full speed.

`cargo run -p placewright-editor` opens the editor, which works on projects: folders with a `placewright.toml`. Give it a `.rbxl` or `.rbxlx` file or a Rojo project and it asks where the project is to be, and makes one; the place file itself is never changed. It saves what is changed by itself, in the project's own text files; **File > Save by itself** turns that off. Images and sounds that you drop on it are added to the project, as in [its assets panel](assets.md#in-the-editor).

F5 plays the place as it stands in the editor, saved or not, and Shift+F5 stops. It needs two more programs beside the editor: `cargo build -p placewright-cli -p placewright-inspect`. While the game runs, the explorer and the view show the running game, and what you change there goes with it, unless you press **Keep in project**. Scripts are changed in VS Code: select one and press **Open in VS Code**.

### 3. Run the checks

On Windows, in Git Bash:

```sh
bash scripts/check.sh --quick
```

If it passes on a fresh clone, you are ready.

### The browser client

Only work on the browser client needs this. Download [WASI SDK 34](https://github.com/WebAssembly/wasi-sdk/releases/tag/wasi-sdk-34) and unpack it into `tools/` in the repository, or set `WASI_SDK_PATH` to where it is. Then this builds the client, serves a place on your machine and opens it in your browser:

```sh
cargo web fixtures/places/01-baseplate/Baseplate.rbxlx
```

## Find your way around

| Folder | Holds |
|---|---|
| `crates/` | The engine, the player, the server, the wizard, the editor and the command, each a Rust crate |
| `fixtures/places/` | The places that tests read |
| `docs/` | This site |
| `.claude/docs/` | How the engine is designed |

Start with the [project overview](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/project-overview.md). The [design index](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/core-design.md) then says which file to read for the part you are changing, and what each crate is for. [AGENTS.md](https://github.com/PlaceWright/PlaceWright/blob/main/AGENTS.md) has the project's rules; coding agents read it too.

## The rules that matter most

- **Clean room.** Work only from public documentation, the public API dump, what you see Roblox do, and the reflection database bundled with `rbx-dom`. Never use leaked, decompiled or reverse-engineered Roblox code.
- **Nothing of Roblox's.** Add no Roblox scripts, avatars, default assets or marketplace items, and none of its branding.
- **Do as Roblox does.** Where a choice is open, match its documented or observed behaviour, or say why not.
- **Places are XML.** Save a place for a test as `.rbxlx`, in `fixtures/places/`. Binary `.rbxl` files are not taken.

## Send a pull request

1. Make a branch, and keep it to one change.
2. Add a test that fails without the change, where one can be written.
3. If the change alters what a developer or a player sees, change this site too.
4. Run the checks:

   ```sh
   bash scripts/check.sh              # code: format, lint and every test
   python scripts/check-links.py      # docs alone: this is enough (python3 on Linux)
   ```

5. Open the pull request against `main`. Say what was wrong or missing, what the change does and how you tried it. A picture helps when it changes what is drawn.

GitHub then runs the checks on Windows and Linux. Those machines have no graphics card, so a test can pass on yours and fail there.

Unless you say otherwise, what you contribute is licensed as PlaceWright is, under [MIT or Apache-2.0](licence.md).
