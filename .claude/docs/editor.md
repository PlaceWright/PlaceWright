# The editor and project folders

A design for building a game on PlaceWright from source: a project that is a folder of text files, a command that runs it while it is written, and an editor for its worlds.

**Decided:** a project is a whole game of one or more places, each of which may be a Rojo-format folder that PlaceWright reads and writes with no Rojo installed; the dev runner; an editor of our own, in this repo; saving by itself unless a person prefers not; the everyday part of git, with changes and clashes shown in the world and terrain joined; themes, with light and dark following the system; plugins; scripts written in VS Code alone, installed as a step of our installer; and the order of the milestones.

**Proposed:** how each of these is done, in the rest of this doc. In these docs "Studio" is Roblox Studio; ours is "the editor".

## Section map

1. [What it is for](#what-it-is-for)
2. [The project](#the-project)
3. [A place as a folder](#a-place-as-a-folder)
4. [Where a place's world comes from](#where-a-places-world-comes-from)
5. [Reading and writing](#reading-and-writing)
6. [Who owns an instance](#who-owns-an-instance)
7. [Prefabs](#prefabs)
8. [The cache](#the-cache)
9. [The dev runner](#the-dev-runner)
10. [The editor](#the-editor)
11. [Scripts in VS Code](#scripts-in-vs-code)
12. [Git in the editor](#git-in-the-editor)
13. [Assets and Roblox](#assets-and-roblox)
14. [Themes](#themes)
15. [Plugins](#plugins)
16. [Crates](#crates)
17. [Roadmap](#roadmap)
18. [Not in this plan](#not-in-this-plan)
19. [Risks](#risks)
20. [Open questions](#open-questions)

## What it is for

Many programmers write their game in their own code editor, sync it with Rojo and open Studio only to play, test, preview the interface and look at the tree. Builders work in Studio all day. Both work on one game, whose code is in git and whose world is in a place file that git cannot merge.

| Who | What they get |
|---|---|
| Programmers | The game runs from its source folder with one command, restarts when a file is saved, and has tests, an inspector and interface previews. Code stays in their own editor |
| Builders | An editor for the world whose changes are small text changes that git can merge |
| Beginners | The same editor with templates, and VS Code set up for them. They need not know how the folder is laid out |

- **The files are the truth.** The editor is a view of them and keeps nothing a person would miss that is not in them.
- **One tool, no modes.** There is no beginner or professional mode.
- **Useful before there is an editor.** Each milestone is worth having if the next is never built.
- **Nobody is locked in.** A place can be written out as a place file for Studio, and Rojo can build the same folders.

## The project

A project is a whole game, what Roblox calls an experience: its settings, its assets and all of its places. Its file is [`placewright.toml`](packager.md#the-project-file), which already lists the places. What is new is that a place may be a [Rojo project](https://rojo.space/docs/v7/project-format/), named by its `.project.json` file.

```toml
[game]
name = "Harbour Run"

[[places]]
id = 1001
file = "places/lobby/default.project.json"
start = true

[[places]]
id = 1002
file = "places/arena/default.project.json"
```

```text
harbour-run/
  placewright.toml            the whole game
  shared/                     code, prefabs and interface that several places use
  places/
    lobby/
      default.project.json    how this place's folders map to its tree
      src/                    this place's own code
      world/                  this place's own parts
    arena/
      default.project.json
      src/
      world/
  assets/                     the game's assets, by path or by id
  .placewright/               the cache, recovery files, checkpoints and the link; ignored by git
```

- **Rojo knows one place at a time.** A project file of its describes one place or one model. That the places make one game is said only in `placewright.toml`.
- **Each setting has one home.** What belongs to the whole game (products, icon, logins, hosting, each place's id) is in `placewright.toml`. What is in a place's tree is in its Rojo project. A `placeId` or `gameId` in a Rojo project is for its own syncing and is not read; `check` warns where `placeId` differs from the place's id.
- **Sharing** is a `$path` to a folder in `shared/` from each place's project file. A file is stored once, whichever places use it.
- **A game of one place** keeps `default.project.json` beside `placewright.toml`, with no `places/` folder, as most Rojo projects are laid out.
- **Places may differ in kind.** One may be a place file while another is a folder. The editor changes [only folders](#opening-a-project).

Rojo is not needed to run, build or edit a game. A developer runs it only to sync the same folders into Studio.

### Opening a project

**The editor works on projects alone.** Open chooses a project's folder, the one with `placewright.toml`. Anything else is a way to make a project, and what is opened afterwards is that project:

| Given | What the editor does |
|---|---|
| A project's folder, or a folder in one | Opens the project |
| A `.rbxl` or `.rbxlx` file | Asks where the project is to be, and imports the place into it as a folder. The file is read and never changed |
| A Rojo project that a project above it lists | Opens that project, at that place |
| A Rojo project below a project that does not list it | Offers to add it to that project as a place |
| Any other Rojo project | [Makes a project round it](#a-project-round-a-rojo-folder) |
| Nothing | **New project**, in an empty folder |

So there is one thing to save, one way to save it, and one place for what belongs to the whole game.

It is the same however a thing is given: Open, a file dropped on the window, or the command line. A place file that a project lists already opens that project. The player and `placewright-cli` still take a place by itself, since they change nothing in it.

**A place file inside a project (Proposed),** in `file` or `world`, is shown and not changed, with a button that brings it into the project as a folder. The place file stays where it is and the project no longer names it.

### A project round a Rojo folder

The Rojo folder stays where it is and the folder above it becomes the project, where that can be. That leaves room beside it for more places, `shared/` and the assets, and only `placewright.toml` is written.

**Proposed:** it can be when both are in one git repository, or when there is no git and the folder above holds nothing but Rojo projects. If that folder is called `places`, the one above it is taken, by the same rule.

Otherwise the Rojo folder is the top of its own repository, where a project file above it would be outside git, or is among unrelated things. The editor then asks:

| Choice | What it does | Offered |
|---|---|---|
| **Move it within its repository** | Its files go into `places/<name>/` and `placewright.toml` where they were. Still one repository, with its history | First, where there is git |
| **Keep its repository inside the project's** | The whole folder goes into `places/<name>/` with its git as it was, and the project gets a repository of its own round it, with the place as a git submodule | Where there is git, for a team at work in that repository |
| **Move it** | The same move, with no git | First, where there is no git |
| **Leave it** | `placewright.toml` is written beside its files | Always |

- **Nothing is moved unasked.** The editor lists what goes where first. `.git`, `.github` and the like stay at the top in a move within the repository, and it names the files it finds that may hold the old paths, such as workflows and a roblox-ts setup.
- **A move is whole or not at all.** It is refused while there is uncommitted work, and where a file is held open by another program everything is put back. The editor commits nothing of it: the move is left to look over and commit.
- **A submodule needs somewhere to be fetched from.** One whose repository has no remote is pointed out, since a teammate could not get it.
- **Code with no world:** if the project holds only code, the editor asks for the place file that has the world: to bring into the folder, or to name as [`world`](#where-a-places-world-comes-from).

## A place as a folder

The format is Rojo's. We add nothing that stops Rojo from building the same place; where we need to say more, it is in attributes, which Rojo carries through.

```text
places/lobby/world/
  Workspace/
    Harbour/                  a folder in the tree
      init.meta.json          its class and properties, where it is not a plain Folder
      Lighthouse.model.json   a model and all that is in it
      Bridge.model.json
    Racetrack.model.json
  Terrain.rbxm
  Lighting/
    Sky.model.json
```

```json
"Workspace": {
  "$path": "world/Workspace",
  "$properties": { "Gravity": 196.2 },
  "Terrain": { "$path": "world/Terrain.rbxm" }
}
```

- **A folder in the tree is a folder on disk, and a model in it is one file.** A builder decides how the world is split by how they arrange it.
- **Never a file for each part of a model.** Tens of thousands of small files are slow to open, on Windows above all. A big world should be hundreds of files.
- **A file that grows too large is named**, with an offer to split it. **Proposed:** that is 1 MB, about 3,000 plain parts, by [measurement](#large-worlds-measured).
- **Text where it can be, binary where it must be.** Terrain is a `.rbxm`, which Rojo maps as above. So is a model with unions, whose shapes are long runs of bytes that nobody could read or join as text. Git keeps these files but cannot merge them; [the editor can](#joining-terrain).
- **References** such as `Model.PrimaryPart` or a weld's parts are written as Rojo writes them: the target has an `id`, or the attribute `Rojo_Id` where it is a child in a model's file, since Rojo [reads an `id` only at the top of one](design/project-folders.md#what-rojo-does-that-its-documentation-does-not-say); and the instance has an attribute `Rojo_Target_<property>` that names it. The editor makes an id only for what is referred to, and keeps it when the target is renamed or moved.
- **Names.** Siblings may share a name in a tree and not on disk, and some names cannot be file names. The file's name is then changed, as in `Coin~2`, and the real one is the `name` of [a small project file](design/project-folders.md#names), which Rojo reads alike.
- **Every script is a file of its own,** never text inside a model's file, so that it can be opened in VS Code. A model with scripts in it is a folder, with `init.meta.json` for its class; `import` takes scripts out of models this way.
- **Loose parts**, those directly in `Workspace`, get a file each. Above 200 of them, import and the editor offer to group them into a model. They never do it unasked, since scripts may look for the parts where they are.

## Where a place's world comes from

Most Rojo projects hold only code, and their world is in a place file that Rojo syncs into. So there are two ways:

| | World in a place file | World in the folder |
|---|---|---|
| Said by | `world = "lobby.rbxl"` beside `file` in `[[places]]` | The Rojo project's own tree |
| Who it suits | A team that builds in Studio | A team that builds in the editor |
| To start | One line | `import`, once |
| In the editor | The world can be looked at and played, not changed | Everything can be changed |

With `world`, the place file is loaded and the Rojo project laid over it by Rojo's rule for what it does not know: under a node with `$ignoreUnknownInstances` true, what the place file has is kept; where it is false, it is removed. The defaults are Rojo's, false with a `$path` and true without.

`placewright-cli import <place> <folder>` splits a place file into a folder. `placewright-cli export <placewright.toml> [--place <id>] <file>` writes a place file from one. Rojo's own `syncback` command, in 7.7, does what `import` does; its public documentation is the guide to how a tree is laid out as files, so that the two agree where they can.

## Reading and writing

**Reading.** The reader follows a `.project.json` file through its `$path`s and nested projects, and reads folders, scripts (`.lua`, `.luau`), `.model.json`, `.rbxm`, `.rbxmx`, `.meta.json`, `.json`, `.toml`, `.csv` and `.txt`, with `globIgnorePaths`, `syncRules` and `emitLegacyScripts`. How it works, and where Rojo differs from its documentation, is in [project folders](design/project-folders.md). It makes the tree the place loader makes from a place file, through the same conversion, so nothing after loading knows which it was.

We write our own reader, from Rojo's public documentation and what it is seen to build. Rojo's own code is under MPL 2.0 and could be used as a library, but it is made to sync one way at a time into Studio; we need to know which file and which place in it every property came from, in order to write it back.

**Writing.** A change is written to the file it came from, and changes only that:

- **The same world always gives the same bytes:** properties in a fixed order, those at their default left out, and numbers in the shortest form that reads back the same.
- **What we do not understand is kept:** unknown fields, and the order of what is there. A `.jsonc` file is not written at first, since its comments would be lost.
- **A file is replaced whole:** written beside the old one, then renamed over it, so a crash leaves the old file or the new one.

**Changes from outside.** The folder is watched. A file changed by a code editor or by git is read again and the difference applied to the tree. Where the editor has unsaved changes in that same file, it applies what does not clash and asks about what does; it never picks a side in silence.

## Who owns an instance

Each instance knows where it came from. The explorer marks it and the properties panel names the file:

| Owner | What | Edited by |
|---|---|---|
| World file | Parts and models in `world/` | The editor, which writes that file |
| Prefab | A copy of a [prefab](#prefabs) | The editor: this copy, or the prefab for all of them |
| Code | Scripts, and anything that is in a code folder | [VS Code](#scripts-in-vs-code), opened at the file |
| Place file | The world of a place with `world` | Studio |
| The running game | What a script made | Nobody: it has no file. The panel names the script line that made it |

A change made while the game runs is to the running game alone, and the panel says so beside a button, **Keep in project**, that writes it to the instance's file. What a script made has none to be kept in. How each is told, and what can be kept, is in [owners and playing](design/editor-play.md).

## Prefabs

A prefab is a model file that is used in several spots. Rojo can map one file to several nodes, but has no copy that differs from its original.

Each copy is written out in full in its world file, with attributes that name the prefab and list what this copy changes. Changing the prefab rewrites the copies, except for what they list. This is how Roblox's packages behave as they are seen in Studio, and it leaves files that Rojo builds as they are. The costs are larger files, and a change to a prefab that touches every file with a copy; the editor says which files and places those are before it writes. The attributes are removed from a baked place.

## The cache

The folder is the truth, and the cache is a fast copy that may be deleted at any time.

- **What it is:** one SQLite file in `.placewright/cache`, with an entry for each source file: its size, its time, a hash of its bytes, and its instances in a binary form.
- **Opening:** a file whose size and time are unchanged is taken from the cache. One whose time alone changed, as after a `git checkout`, is hashed before it is parsed.
- **One entry for each file,** so that a small change does not rewrite a large cache.
- **The index:** the same file answers where a prefab, a class, a tag or an id is used, across every place, without loading them.
- **Safe:** source files are written first. An entry of another format version is thrown away. A test opens each sample with and without the cache and wants the same tree, and `--no-cache` rules it out when something looks wrong.

It is built only when it is shown to be needed: for speed if [measurements](#large-worlds-measured) call for it, and for search when the editor needs that. **Proposed:** speed does not call for it now.

## The dev runner

```text
placewright-cli dev [<placewright.toml>] [--place <id>] [--player <file>] [--trust | --no-compile]
                    [--clients <n>] [--lag <ms>] [-- <player options>]
placewright-cli test [<placewright.toml | place | package>]
```

What is built of it is in [the dev runner's design](design/dev-runner.md).

- **`dev`** runs the game from its folder in a window and watches the files. A saved script restarts the game. The restart is what has to be fast; keeping a game's state across a changed module is not promised, because Luau modules hold state and connections that cannot be moved in general.
- **[Several clients](design/dev-runner.md#several-players)** run with a real server between them, with lag added if asked. Teleports go between the project's own places.
- **[The inspector](design/dev-runner.md#the-inspector)** is a panel in the same window: the tree of the server and of each client, live properties, search, the remotes as they pass, pause, and one step at a time.
- **roblox-ts** projects are compiled by their own `rbxtsc`, which `dev` starts in watch mode, showing its errors with the game's. That runs programs out of the project's folder, so the first time a folder is opened it asks whether the folder is trusted.
- **Errors name the source.** The position in the Luau is always given. The file of the TypeScript is given with it, and the line there [where it can be told](design/dev-runner.md#errors-name-the-source), as the compiler keeps no record of it.
- **`test`** runs the project's tests with no window, prints the results, writes them in a form code editors and build servers read, and fails if one fails.
- **Interface stories** show one piece of the interface alone, at several screen sizes, with controls for its values. A saved file unmounts it and mounts it again with the same values.

## The editor

A window drawn with `egui`, as the [wizard](wizard.md) is, with the game's view drawn by the engine's own renderer. What the editor shows is what a player sees, because it is the same code.

- **Layout:** the explorer on the left, the view in the middle, properties on the right, and changes and output below. A bar on top has the place being edited and Play.
- **Every change is a command** with an undo. The panels, the handles in the view and [plugins](#plugins) all go through the same commands.
- **Every tool is registered.** Panels, toolbar buttons, menu entries, shortcuts, view tools and property fields are entries in lists, and the editor's own are put there the way a plugin's are. A tool of ours that needs a way in that plugins lack is a sign that they should have it.
- **A save is not a decision; a commit is.** Saving puts the work on disk, and a commit is the point a person means to keep and can go back to. So saving is automatic unless a person prefers to do it by hand. Studio and most code editors save by hand by default; ours differs because its files are small, in git, and watched by the dev runner. The preference is kept with the editor's own settings on that computer, not in the project, so one person's choice is not put on a team.
- **Auto save** writes a change about a second after it is finished: when a drag is let go, not while it goes on. An undo is saved like any other change. It never writes over a clash with [a change from outside](#reading-and-writing), which is asked about first, and never saves what was changed in the running game.
- **Play uses what is on screen,** saved or not. Unsaved changes are kept in `.placewright/recovery` in case of a crash.
- **No scripts run while editing.** Play starts the game as the dev runner does, from a copy of the tree, and Stop throws that copy away.
- **Scripts** are written in [VS Code](#scripts-in-vs-code), by everyone. The editor has no script editor.
- **Git is not hidden and not needed.** The changes panel has [the everyday part of it](#git-in-the-editor).
- **Without git,** the same panel keeps checkpoints: copies of the project's own files in `.placewright/checkpoints`, made when asked and before an import or a change to a prefab, so that auto save never leaves a person with no way back.

**In the background it works as it does in front.** Behind another window, or on another screen, it goes on drawing, playing, loading and saving at its full pace, where Studio slows down. Only minimised does its picture stand still. This differs from Studio on purpose: a game is watched while its scripts are written in VS Code.

## Scripts in VS Code

Scripts are written in VS Code, by beginners too. The editor has no script editor of any kind, not even a small one: a second place to write code would always be the worse of the two, and a beginner would have to leave it later.

**Setting up**

**VS Code is a step of installing PlaceWright,** not something a person is sent away to do. On Windows, in [our installer](release.md#the-installer):

1. A page says that scripts are written in VS Code and that it will be installed too, ticked, with a link to Microsoft's terms. Where VS Code is found, the page is not shown and step 2 is passed over.
2. Our installer fetches Microsoft's own installer for one user, which needs no administrator, as ours does not. It checks the file against the SHA-256 Microsoft publishes with it and its signature, and runs it with no window of its own. Our window shows one progress bar throughout.
3. It adds our extension, from a file in our download so that the two always match, and the Luau language server's.
4. The last page opens the editor, with everything ready.

- **It is fetched, not held in our download:** Microsoft's build has terms of its own, and a copy of ours would be out of date. To the person there is no difference but needing a connection.
- **If it fails,** with no connection or a wrong checksum, PlaceWright is installed all the same and the last page says what is missing. The editor then offers the same step.
- **The same step is in the editor,** for the zip, for Linux, and for who unticked it: one button on the first screen and where a script is opened, with its progress there. On Linux it uses Microsoft's archive, unpacked for the one user.
- **What was there is left alone.** A VS Code already installed keeps its version and settings and gains the two extensions. Removing PlaceWright removes our extension and leaves VS Code.
- **Nothing else waits for it.** Worlds can be built and games played without it.
- **A project recommends its extensions** in `.vscode/extensions.json`, which templates hold, so a teammate who opens the folder is offered them.

**Working**

- **Opening a script** from the explorer, an error, a test or the inspector opens the project in VS Code at that file and line, in the window that already has it.
- **A new script** asks for its kind and name, puts the file where the chosen place in the tree is kept, and opens it.
- **A saved script** reaches the editor and the running game by the files, as any change from outside does. This needs no extension, so any code editor works that far.

**Our extension** is a small one; the work is done by our programs, which it talks to.

| It adds | |
|---|---|
| Play, stop and restart | From VS Code, in the window that is open |
| Errors | The game's and the compiler's, in the Problems list, at their lines |
| Tests | In VS Code's own test view |
| Show in editor | From a script to its instance, and back |
| Breakpoints | Pausing a running script, its values, and stepping |
| Files | Completion and checks for `placewright.toml` |

**Completion and type checks** for Luau come from the open-source Luau language server and its extension, which reads what the tree holds from a `sourcemap.json` of the form Rojo writes; `placewright-project` keeps that up to date. roblox-ts projects have VS Code's own TypeScript.

**The link** is a connection on this computer alone, opened with a secret kept in the project's `.placewright/`, which only the person's own programs can read. What is built of it and of the extension is in [the extension's design](design/vscode.md).

**Other code editors.** A person can name another command to open files with. Editors built from VS Code take the same extension, which is put in the Open VSX registry as well as Microsoft's.

## Git in the editor

**A project is one repository,** its places and all. A commit can then hold a change to `shared/` with the places that use it, and a branch is one branch. A place has a repository of its own only where it [came with one](#a-project-round-a-rojo-folder) and its team keeps it. The editor never makes one for a place.

The editor has the part of git that is used every day, and shows what other git tools cannot: what changed in the world. It is not a whole git client.

| In the editor | Left to other git tools |
|---|---|
| What changed since the last commit | Rebasing, cherry-picking, stashing and changing history |
| Commit | Pull requests and reviews |
| Put a file or an instance back as it was, after asking | Setting up a remote and logging in to it |
| Show, make and switch branches | Clashes in code |
| Pull and push | |
| Clashes in a world | |

- **Changes are seen in the view:** what moved has a ghost where it was, and what was added or removed is marked by colour and by a sign, so that colour is not the only difference.
- **Changes are said in words,** as "Bridge moved 3 studs", with the lines of the file a click away.
- **An instance's history:** the commits that changed it, by whom and when.
- **A clash is settled by looking.** The editor does not read a file with git's conflict marks in it. It takes the three versions git holds (the common one, ours and theirs), joins them instance by instance and property by property, and asks only where both sides changed the same property, or one changed what the other deleted. Each choice is shown in the view, and the file is written once all are made. A `.rbxm` is a tree of instances too and is joined the same way, with [terrain](#joining-terrain) cell by cell. [How the files are joined](design/joining-files.md) is built. Only the shape inside one union is one side's or the other's whole.
- **It never acts by itself.** It makes no commit, pull or push unasked. Before it switches a branch or pulls, unsaved work is saved, and where uncommitted work would be in the way it stops and says so.

- **A place with its own repository** is marked, and its changes are listed apart. A commit there is made in the place first and then in the project, which notes the place's new commit, and the editor pushes the place before the project, so that no one is given a project that names a commit they cannot get. **Proposed:** a branch is switched in the project alone unless the person ticks the place too.

### Joining terrain

`placewright-terrain` [reads and writes the stored grid](design/terrain.md#the-stored-grid), so three versions of a terrain are joined voxel by voxel:

| A voxel | Becomes |
|---|---|
| Changed on one side | That side's |
| Changed alike on both | What both made it |
| Changed differently on each | Asked about |

- **Questions are about areas, not voxels.** Voxels to ask about that touch are one area, shown in the view, and the answer is ours, theirs or the common version. A chunk that is the same in two of the three versions is settled without looking at its voxels.
- **Borders** where one side's work meets the other's may have a step in them. The editor marks them to be looked at; it smooths nothing unasked.
- **Custom materials** are joined by slot. Where both sides filled one free slot with different materials, one moves to another free slot and its voxels with it. With no slot free, it is asked about.
- **From other tools:** `placewright-cli merge-file <common> <ours> <theirs>` joins world files and terrain with no window, and fails, leaving our file as it was, where something must be asked. Git can be [told to use it](design/joining-files.md#as-a-merge-driver) for every file of a world, so a merge in a terminal or a code editor asks for help only when it must. Git takes such a command only from each computer's own settings, so the editor offers to set it up, once for each. A merge made on a hosting site's page does not use it.
- **What it does not help:** every commit of a changed terrain keeps another copy of the file. One file for each region would keep less, but Rojo maps terrain from one file, so it stays one until real projects show the need.

### How git is run

**It runs the git that is installed,** as code editors do. The developer's login, signing, hooks and large-file setup then work as they do elsewhere, and every tool sees the same state. The editor keeps no password. Git runs programs that a project's folder can name, hooks among them, so it is run only in a folder that is [trusted](#the-dev-runner).

**Where git is not installed,** or the project is in no repository, checkpoints take its place and nothing asks for git. Once it is installed, the editor can make the project a repository, if asked, with an ignore file for `.placewright/`, build outputs and the game's keys.

## Assets and Roblox

**A game can be made and shipped with no Roblox account.** Who also wants it on Roblox gives their own API key, and the editor uploads the project's assets, keeps which has which id, and writes places that open in Studio with those ids. Nothing else in the editor asks for a key, and no build of ours needs an upload.

The source files keep an asset's path after it is uploaded, and not its id. How the rest is done below is **Proposed**.

**An asset is a file in the project,** named by [its path](design/project-assets.md), as `asset://images/door.png` for `assets/images/door.png`, in properties and in scripts alike. It works at once, with no id. What a game already names by id, as `rbxassetid://123`, stays as it is, with its file [named for the id](packager.md#the-games-own-assets). The source files keep the path after an upload too: a changed image gets a new id on Roblox, and would otherwise change every file that shows it.

**What is uploaded is kept in `assets.lock.toml`,** beside `placewright.toml` and in git, so that a team uploads a thing once. For each file it has the hash of what was uploaded, the kind, and for each Roblox user or group it was uploaded to, the id. No key is ever in it. The assets panel shows each file as not uploaded, uploaded, changed since, waiting, or refused, with why.

**Uploading is asked for:** for chosen files, or for all that a place needs when it is [exported](#where-a-places-world-comes-from). The editor lists what will be sent, to whom and what it counts against first, since an upload is another company's to keep and check, and sounds are few a month. A preference uploads on adding; it is off to begin with.

**A place for Studio** is the exported place file with each path turned into its id. In a script only a whole piece of text that is a path is turned, in the exported copy alone. What is left is listed and not hidden: a path that a script joins together, a file with no id, and one changed since. Rojo knows nothing of `asset://`, so a team that syncs its folders straight into Studio sees no picture there: for them a command writes the ids into the source files, which then stay as ids.

What the public [Assets API](https://create.roblox.com/docs/cloud/guides/usage-assets) takes, and what follows:

| Asset | Taken | A changed file |
|---|---|---|
| Image | PNG, JPEG, BMP, TGA, under 8000 pixels a side. Others are converted first | A new id |
| Sound | MP3, Ogg, WAV, FLAC, up to 7 minutes; 100 a month, or 10 with no verified identity | A new id |
| Video | MP4 and MOV, up to 5 minutes. The engine plays WebM, so the project keeps both | A new id |
| Animation | `.rbxm`, `.rbxmx` | A new id |
| Mesh | Not by itself: an FBX or glTF is taken as a model, and the ids of its meshes are read from that | FBX: the same id. glTF: a new one |
| Font | Not at all. It is listed, and the game's text shows in another font there | |

One file is up to 20 MB.

- **The key** is the person's own, used from their computer straight to Roblox and never sent to us or to anyone. It is kept where the wizard keeps its keys, and the two share them. It needs `asset:read` and `asset:write`, and `legacy-asset:manage` to read a mesh's id, as the documentation names them for apps; that a key's are called the same is to be tried. Roblox tells people not to give keys to the makers of other programs, so the editor says where the key stays.
- **Roblox checks what is uploaded,** and may refuse it. A file is uploaded only once an id has come, and a refusal is shown with what Roblox said.
- **Publishing the place itself** by key is possible for a place that is there already, but [leaves out](https://create.roblox.com/docs/cloud/guides/usage-place-publishing) changes to unions and surface appearances, among others. So the way is to export, open it in Studio and publish there.

**To be found out** with a real key, by [the steps written down](design/to-verify.md): how many requests a minute are taken; whether a sound or a mesh must be allowed for each game before it can be used there; what is answered while a file waits to be checked; and whether an id read from an uploaded model's mesh can be used alone.

## Themes

- **Light or dark follows the computer's setting** unless a person chooses otherwise, and changes with it while the editor is open. The preference is System, or any theme by name; System has one theme for light and one for dark, and either can be changed.
- **Light and dark are themes like any other,** two files of the same form that come with the editor.
- **A theme is a TOML file** with a name, `base = "light"` or `"dark"`, and the colours it changes. What it leaves out is its base's, so a short theme works and one made for an older editor still does.
- **Colours are named for their use,** as `panel`, `text`, `selection`, `added` or `removed`, never for a place in one window. They cover the panels and the marks in the view. Scripts have VS Code's own theme.
- **Adding one:** a file put in the themes folder of the editor's settings, or a plugin that holds one. Saving the file changes the open editor.
- **A theme cannot break the editor.** A file that cannot be read is named with its line, and the one before stays. Text too faint to read on its ground is warned of, not refused.
- **Plugins are given the theme's colours** and told when it changes, so that their panels match.
- **The game's view is not themed.** It is what a player sees.

Themes and preferences belong to the person, in the editor's settings on their computer, not to the project.

## Plugins

A plugin is a folder or a model file of Luau scripts with a `plugin.toml`, run by the engine's own script host. Luau is what its authors know already, it is kept apart from the computer by design, and the panels of a plugin are ordinary `GuiObject`s drawn by the engine's own interface.

**What a plugin can add**

| To | It can add |
|---|---|
| The window | Panels that dock, toolbar buttons, menu entries, shortcuts, preferences |
| The view | Tools with handles, and things drawn over the world |
| Properties | A field of its own for a property, an attribute or a tag |
| The project | Importers and exporters, checks that run with `check`, templates, prefabs |
| The look | Themes |

**What it works with:** the tree being edited, the selection, commands with their undo, and events for what changes. All it changes is a command, so it can be undone, is saved to the right file, and is shown among the changes. While the game runs, it can look at the server's and each client's tree as the inspector does.

**The names are Roblox's where Roblox has them.** `plugin`, `Selection`, `ChangeHistoryService`, toolbars and dock widgets are publicly documented, and are followed as the rest of the API is, so an author's knowledge carries over and some plugins made for Studio may run. We promise that for none. What only our editor has, such as an instance's file, is under a name of its own.

**Permissions.** A plugin can change the open project's tree and nothing else, unless its `plugin.toml` asks and the person agrees:

| Permission | Lets it |
|---|---|
| `files` | Read and write in the project's folder |
| `network` | Reach the addresses it names |
| `programs` | Start the programs it names |

An update that asks for more is off until the person agrees again. The [rule that scripts get no access to the host](project-overview.md#design-rules) stands for a game's scripts: these calls are in the editor and the command alone, and no runtime has them.

**A plugin cannot take the editor down.** Each has a script state of its own and a time limit. One that fails or hangs is stopped and named, with its error, and the editor goes on. `--no-plugins` starts without any.

**Getting them.** From a folder, a file, or the address of a git repository at a fixed version. A project can name the plugins it is best worked on with, in `[editor]` in `placewright.toml`; whoever opens it is asked, and nothing is installed unasked. There is no shop.

**Making them.** A plugin in a folder is loaded again when a file is saved, `editor new-plugin` makes a small one to start from, and its output and errors have a panel. The interface has a version, which `plugin.toml` names; what is taken out of it is first marked as going for one release.

**Ours are plugins too, where they can be.** At least two of the editor's own tools are built as plugins and ship with it, so that the interface is used by us before it is promised to others.

## Crates

| Crate | Holds | Depends on |
|---|---|---|
| `placewright-project` | Reading and writing project folders, where each property came from, joining three versions of a file, watching, the cache | place, terrain, classdata, core |
| `placewright-editor` | The window, its commands, its tools, and its themes | project, plugins, packager, and what the player depends on |
| [`vscode/`](design/vscode.md), not a crate | The VS Code extension, in TypeScript | Nothing of ours; it talks to the programs |
| `placewright-plugins` | Running plugins, their permissions and what they are given; no window | project, script |

- `placewright-place` has a way in for a tree that did not come from a place file's bytes, `load_dom`.
- The packager, the command, the player and the wizard open a place through `placewright-project`, so a folder works wherever a place file does.
- **Dependencies go one way.** No engine crate depends on any of them, or asks whether it is in an editor. A test holds this, as the [tier guard](design/tier-guard.md) does for tiers.
- The editor is in this repo because it uses most of the engine's crates, which have no stable interface, and will need changes in them. It is a download of its own, so that nobody else's grows.

## Roadmap

Four milestones in order, each divided as the [roadmap](roadmap.md) divides the others. Sizes are relative. A slice whose crates no other slice is changing may be built beside it.

| Milestone | Result | Size | Depends on |
|---|---|---|---|
| M13 Project folders | A game of several places is built from Rojo folders, with no Rojo | M | M8 |
| M14 Dev runner | A programmer's daily work needs no Studio | L | M13 |
| M15 Editor | A world is built, changed and merged without Studio | XL | M13, and M14 slices 1, 4 and 7 |
| M16 Plugins | Anyone can add tools to the editor, safely | L | M15 slices 1 to 4 |

### M13: Project folders (M)

1. **The reader.** Project files, folders and every file type above, into the tree the loader makes. **Check:** for a set of sample projects of our own, the place Rojo builds and the folder we read give the same tree. The places Rojo built are kept as XML fixtures, so the test needs no Rojo.
2. **In the project file.** `file` takes a `.project.json`, in `check`, `build`, `run`, the player and the wizard. **Check:** a project of two places with shared code builds every output from its folders.
3. **World in a place file.** The `world` field and the laying over. **Check:** a code-only project over a fixture place gives the tree that syncing it into that place in Studio gives.
4. **The writer and `import`.** References, names, terrain and unions. **Check:** every fixture place, imported and read again, is the same tree; importing twice gives the same bytes; moving one part changes only that part's lines.
5. **`export`.** **Check:** an imported fixture, exported, loads as the same tree here and opens in Studio.
6. **Measuring.** A made world of 50,000 parts as `.rbxlx`, as `.rbxl` and as folders split at several sizes: opening, saving one change, and reading one changed file. **Check:** the numbers are in this doc, and from them the size at which a file is called too large, and whether the cache is built now.
- **Progress:** slice 1 is built: [the reader](design/project-folders.md), in `placewright-project`, gives the tree of the place Rojo builds for the six samples in `fixtures/projects`, and tells for every instance and property the file it came from and where in it. Slice 2 is built: [every program opens a place by one function](design/project-folders.md#opening-a-place), and the sample game `fixtures/projects/two-places` is built into every output from its folders and teleported through. Slice 3 is built: [a project is laid over its world's place file](design/project-folders.md#a-world-in-a-place-file), as the sample `code-only` is over the Baseplate. Its check against a sync in Studio was not made; the steps are there. Slices 4 and 5 are built, but for opening an exported place in Studio, which is [to verify](design/to-verify.md). [The writer](design/project-folders.md#writing-a-tree-as-a-folder) makes a folder of every fixture place that is the same tree when it is read again, and when Rojo builds it, and writes a changed property, reference or name back to its file. `placewright-cli import` is the writer's command. [`placewright-cli export`](design/project-folders.md#writing-a-project-as-a-place-file) writes a folder as a `.rbxl` or `.rbxlx`, and every fixture place that was imported loads from it as the same tree, but for one that a `.rbxl` cannot hold. Slice 6 is done: [large worlds, measured](#large-worlds-measured).
- **Exit test:** on a machine without Rojo, a game of two places is built from its folders and a player teleports from one to the other.

#### Large worlds, measured

A made world of 50,000 plain parts in models, in milliseconds. Each number is the middle of the middles of three runs, each of three times, and in brackets the least and the most of all nine.

| The world as | Files | Size | Open | Save one moved part | Read one changed file |
|---|---|---|---|---|---|
| `.rbxlx` | 1 | 207 MB | 8,302 (8,027 to 8,984) | 1,667 (1,586 to 2,235) | The same as open |
| `.rbxl` | 1 | 1.1 MB | 2,476 (2,022 to 2,853) | 219 (174 to 251) | The same as open |
| Folder, 10 parts a file | 5,001 | 17 MB | 1,365 (1,208 to 1,744) | 4 (4 to 11) | 1 (0.5 to 2) |
| Folder, 100 a file | 501 | 17 MB | 838 (820 to 1,391) | 12 (4 to 13) | 2 (1.5 to 9) |
| Folder, 1,000 a file | 51 | 17 MB, 0.33 MB a file | 862 (814 to 916) | 19 (10 to 22) | 20 (15 to 26) |
| Folder, 3,000 a file | 18 | 17 MB, 1.0 MB a file | 862 (821 to 911) | 35 (29 to 40) | 56 (51 to 69) |
| Folder, 10,000 a file | 6 | 17 MB, 3.3 MB a file | 858 (806 to 913) | 102 (94 to 111) | 186 (183 to 227) |
| Folder, one file | 2 | 17 MB | 906 (879 to 955) | 485 (443 to 505) | 1,123 (971 to 1,164) |

- **How:** `cargo run --profile dist -p placewright-project --example measure -- <an empty folder>` makes the world and takes about a minute and a half. These are of the `dist` profile on Windows, on a fast desktop computer that had other builds going. A run with more going on gave up to 1.8 times as much. The system had just written the files, so a first opening after the computer starts is slower, and was not measured.
- **What is opened** is the tree, with nothing drawn or run. Of a folder's time about two thirds is reading the files, and the rest is making the tree.
- **The place files state every property of each part,** as Studio's do, and the folders only what is not the default. That is why a folder opens faster than a `.rbxl`. The parts are more alike than a real world's, so a real `.rbxl` is larger.
- **Saving** a part in a folder reads its file, changes its line, and writes the file whole. A place file is written whole from a tree in memory.
- **Proposed: a file is too large above 1 MB.** There a save and the reading after it take about a tenth of a second together, which a slower computer makes two or three. At 3.3 MB they take 0.3 seconds here.
- **Proposed: no cache now.** How a world is split hardly changes how long it takes to open, until there are thousands of files, and 50,000 parts are open in about a second. The most a cache could save of that is the two thirds, and it would have its own reading to do. Ask again for a world of several hundred thousand parts.

### M14: Dev runner (L)

**Progress:** slices 1 and 2 are built: [`placewright-cli dev`](design/dev-runner.md) plays a game from its source, starts it again at a save, runs a roblox-ts project's compiler once the folder is trusted, and names the file and line of an error. Their checks pass, with [the times](design/dev-runner.md#measured) there. Slice 3 is built: [`placewright-cli test`](design/tests-and-stories.md#placewright-cli-test) runs Lunit's own tests and a small roblox-ts game. Its comparison with Studio is [to verify](design/to-verify.md). Slices 4 and 5 are built: [the inspector](design/dev-runner.md#the-inspector) and [several players](design/dev-runner.md#several-players), with their checks passed in hidden windows. Slice 6 is built: [`placewright-cli stories`](design/tests-and-stories.md#placewright-cli-stories) shows UI Labs' stories of every kind, and its check passes. It is a crate of its own, whose panel the editor's window can show too. Slice 7 is built: [the VS Code extension](design/vscode.md), whose check passes in a VS Code of its own on Windows. Slice 8 is built: [breakpoints](design/dev-runner.md#breakpoints), with its check passed in hidden windows, and [what can be done for TypeScript](design/dev-runner.md#in-typescript). The exit test remains.

1. **`dev`.** Runs the game, watches, restarts. **Check:** a saved script is running in the restarted game within 2 seconds on the Baseplate, and the time for a large place is written down.
2. **roblox-ts.** Starting the compiler, its errors, and trusting a folder. **Check:** a roblox-ts project goes from a saved `.ts` file to the restarted game with one command running, and a script error names the best source position that can be told.
3. **`test`.** Begins with a trial of Lunit, the roblox-ts test library, on the headless core. **Check:** a real suite gives the same passes and failures as in Studio, and a failing test fails the command.
4. **The inspector.** **Check:** for an instance that differs between server and client, both values are seen; the game is paused, stepped and resumed.
5. **Several clients.** **Check:** two clients and a server with 80 ms of lag, and a teleport between two of the project's places, from one command.
6. **Interface stories.** Begins with a study of UI Labs' public story format, to read existing stories if that can be done. **Check:** a React story is shown at three sizes and keeps its values when its file is saved.
7. **The VS Code extension.** The link, play and restart, errors, tests, and the source map for the Luau language server. **Check:** in a folder opened for the first time, a script error is clicked and leads to its line, tests run from the test view, and `script.Parent.` completes with what is in the tree.
8. **Breakpoints.** **Check:** a server script and a client script are each paused at a line, their values read, stepped and let go on, in Luau; what can be done for TypeScript is written down.
- **Exit test:** the owner works on one of their own games for a week, and opens Studio for none of: play-testing, running tests, previewing the interface, looking at the tree.

### M15: Editor (XL)

**Progress:** slice 1 is built, with [opening a project](design/editor-window.md#opening): [the editor's window](design/editor-window.md). Of slice 2, [changing things and taking changes back](design/editor-changes.md) and [saving, with recovery](design/editor-saving.md), are built; the changes panel, with commits, putting back and checkpoints, is not. Slice 3, [building in the view](design/editor-changes.md#building-in-the-view), is built. Slice 4, [owners and Play](design/editor-play.md), is built but for prefabs, which come with slice 9. So is the terrain half of slice 7, [joining three versions](design/terrain.md#joining-three-versions), as a library. The joining for slices 6 and 7 is built, [three versions of a file](design/joining-files.md) with their questions and `merge-file`; the editor's screens for it are not. Slice 12 is built, [assets by path](design/project-assets.md) and [the assets panel](design/editor-assets.md), and its check passes. So is slice 13, [uploading assets](design/asset-uploads.md) and [its window](design/editor-assets.md#the-upload-window), whose check passes against a stand-in for the service; the try with a real key remains. Of slice 8 the list to switch places by is built.

1. **The window, and [opening a project](#opening-a-project).** The engine's view inside `egui`, a free camera, the explorer, and properties to read. Ends any doubt that the two can share one graphics device. [Themes](#themes), and the lists that tools are registered in, are here from the start, since both are hard to add later. **Check:** every fixture place opens, and the view is the picture the player draws from the same camera; the editor follows the system from light to dark while open, and a theme of one changed colour works; no colour is named in code outside the two theme files. A place file and a Rojo project are each made a project and opened, with the place file and the Rojo project's own files as they were, byte for byte; a Rojo folder that a project lists opens that project; and one at the top of its own repository can be left as it is. The two choices that need git come with slice 6.
2. **Changing things.** Selection, properties, commands, undo, saving by hand and automatically, recovery, and the changes panel with commit, putting back and checkpoints. **Check:** any mix of changes undone to the start and saved leaves every file as it was, with auto save on and off; one drag with auto save on writes its file once; a killed editor loses no change; a project goes back to its last commit, and one without git to a checkpoint.
3. **Building.** Move, turn and resize with snapping; insert, copy, paste, delete and group. **Check:** the obstacle course of the place ladder is built with no file edited by hand.
4. **Owners and Play.** The marks, Play and Stop, and **Keep in project**. **Check:** for each row of [the table](#who-owns-an-instance), a change goes where it says and nowhere else.
5. **Changes from outside.** **Check:** a `git checkout` of another branch while the editor is open shows that branch's world; a clash with unsaved changes loses neither side unasked.
6. **Git.** Changes in the view and in words, an instance's history, branches, pull and push, and clashes. **Check:** two branches that change different properties of one part join with no question; two that move the same part ask once and the answer is what is written; nothing is run from a folder that is not trusted. A Rojo folder at the top of its repository is moved within it, and kept as a submodule, each with its history whole and nothing changed where the move is refused; a change to a place with its own repository reaches a fresh clone of the project.
7. **Joining terrain.** Terrain and other `.rbxm` files, and `merge-file`. **Check:** two branches that change different parts of the terrain place join with no question, and each voxel is what its side made it; two that dig in one spot ask about that area alone; two different materials put in one slot both look right after; `git merge` in a terminal gives the same file as the editor.
8. **Several places.** Switching places, what is shared, and search across the project with the index. **Check:** changing a shared file shows in both places, and the editor named them both first.
9. **Prefabs.** **Check:** a change to a prefab reaches every copy, except where a copy changed the same thing; Rojo builds the same place from the same files.
10. **Starting out.** Templates of our own making, [VS Code as a step of our installer](#scripts-in-vs-code) and of the first screen, new scripts, and building the game through the wizard. **Check:** on a computer with neither PlaceWright nor VS Code, someone who has never made a game runs one installer, changes a script, and gets to a game they can send to a friend, with no help; with no connection, and with VS Code already there, the installer ends well too.
11. **Release.** Its download, its page on the documentation site, and the packaged editor's own checks. **Check:** it is installed and opens a project on a clean machine.
12. **Assets.** The `asset://` path in the engine, the packager and the assets panel: adding, finding, renaming with what names it, and what is used nowhere. Built before slice 11. **Check:** an image and a sound are dropped on the editor, used in a part and by a script, and are in a built game, with no Roblox account.
13. **[Roblox](#assets-and-roblox).** The key, uploading, `assets.lock.toml`, and ids in an exported place. Built before slice 11, against a stand-in for the service. **Check:** a second upload sends only what changed; a teammate's clone uploads nothing; the exported place has an id for each path; no key is in any file, log or message. The owner uploads with a real key, and the place shows its images and plays its sounds in Studio.
- **Exit test:** a builder in the editor and a programmer in a code editor change one game of two places on two branches, the branches are merged, a part that both moved is settled in the editor, and the merged game plays.

### M16: Plugins (L)

1. **The host.** `plugin.toml`, a script state for each, commands, selection, events, failures and `--no-plugins`. **Check:** a plugin's change is undone with one undo and saved to the right file; one that loops for ever is stopped and the editor answers all the while.
2. **The window.** Panels, toolbar buttons, menu entries, shortcuts, preferences and the theme's colours. **Check:** a plugin's panel is docked, comes back after a restart, and changes from light to dark with the rest.
3. **The view and properties.** Tools with handles, drawing over the world, and fields. **Check:** a tool that lays parts along a curve is made as a plugin with no change to the editor.
4. **The project.** Importers, exporters, checks and templates, with the permissions. **Check:** each permission has a test that fails without it; a check from a plugin runs in `placewright-cli check`.
5. **Ours.** Two of the editor's own tools moved to plugins. **Check:** they do all they did, by the public interface alone.
6. **Getting and making them.** Installing, updating, a project's list, loading again on save, `new-plugin`, and the interface's pages on the documentation site. **Check:** a plugin is made from the site's pages alone by someone who did not build it.
7. **Studio's plugins.** A trial of several that are open source and whose licences allow it, UI Labs among them. **Check:** what runs, what does not and why is written down.
- **Exit test:** a plugin made by someone outside the project is installed from its repository, used in a game and removed, and leaves nothing behind.

## Not in this plan

- Terrain sculpting, an animation editor, solid modelling and a visual interface designer. Models come from Blender, and the rest from Studio, until each has a plan of its own.
- Several people in one world at once. Teams share work through [git](#git-in-the-editor).
- The rest of a git client: what the table there leaves to other tools.
- A shop for plugins or themes, and a promise that plugins made for Studio run.
- Plugins in other languages, or compiled ones.
- Editing scripts in the editor. That is [VS Code's](#scripts-in-vs-code).
- Changing a world that is in a place file.

## Risks

| Risk | Effect | Response |
|---|---|---|
| Something in a place is lost on its way through a folder | Nobody trusts the editor | The round trip of every fixture place is M13's test, before there is an editor |
| Rojo's format changes, or differs from its documentation | The same folder gives two different places | The sample projects are built with each new Rojo release and compared |
| Diffs are large or noisy | The reason for the folder is gone | Writing changes only what changed; the check in M13 slice 4 |
| Large worlds are slow to open | Builders stay in Studio | [Measured](#large-worlds-measured): 50,000 parts open in about a second. The cache is the answer if larger ones are slow |
| A roblox-ts library needs what the engine has not built | M14 stalls on gaps in the engine | The trial of Lunit comes early; gaps go on the [feature list](features/index.md) |
| Two versions of a part are not known to be the same one, as when one side renamed it | A merge makes a copy or loses a change | An instance with an id is matched by it, others by name and place in the tree; what cannot be matched is asked about |
| A beginner is lost between two programs | They give up at their first script | Opening a script always lands on the right file and line; a saved script is seen in the game at once; M15 slice 10 is tested with such a person |
| A plugin does harm | A person's files or logins are taken | Nothing outside the project's tree without a permission that was agreed to, and no installing unasked |
| The plugin interface is fixed too early | Every later change breaks someone's plugin | Two of our own tools use it first; it has a version, and warnings before anything goes |
| The editor grows to be all of Studio | It never ships | What is not in this plan stays out until M15's exit test passes |

## Open questions

1. What is it called? "Studio" alone invites confusion with Roblox's.
2. Does the editor replace the wizard's window, or open it? This plan opens it.
3. Is copying a prefab out in full right for a world with thousands of copies? In size and speed [it is](#large-worlds-measured): 50,000 parts written out are 17 MB and open in about a second. What is left is how a change to a prefab reads in git.
4. Is the editor free and open, as the runtime and the packager are? This plan takes it that it is.
