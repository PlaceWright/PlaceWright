# Images, sounds and other assets

A place file does not hold your images, sounds and meshes. It names them by id, as `rbxassetid://123456`. A built game fetches nothing by id as it runs, so each one must be a file in your project before you build.

If you keep your game as [a folder of files](project-file.md#a-place-that-is-a-folder), you can also name an image or a sound [by its file](#name-a-file-by-its-path) and need no id.

PlaceWright finds those ids in your places' properties and in your scripts, including ids a script joins together. The wizard's **Assets** step lists them all.

## Download your own

1. In Roblox's [Creator Dashboard](https://create.roblox.com/dashboard/credentials), make an API key with the permission `legacy-asset:manage`. Add `asset:read` too, and the wizard can tell you whose an asset is when it is refused.
2. In the wizard's Assets step, paste the key and press **Download**.

The key reaches what its account can use, in that account's groups too. You can add several keys. An asset that belongs to someone else, or to Roblox, is refused: supply a file of your own for it. Use only assets that you have the right to use outside Roblox.

Downloads are kept in `%LOCALAPPDATA%\PlaceWright\assets` for all your projects, so nothing is fetched twice.

## Where the files are

The files are in `assets` beside your project file. Each is named for its id, such as `123456.png` or `123456.ogg`, so you can also put them there by hand. A file with any other name is [named by its path](#name-a-file-by-its-path).

| Kind | Files used |
|---|---|
| Images | PNG, JPEG, BMP, TGA, GIF and WebP |
| Sounds | WAV, Ogg Vorbis, MP3 and FLAC |
| Meshes | Roblox mesh files, as downloaded. FBX and glTF are not |
| Models, animations, unions, clothing | `.rbxm` and `.rbxmx` |
| Fonts | Font files |
| Videos | WebM with VP8 and Vorbis. Others are converted, if you have [`ffmpeg`](https://ffmpeg.org) |

What Roblox ships with its own programs, such as the default sky, the character and its sounds, is replaced by PlaceWright's own originals.

## Name a file by its path

Put `door.png` in `assets/images`, and write `asset://images/door.png` wherever an id goes, in a property or in a script:

```lua
door.Texture = "asset://images/door.png"
```

It works at once, with no upload and no Roblox account, when you run the game from its source and in everything you build. Roblox Studio does not know such a name: see [how to use your files there](#use-your-files-on-roblox).

- Write the path as the file is called, with its ending. Capital letters count, on Windows too.
- A script may put a path together as it runs. Every file in `assets` is in your game.
- Whole models are still loaded by their id. Images, sounds, videos, meshes, animations and fonts work by path.
- The folders `rbxasset`, `rbxgameasset`, `rbxthumb`, `details`, `bundles`, `outfits` and `users` in `assets` have uses of their own. Keep your files out of them.

To see what uses each file and which are used nowhere:

```sh
placewright-cli assets placewright.toml
```

To rename a file together with everything that names it:

```sh
placewright-cli assets rename placewright.toml images/door.png doors/front.png
```

It changes your scripts, `.json` files and `.rbxm` models, and renames nothing if the file is named somewhere it cannot change, such as in a `.rbxlx` file. It also tells you of lines that put a path together, which you have to look at yourself.

### In the editor

The editor has an **Assets** panel, a tab below the view.

- **Add files** by dropping them on the window, or with **Add…**. They are copied into the folder for their kind, such as `assets/images/`.
- **Use one** in a property with the small button beside it, then click the asset. For a script, **Copy path** copies its name.
- **Rename one** by typing another path in its details. You see every file that will change before anything does.
- **Find what you can delete** with **Used nowhere** in the list beside the search. Such a file still goes into your game, as a script may put its name together. The editor deletes nothing itself.

## Use your files on Roblox

You need this only if you also want your game on Roblox. In the editor, all of it is in **Assets > Upload to Roblox…**; the steps here are for the command line. PlaceWright uploads the files you name by path to your own account or group, and keeps the id each was given.

1. Make an API key on your own account with the permissions `asset:read` and `asset:write`, and `legacy-asset:manage` too if you upload meshes. Add it in the wizard's Assets step, or set it as `PLACEWRIGHT_ROBLOX_API_KEY`. Never put it in your project.
2. See what would be sent. The number is your user id, from the address of your Roblox profile. For a group, give `--group` and the group's id.

   ```sh
   placewright-cli assets upload placewright.toml --user 1234567
   ```

3. Give the same command with `--yes` to send the files.
4. Write a place to open in Studio, with the ids in place of the paths:

   ```sh
   placewright-cli export placewright.toml "My Game.rbxl"
   ```

Your own files keep the paths. `export` lists what it could not turn into an id, such as a path that a script puts together.

The ids are in `assets.lock.toml` beside your project file. Keep it in git: your team then uploads each file once, and a second upload sends only what you changed. There is no key in it.

| Flag of `assets upload` | Does |
|---|---|
| `--yes` | Sends the files. Without it nothing is sent |
| `--user <id>`, `--group <id>` | Who is to own them. Needed the first time, or once you have uploaded to several |
| `--place <id>` | Takes the files one place uses, in place of the whole game's |
| `--file <path>` | Takes this file, used or not. Can be given several times |
| `--id <path>=<id>` | Says that a file is on Roblox already, under this id |
| `--anew <path>` | Sends a file again that Roblox refused, or that may or may not have arrived |
| `--key-name <name>` | Uses the key you gave this name in the wizard |

- **Roblox checks each upload** and may refuse it. `placewright-cli assets placewright.toml` shows where each file stands.
- **Limits:** 20 MB a file. Images must be under 8000 pixels a side and sounds at most 7 minutes. Roblox takes 100 sounds a month from a verified account, and 10 from another.
- **Nothing is paid.** An upload that would cost Robux fails.
- **Videos:** Roblox takes MP4 or MOV, and your game plays WebM. Keep both under one name, as `intro.webm` and `intro.mp4`, and name the WebM.
- **Meshes:** keep the FBX or glTF a mesh was made from beside it under the same name, with one mesh in it.
- **Fonts and whole models** are not uploaded.

If you sync your folder into Studio with Rojo, Studio sees no picture at a path. Write the ids into your scripts and files instead:

```sh
placewright-cli assets write-ids placewright.toml --yes
```

From then on they name the ids. Your game still finds the files, as long as you keep `assets.lock.toml`.

## An id that was missed, or is none

A script can make an id in a way that cannot be followed. Add such ids by hand in the Assets step, or as `extra-ids` in the [project file](project-file.md#assets). A number wrongly taken as an asset can be unticked, or listed in `skipped-ids`.
