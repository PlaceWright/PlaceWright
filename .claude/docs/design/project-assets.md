# A project's own assets by path

Part of the [headless core design](../core-design.md): an asset named by its file's path in the project, and renaming one with what names it. Why it is so is in [the editor's plan](../editor.md#assets-and-roblox). What the packager makes of each file is in [the packager](../packager.md#the-games-own-assets).

`asset://images/door.png` is the file `assets/images/door.png`, in a property and in a script alike: in a place played from its source, in `run`, in the server and in every output.

## The path

`placewright_core::value::asset` has the rules (`wrong_path`), and all that names or looks for a file goes by them. **Proposed:** these rules.

- **It is the file's name as it is written,** with `/` between its parts and its extension. Nothing in it is decoded: `%20` is those three characters, and a space is a space. The space round the whole text is let pass, and `asset://` is read in any case.
- **The case of its letters counts,** on Windows too, as the game's packs and most servers are not on Windows. Where only the case is wrong, the list of assets says how the file is written. Two files that differ by case alone are warned of.
- **No path leads out of the assets folder.** A path is never joined to the folder: it is looked for in a list of the folder's files. A `.` or `..`, an empty part, a `/` at the start or a `\` names nothing, and a link in the folder is passed over.
- **What not every system can have is refused:** `: * ? " < > |`, control characters, a part that starts or ends with a space or ends with a dot, and the names Windows keeps for devices, such as `aux.png`. A hidden file, whose name starts with a dot, has no path.

A file that cannot be named is told of, with why, by `check` and `assets`.

## Which files have one

Every file of the assets folder and of the folders in it, but for:

- **The folders kept for other references,** `rbxasset`, `rbxgameasset` and `rbxthumb`, and those of [what is known of an asset](../packager.md#what-is-known-of-an-asset), `details`, `bundles`, `outfits` and `users`. A file there stands for what it stands for. A folder of such a name further down is like any other.
- **A file that another has taken the place of,** `<name>.replaced`.

A file in the assets folder itself whose name is an id is the asset of that id, and `asset://123.png` is the same asset as `rbxassetid://123`.

- **Every file the engine can use is in the packs,** named or not, as a script may put its path together. A file of another kind is listed as not used.
- **A file that is missing** is one line in the list of assets and in a build's report, and the game runs without it, as with an id that has no file.
- **A model file** is an animation or an image where it holds one. A whole model is loaded by its id alone, so its file is named for that.
- **An MP4 or MOV with a WebM of the same name beside it** is kept for Roblox and is neither converted nor packed.
- **A font family's JSON** may name its faces by path.

## In a pack

A file is under `ids::named("asset://…")` with an alias for its path, its path's case kept. `Index::resolve` lets the case of the scheme pass.

## Finding paths

In a property, an attribute, a font and a string value, a path is the whole text. In a script:

| Written | Taken as |
|---|---|
| A string that is a path and nothing else, spaces and escapes and all | That file |
| Pieces that are each written out: `FOLDER .. "door" .. ".png"` | That file |
| A piece only known as the game runs | `asset path made as the script runs`, with its line. Nothing is needed of the developer |
| A word of a longer text | That file, up to a space or a mark such as `,` or `)` |

## Renaming

```rust
let plan = naming::rename(&project, "images/door.png", "doors/front.png")?;  // writes nothing
plan.edits.files     // each source file that names it, and how often
plan.edits.left      // where a script may put its path together
plan.apply()?;       // all of it, or none
```

- **What is changed:** scripts, JSON files, `.txt` files and `.rbxm` models, of every place and of the assets folder; the project file, where it names the file, as for its icon; and [the record of uploads](asset-uploads.md#the-record). Only the path's own text in a file is changed, and the rest stays as it is, comments too. A `.rbxm` is written anew.
- **What is not changed:** place files, XML models, TOML, CSV and YAML. A path there is an error that names each, and nothing is renamed, as it would be missing there afterwards.
- **What is kept beside it for Roblox** goes with it: the MP4 or MOV of a WebM, the FBX or glTF of a mesh file.
- **A source file changed since it was read** stops it before anything is written, and a file that has the new path by then is never written over.
- **One that is cut short can be finished.** What is being renamed is noted in `.placewright/renaming` before anything is changed, and the note is gone once all of it is done or undone. `naming::unfinished` finds it, and `finish` does what is left, whatever moment it stopped at. **Proposed.**

`naming::in_tree` turns the paths in a place that is written out, and `naming::in_sources` those in the source files, each by a function the caller gives.

## For the editor's panel

[The panel](editor-assets.md) is made of these:

| To | Call |
|---|---|
| List the assets, what uses each, and the files no asset can be | `assets::of_project(project, reports, seen)` |
| Tell what is used nowhere | An `Asset` with no `uses` that was not `added` |
| Tell of names that cannot be used | `Files::notes()` |
| Add a file | `assets::add(folder, file)`: a copy in the folder of its kind, under a name that is free |
| Rename | `naming::rename`, then `apply` |
| Show where each stands on Roblox, and upload | [`placewright-upload`](asset-uploads.md#the-library) |
