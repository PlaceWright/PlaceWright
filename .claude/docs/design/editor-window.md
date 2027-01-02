# The editor's window

Part of the [headless core design](../core-design.md): `crates/editor`, the program `placewright-editor`. What the whole editor is to be is in [editor.md](../editor.md).

```sh
cargo run -p placewright-editor                 # a first screen: open a project, make one, or one opened lately
cargo run -p placewright-editor -- <path>       # a project's folder, a Rojo project, or a .rbxl or .rbxlx
```

It shows a place's world, its tree and its properties, and runs no script itself: [Play](editor-play.md) has the dev runner do that. A project is changed in it, and [of anything else one is made](#opening) first. How a place is changed is in [changing a place](editor-changes.md). A debug build is quick enough to work in: a window of 1920 by 1080 over the terrain, the meshes or the driving place takes 2 to 3 ms of the processor for each picture, since the workspace's profile optimises the libraries and our heavy crates in every build.

For a check that runs by itself, `--hidden` never shows the window and leaves the person's preferences alone, `--picture <file.png>` writes the window's picture once all of it has come and closes, and with either of them a place is looked at as it is, nothing is asked, and no key can be read and nothing uploaded. `--gpu software` draws with no graphics card.

## Opening

What opens what is in [editor.md](../editor.md#opening-a-project). `State::open(path)` does it for the dialog, a dropped file and the command line alike: `placewright_project::game::look_at` tells what the path is of, and a project is opened at once. For anything else `State::making` holds the question, which `screens/making.rs` draws, and the answer is done by [`game`](project-folders.md#a-games-folder).

- `State::look(path)` opens a place as it is, with no project: for the tests and for a check that runs by itself. It is never saved.
- A project of several places opens at its start place, unless one of them was given.
- A place file that a project lists is shown, and **Bring into the project** makes it a folder there. One whose `world` is a place file is shown too, and cannot be brought in yet.
- What is opened lately is listed by the projects' folders.

## One device

The window is `winit`'s and its layout `egui`'s, and the engine's renderer draws both it and the world. `eframe` is not used, as the wizard does: it draws with its own version of `wgpu`, which cannot share a device with ours. `egui`'s triangles are given to the renderer as its overlay, and the world is [the picture as part of a window](rendering.md).

The world is drawn from the tree with no client: `placewright-view`'s `Scenery` reads the tree into a frame as it does for a player, so the two pictures are the same. `StarterGui` is shown as a player would be given it, until it is switched off. Assets are read from the place's project on a thread, and the window answers meanwhile.

The window opens maximised. It rests when nothing happens. It draws again for input, for what is still to come, and for what moves by itself: water, clouds, particles. It does so behind other windows too, and only minimised does it stand still. All the input that has come goes into one picture, but a picture waits no more than 4 ms for more: a fast mouse sends it without end, and `winit` calls `about_to_wait` only when there is none. While the mouse turns the camera each refresh of the display is drawn, as the mouse keeps another pace.

It is to stay usable on a busy machine and a slow one, as a game is built and compiled beside it:

- **Clumps.** A busy system hands over the mouse's movement in clumps: one picture gets none of it and the next twice as much, so that a turning camera stops and leaps. `steady.rs` shows what comes over up to 50 ms, for as long as it comes unevenly, and at once otherwise. On two recordings of a real mouse at 1,000 reports a second, the speed of one picture and the next differed by 0.89 and 0.81 of their mean while tests ran beside the editor, and by 0.32 and 0.28 once steadied, for 17 ms of delay; on a machine at rest the delay is 0.5 ms. **Proposed:** its numbers. **To revisit:** the owner finds the camera much smoother with this and seems to have seen one small lag since, whose cause is not known. If it comes back, record the time of each mouse report and of each picture's steps, as the two recordings did, and note what else the machine was doing.
- **Detail.** The world is drawn in as much [detail](rendering.md#quality-levels) as the machine has time for, picked by `Automatic` as for a game. Drawn in software, 1280 by 720 of the driving place goes from 3 pictures a second to 10. Only pictures that follow one another count. What was picked stays while the editor rests, so a slow machine's still picture is coarser too. A hidden run and `--picture` draw all there is.

## How it is laid out in code

| Part | What it is |
|---|---|
| `State` | What the editor is doing: the place, the selection, the explorer, the camera, the output, the preferences. It draws nothing |
| `Registry` | The lists of tools |
| `Editor` | Both of them, and `ui`, which lays the window out |
| `Canvas` | The layout and the world as pixels, with a window or without |
| `shell` | The window itself, the one part no test has |
| `document::open` | The one way in for a place, whatever it is kept as |
| `commands` | [Changing a place](editor-changes.md), and taking changes back |
| `saving` | [Writing the changes](editor-saving.md) to the project's files |
| `assets` | [The project's assets](editor-assets.md), and uploading them |
| `owners`, `playing` | [Who owns an instance](editor-play.md), and playing the place |

What only the window can do, such as the system's dialog to choose a file, `State` asks for with an `Ask`. A dialog is waited for on a thread, one at a time, and the window says that one is coming and goes on being drawn: a busy computer may take seconds to show it.

## The lists

Every tool is an entry in a list of `Registry`: `actions`, `panels`, `buttons`, `menus`, `shortcuts`, `tools` (of the view) and `fields` (of properties). The editor's own are put there in `built_in/` through `Registry::adding(owner)`, which is the way in for anyone. The window draws what the lists hold and nothing else.

- An entry has an id. One that another has is refused, in words that name its owner.
- A button, a menu entry and a shortcut name an action; what it does, whether it can be done and whether it is on are said once, in the action.
- The last field that is for a property shows it, so one added later takes over from ours.
- `remove(owner)` takes all of an owner's entries away.

## Selecting

There is one selection, and the explorer, the view and the properties go by it. A click in the view follows Studio: it selects the outermost model, or with Alt the part, and Ctrl or Shift adds. A locked part is passed through. A drag from where no part is draws a box, and selects each part whose middle is in it.

A mesh and a union are hit where they are drawn, by the triangles the renderer was given (`pick::Surfaces`), and the ground hides what is behind it. Until those have come a mesh is hit as its box. Water is seen through.

Over the tree is the list of the project's places. Choosing another opens it once the changes to this one are saved, and going back finds the camera where it was.

The row that is pointed at or selected has a plus, as in Studio: it lists every class, those used most first, and puts the chosen one in that instance.

The explorer's search takes words, all of which a name must hold, and `is:<class>`. What holds a thing that was found is listed with it. The services that are the engine's own business are left out until asked for.

## Camera

The keys are Studio's: the right button looks about, the middle one moves sideways, the wheel goes ahead and back, W A S D Q E fly, Shift slowly, and F brings the camera to the selection. While the mouse moves the camera the window holds the cursor where it is, hidden, and the camera goes by the mouse's own movement, so that no edge of the screen stops it; where a system refuses that, it goes by the cursor. A hidden window never holds it. It is the [free camera](rendering.md) the player has, and starts at the camera the place was saved with.

## Themes and preferences

`themes/light.toml` and `themes/dark.toml` name every colour, and `theme::Use` lists them by use. A test reads the source and fails on a colour named anywhere else. What a theme may say is in [editor.md](../editor.md#themes).

Preferences are in `preferences.toml`, and a person's themes in `themes/` beside it: in `%APPDATA%\PlaceWright\editor` on Windows, `~/Library/Application Support/PlaceWright/editor` on macOS and `~/.config/PlaceWright/editor` on Linux. The themes folder is looked at twice a second while the editor is open. A preferences file that cannot be read is named with its line and never written over.

**File > Preferences** (Ctrl+,) has a tab for each group of preferences: General, Appearance, View and Building. A group is an entry in the registry's lists, as a panel is, so whoever adds a tool adds its preferences. A number that a person sets is there and never in a menu, which is no place to drag or type one: a menu has what is done, and what is switched on and off.

## Testing it

Tests have an `Editor` and a `Canvas` and no window; what is pressed is found by the name a screen reader is told. Their pictures are in `target/tmp/editor-pictures/`.
