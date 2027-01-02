# The editor's assets

Part of the [headless core design](../core-design.md): the editor's **Assets** panel, and its window for uploading them to Roblox. What an asset is and how one is renamed is in [assets by path](project-assets.md), what an upload does in [uploading](asset-uploads.md), and why it is so in [the editor's plan](../editor.md#assets-and-roblox).

**Proposed:** all of this but what those docs have decided.

| Part | What it is |
|---|---|
| `assets/mod.rs` | `Assets`, which `State` holds: what was found, what is looked for, which is chosen |
| `assets/helper.rs` | The thread that reads the files and the places, adds, renames and exports |
| `assets/pictures.rs` | The small pictures |
| `assets/renaming.rs` | The questions round a rename |
| `assets/uploading.rs` | The keys, what is ticked, and the upload under way |
| `built_in/assets.rs` | The panel, the menu, and the field of a property that names an asset |
| `screens/uploading.rs` | The upload window |

## On a thread of its own

A project has one `Helper`, which does one `Wish` after another and tells its `News`; `Editor::tick` takes them. Nothing of a file is read on the window's thread.

- **What others change is seen:** the assets folder, the project file and the record of uploads are looked at every second, or every 20 times as long as the looking takes. While nobody looks at the assets no more is done than that, and no place is read for them.
- **The files come first, and what uses them after,** as that takes reading the places. A place is read again only when one of its files is another.
- **The world is drawn with the new file** once one is another: the stage reads the project's assets again and shows the old ones until they have come.
- **Half the machine's threads at most** read files.

With 4,000 images, 60 of them of 2048 pixels, the list, the uses and the pictures in sight are there after 1.2 s, and the longest the window's thread is held in one picture is 2.3 ms, in a debug build on the owner's machine.

## The panel

It is a tab behind the output. It finds by name, and lists all, one kind, those used nowhere or those that are missing. The details of the chosen one are beside the list: its type and size, what is wrong with it, its path, and what uses it, each place with its line. Where the project has uploaded anything, they say how it stands there too; who never does sees nothing of it.

- **What is used nowhere** is what neither a place nor the project file names. As a script may put its path together, it is [packed all the same](project-assets.md#which-files-have-one), and the details say so. Nothing is deleted from here: that is done in the folder, which **Show file** opens.
- **The engine's own originals are not listed,** nor a number that may be no asset.
- **The pictures** are 128 pixels a side, made two at a time, the newest asked for first, and 256 are kept. A picture's place on the graphics card is used again for another, as the renderer keeps what it was given.

## Adding

Files that are dropped on the window, or chosen with **Add…**, are copied into the assets folder by `assets::add`, each in the folder of its kind: `images/`, `sounds/`, `meshes/`, `fonts/`, `videos/` or `models/`. What was dropped stays where it was. A name that is taken by another file gets a number, and a file that is there already is used as it is. A project, a place or a folder that is dropped is opened, as it is with no project open.

## Giving one to a property

A property that names an image, a sound, a mesh, an animation or a video has a button before its box. It brings the panel to the front with that kind alone, and the next one clicked is given to what was selected; Esc stops. It is one step to undo. The box takes a path as any other does, and the details copy one for a script.

## Renaming

Another path typed in the details renames the asset. The place is saved first, and if not all of it can be, nothing is renamed.

- **What it changes is shown first:** the new path, each file that names it and how often, and each line to look at by hand. Nothing is written until the person says so.
- **All of it or none:** see [renaming](project-assets.md#renaming). One that was cut short, as by a power cut, is asked about when the project is next opened, and finished.
- **The place is read again** if its files were changed. The camera and the selection stay, and what was done before cannot be undone, which the question says.

## The upload window

**Assets > Upload to Roblox…** opens it, and nothing else in the editor speaks of it until something was uploaded.

- **Who is to own them** is whom the project has uploaded to, where that is one, or is typed.
- **The key** is typed in a box that shows dots, to a screen reader too, and goes to [the wizard's store](asset-uploads.md#the-library) on a thread. The window says where that is, and that it is sent to Roblox alone. It is in no project file, preference, message or line of the output. Only its name and, for a long one, its last four characters are shown.
- **What is sent** is listed before the button that sends it. Those the game uses are ticked. One that was refused, or that may be there, is not: it is sent again once it is ticked, or its id is given.
- **As it runs** it says how many are there and which is being sent. **Stop** lets what is being sent arrive and sends no more. How it ended is in the window and the output. Another project can be opened meanwhile.
- **Closing the editor** stops it first and waits for the file on its way. Closing a second time does not wait.
- **The place with the ids in it** is exported from there, after it is saved, with the chosen owner's ids. What was left is in the output.

`Means` is what it works with: the store, the service and the pace. `main.rs` gives it the person's own, but not with `--hidden` or `--picture`, so a check that runs by itself can neither read a key nor send anything. The tests give it a stand-in for the service and a store in a folder of their own.

A preference that uploads what is added is not built.
