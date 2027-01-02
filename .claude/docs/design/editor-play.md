# Owners and playing in the editor

Part of the [headless core design](../core-design.md): who owns what is in a place, `crates/editor/src/owners.rs`, and playing it, `playing.rs`. What both are for is in [editor.md](../editor.md#who-owns-an-instance). **Proposed:** every choice here that it leaves open, each with its reason.

## Who owns an instance

`Document::owner(id)` tells it from the instance's `Source`, which the reader of project folders gives each.

| Owner | What |
|---|---|
| `Code` | A script, and what is in a code folder. A script inside a `.rbxm` or `.rbxmx` file is that file's, as no other program can open it there |
| `PlaceFile` | All of a place that is a place file, and of a place with `world` what that file holds |
| `Editor` | All else, with its file, or none for what is new and not saved yet |

- **A code folder** is a folder on disk, in the tree as a `Folder` or as the script it becomes, with a script right in it. A model file in one is the editor's still: VS Code has no good way to change it. In `Workspace` no folder is one, since there a script is a part of what was built.
- **Code is refused in one spot.** `Document::edit` looks at what an edit changed once it is done, and takes all of it back if a property, an attribute or a tag of code is among it, saying which file has it. So no tool or plugin needs to know. What is new is left alone until it is saved, as it has no file to be opened.
- **Its name, its place in the tree and deleting it are done here.** They move, rename and remove its files, which the tree shows best.
- **The explorer marks** what is not changed here, or is in no file: code, a place file and the running game, each with a small picture at the end of the row. What the editor writes has none, as it is nearly everything.
- **Open in VS Code** is a `vscode://file/` address given to the system, with the line where one is meant. VS Code opens it in the window used last.

## Playing

| Step | Where |
|---|---|
| The tree is [copied](#the-copy), a few milliseconds a turn. Until it is done nothing can be changed | The window's thread |
| The copy is written to a folder that only the user may look into, and `placewright-cli dev` is started with it | A thread |
| The game connects, and tells its tree | [`placewright-running`](#between-the-game-and-the-editor) |
| The game's tree takes the place's stead: explorer, properties and view show it, and every tool works on it | `State::document` |
| Stop shows the place again, with its selection, its camera and its steps to take back as they were | `Playing::aside` |

- **F5 plays and Shift+F5 stops,** as in Studio. The view has an edge in the accent colour while it shows the game.
- **The game has a window of its own,** the dev runner's, with the [inspector](dev-runner.md#the-inspector). Closing that window stops too. What it prints is in the Output.
- **A script that is saved starts the game again,** as with `dev`, and the tree is then the new game's. Saving the world does not: what is played is the copy.
- **Saving goes on,** by itself and with Ctrl+S, and is always of the place: `State::edited` is that one, whatever is shown.
- **It ends with the editor.** `dev` runs until its input ends, which the system closes with the editor however that ends. Stop lets the game close as its window's button does, on a thread, and the editor waits for that before it quits, 10 seconds at most.
- **Trust** is the dev runner's. Only roblox-ts runs a program out of the folder; where the person has not said that they trust it, a question offers to trust it, or to play what was last compiled.
- **Smooth:** a turn takes in changes for 3 ms at the most. With a place of 1,600 instances the longest turn of the window, in which the trees change places, took 8 ms.

### Keep in project

What a person gave a property in the running game is noted apart from what the game did. **Keep in project** puts those values of what is selected, and of all in it, in the place, as one step called that.

- **Undone at once:** Ctrl+Z right after takes it back, with the game still running, and after Stop it is the last step.
- **Only values are kept.** What was made, moved to another parent or deleted in the running game is not: a game makes and removes things by itself, and the two cannot be told apart surely enough to write a file by.
- **Refused, in words:** what a script, the engine or a person made in the game, code, what is in a place file, and a value that names something that is in the game alone.

### What is not shown

The tree is the server's. What only the player's side has, as the interface in `PlayerGui`, is in the inspector. Terrain that scripts change is not drawn anew in the view. Data modules, `.json`, `.toml`, `.csv` and `.txt`, are played as they were when Play was pressed.

## The copy

`placewright_project::Copying` writes a place as it stands in the editor: where each instance came from, its unions' meshes, and the tree as the frames that replication uses, each instance with its number in the editor. `dev --tree <file>` plays it in the stead of the place it is of. The text of a script that has a file is read from that each time, so that a saved script is played.

## Between the game and the editor

`placewright-running` has both ends. The editor listens on `127.0.0.1` and writes the address and a secret of 32 random bytes to a file in the same folder; `placewright-dev-player --editor <file>` connects with it.

- **`Telling`,** beside the server, sends the whole tree and then what changed, every 100 ms, and waits until the last was taken in. With each new instance goes its origin: its number in the copy, the script and the line that made it or what it is in, or a person's hand.
- **`Watching`,** in the editor, keeps a tree by that. Any change a person makes in the tree is sent, undo too, so the tools are the same as for a place. What the game says of something it had not yet heard was changed is passed over.
- **The maker** is noted by `Instance.new` and `Clone`, once `Runtime::note_makers` asks for it. Nothing in a built game does.
- **A built game has none of it:** `crates/dev/tests/inspector_guard.rs` lets only the editor and `placewright-inspect` depend on the crate.

## Testing it

`crates/editor/tests/all/playing.rs` plays with the real `dev` and a hidden window, which has to be built first: `cargo build -p placewright-cli -p placewright-inspect`. `scripts/check.sh` builds all of them.
