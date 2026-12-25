# The developer wizard

The wizard is a window for developers who would rather not write a project file by hand. It is the crate `placewright-wizard`, whose program is `PlaceWright` (`PlaceWright.exe` in a [release](release.md)), [M9](roadmap.md#m9-developer-wizard-m)'s, a face on the [packager](packager.md) and not a second packager: every answer it takes is a field of `placewright.toml`, it reads, checks and writes the file with the packager's own functions, and its messages are the packager's. It is drawn with `egui`.

**Proposed:** the steps, the look and everything else in this doc but `egui`.

```text
PlaceWright [placewright.toml]
```

On Windows a release build is a window program (`windows_subsystem = "windows"`), so it opens no console; built with debug assertions, as `cargo run -p placewright-wizard` builds it, it is a console program. Its window and taskbar icon is the mark, `crates/wizard/icon/placewright.png`.

## Steps

| Step | Holds |
|---|---|
| 1. Project | New project, or open a project file made here or by hand |
| 2. Places | One card for each place: its file, what `inspect` found (instances, scripts, asset references mapped, set aside and unresolved), the start place and the players a server takes. With several places, each has its id: a field filled in with [what the scripts say](packager.md#which-id-each-place-has), how sure that is and why under it, and, where another is typed, a button that takes the scripts' again. An id that is empty, no id or another place's says so and stops the step. Below are the clues that disagree, the teleports whose id cannot be told and the ids no place has. A game of one place is asked for no id. Add place files by dialog or by dropping them on the window |
| 3. Assets | What the places and their scripts name by id, [as the packager finds it](packager.md#the-games-own-assets): how many there are, are ready and are missing, as three numbers; what the engine has its own of is not shown. Words are kept few: how to get a key, the cache, ids by hand and files by hand are folded shut, and a download shows a progress bar. The API keys, Download, Retry and Stop, the cache with its size and place, and Clear. Add ids by hand: the lines of scripts whose ids could not be told, with why, the numbers not taken as ids, a field to type or paste ids in, and those added, each with Remove. The assets folder, with Open and Look again. Then a row for each asset, in three lists, missing, possible and with a file: its kind, its uses, how it stands or why it failed, Attach a file, for a reference with no id too where [a file can be named for it](packager.md#references-with-no-id), and Download again. A possible one has a tick to take away when it is no asset |
| 4. Outputs | The single-player game: not made, the exe with its pack beside it, or one exe with the pack attached; the Linux program always has it attached. The hosted game: the client, the server (these and the single-player game for each platform the runtimes hold) and the browser client, offered only with the server and dropped with it. Hosting, shown with the client or the server: one machine or many (`outputs.hosting`, `run` or `agents`); where players join (`outputs.coordinator`); with many, where the host machines join the coordinator if not there (`outputs.coordinator-for-hosts`) |
| 5. Game | Three cards that fit the window as it opens with no scrolling, one line a setting, with what each means in its hover text and in that of the question mark after it, which a click shows at once. Details: the game's name, its version (`game.version`) and its icon (`game.icon`, chosen by dialog and checked by the packager's own reading of it). Options, beside it, of the single-player game and both clients: Fullscreen default (`options.fullscreen`, on) and Hide Core Menu (`options.hide-core-menu`, off), see [the core menu](design/core-menu.md); and Chat (`options.chat`, on) and Player list (`options.player-list`, on), each of which, turned off, leaves the feature and its button in the top bar out of the game. The same card has Players choose their look (`avatar.choose`, on), for [a player's own look](design/appearance.md#a-players-own-look); the rest of `[avatar]` is written in the project file. Saves, below: where the single-player game and the client keep a player's saves (`game.player-saves`: in the player's application data under the game's name, in a folder of the player's application data named there, or in one beside the game's exe), with the folder's field off while it is the game's name, and the hosted server's save folder (`game.saves`) |
| 6. Build | The runtimes folder and what it holds, the output folder (`build` beside the project file unless one is chosen), Build, its log line by line, the packager's report, and a button that opens the output folder |

The buttons at the window's bottom are Back, Save, in a quiet green, and Next; what was done or refused is a line above them, there only when there is something to say. Back and Next move one step; a step's tab is reached only when every step before it has nothing stopping it: Places needs one place, and with several an id of its own for each, Assets no two files for one id (a missing asset stops nothing), Outputs what the packager can build together (its own rules and words: something to build, the browser client with the server, a client or a server for many machines with an address, addresses that are ones), Game a name the packager accepts, an icon it can read, and a save folder and version that are ones (`project::check_player_saves`, `check_version`). `outputs.sign` is not shown and is kept as written. Save writes the project where it was opened or saved, and asks where the first time. A project file dropped on the window is opened; any other file is added as a place, or, on the Assets step, attached to the asset it is named for.

## State

`state::Wizard` is a plain struct, with no window: the packager's `Project` in memory, where it is saved, what `inspect` found in each place, the step shown, whether it has changed, and the last notice, what was done or why it was refused. The screens draw it and call its functions; the tests call them directly.

- **Adding a place** runs `inspect` on it; a file that is not a place, or not there, is refused with `inspect`'s own message. The first place is the start place and, if the game has no name, names it.
- **Ids of places** (`state/place_ids.rs`) are the packager's guesses until the developer types one. They are worked out again whenever a place comes or goes, the start place changes or an id is typed, with those typed taken as right, so typing one may settle another. The scripts are read once, by `inspect`, when the place is added. An id a project file gives counts as typed. **Proposed:** the button, and ids typed being clues for the rest.
- **Saving** writes each place's file from the project file's folder when it is inside it, and in full otherwise; the text is `Project::to_toml`, checked by `project::parse` before it is written. Comments, layout and every field the wizard does not know are kept.
- **Opening** is `project::read_unfinished`, so a file whose places have no ids yet opens with them filled in, and `inspect` on each place; the notice names the fields kept as written that the wizard does not show.
- **Building** is `build::run`, the three calls `placewright-cli build` makes, `Runtimes::check`, `build` and `outputs::write`, with this program's build id (`placewright_roles::BUILD_ID`), run on a thread of its own. Build saves the project first, asking where if it has no file, and builds the file as saved, so it makes what the command makes from it. Each frame takes the lines the thread has said; at the end the packager's report (`outputs::report`, the command's lines) is shown, or why it failed. A build that made nothing, as when no runtime is there, is told of as one that failed, and one that skipped part says so. The runtimes are looked for in `runtimes` beside the wizard, as the command looks beside itself.
- **Assets.** The list is made again from the folder after each file fetched or attached and by Look again. Download saves the project first, as the folder is beside it, keeps a key that is typed and not yet added (a key's name is optional, and tells several keys apart: with none it is kept as `My account`, then `Key 2` and so on), and runs [the downloader](packager.md#downloading-assets) on threads of its own. It asks for each asset with no file that has not failed for good since the project was opened; Retry asks for those too. When what came needs assets in its turn, as a union its parts, a model its images, a decal its image and a font family its fonts, the download goes on to those. Download again fetches one anew, past the cache. A video that a build [converts](design/video.md#converting) says so beside its name, or why it cannot be; the project file's `assets.ffmpeg` is kept, and has no input here.
- **Ids by hand** are read from anything pasted: numbers, references and an asset's page, apart by anything, and `100-120` for a range of up to 1,000. They are kept in the project (`assets.extra-ids`), as is each possible one unticked (`assets.skipped-ids`), once it is saved. What is not an id is named with the packager's reason; the rest is added all the same.
- **API keys** are the user's, for every project. Each has a name; saving one under a name in use replaces it. A key kept is shown by its last four characters alone, and one the service refused says so. When refused assets' owners are known, the step counts them by owner and asks for a key that reaches them.
- The packager gained `Project::new`, a project with no file behind it, `project::check_name`, its rule for a game's name, and `check_outputs`, `check_coordinator`, `outputs::report` and `Runtimes::beside` for the steps above.

**Proposed:** the server's platforms being those the runtimes hold rather than a choice; Build saving first; the file manager opened with `explorer`, `open` or `xdg-open`.

## Where keys are kept

| System | Place |
|---|---|
| Windows | Credential Manager, an entry for each key |
| macOS | The keychain, the same |
| Others | `$XDG_CONFIG_HOME/PlaceWright/api-keys`, or under `~/.config`: a file with mode 0600 |

The system's own store is used where one is always there; on Linux a secret service may not be, and would bring D-Bus with it. A key is never written to a project, a pack, the cache or a log, and printing one for debugging shows nothing of it.

## The look

All styling is in one module, `style`: the colours for light and dark (the system's choice), spacing, titles, cards, settings and buttons (`page_title`, `card`, `card_pair`, `setting`, `primary_button` and the rest). No screen calls a styling library. Inside it the theme and widgets are [`modern-egui`](https://crates.io/crates/modern-egui) 0.3 (MIT or Apache-2.0), with the accent the logo's blue; it is young, has one author and follows one `egui` version, so it is kept behind `style`, and dropping it changes that module alone.

## Dependencies

| Crate | Version | Licence | For |
|---|---|---|---|
| `eframe` (`egui`) | 0.38 | MIT or Apache-2.0 | The window, drawn through `wgpu` |
| `rfd` | 0.18 | MIT | The system's file dialogs |
| `modern-egui` | 0.3 | MIT or Apache-2.0 | The look, inside `style` |
| Noto Emoji and `emoji-icon-font`, with `egui`'s `monochrome_emoji_fonts` | | OFL 1.1; MIT | The pictures on buttons, which `style` chooses by a button's words |
| `keyring` | 4.2 | MIT or Apache-2.0 | The system's credential store; Windows and macOS alone |
| `egui_kittest` | 0.38 | MIT or Apache-2.0 | Tests only: the screens with no window |

`eframe` 0.38 draws with `wgpu` 30, so the wizard builds a second `wgpu` beside the engine's 31. Only the wizard links them; the server and the browser client do not.

## How it is tested

No test opens a window.

- `tests/all/state.rs` drives `Wizard` directly: the steps, a file that is not a place refused with the packager's message, ids and the start place, a project saved and read back the same, and a hand-made file with fields the wizard does not know opened, changed, saved twice and still holding them.
- `tests/all/place_ids.rs` drives the ids: filled in from the scripts, typed over a digit at a time, empty, wrong and the same twice, taken back, asked for when they cannot be told, and written to a file that had none.
- `tests/all/assets.rs` drives the Assets step with a stand-in downloader, a cache of the test's own and keys in memory: listing, downloading, retrying, a second project served from the cache, attaching, dropping and clashing files, several keys, assets counted by owner, ids added by hand and possible ones left out, and no file written holding a key. It checks both key stores, the system's under a name of its own that is taken away after.
- `tests/all/build.rs` builds every combination of outputs the Outputs step offers, 32 with one machine and many for each that has the client or the server (the thirty-third, nothing, is refused with the packager's words), each on its own build thread at once, from runtimes of a few bytes, and finds every output made and nothing skipped. It also checks the choices the packager cannot build are not offered, a build refused until the project is saved and failing with the packager's words for runtimes of another build, and the icon, both save folders and the version kept in the file, a save folder or version that cannot be one stopping the Game step in the packager's words.
- `tests/all/screens.rs` runs the screens in `egui_kittest`, which runs `egui` with no window, with the dialogs and the file manager replaced: it clicks New project, adds the Baseplate, drops a second place and a file that is not a place, makes each the start place, ticks every output and types where players join, chooses many machines, types where the hosts join and goes back to one machine, hides the core menu and has the game start in a window, types the name, chooses an icon of 512 pixels, types a version, chooses saves beside the exe and names their folder, types the server's save folder, chooses the runtimes and the output folder, clicks Build, which asks where to save, waits for the report, opens the output folder (noted, not opened), and reads the file back the same. It then makes the outputs with the command's three calls from that file into another folder and finds the same files, byte for byte, and, on Windows, where a small program of Windows' own stands in for the player runtime, the game's exe carrying the icon made 256 pixels and version information with the game's name and version. Another lays the Game step out at the size the window opens at, turns the mouse wheel over it and finds that nothing moves, and reads a setting's hover text. One more shows two places' ids, types over one and takes it back. Three more drive the Assets step: typing a key, downloading and attaching the rest; adding ids by hand and unticking one that is none; and adding a key for a group's assets. Each step is drawn through `wgpu`, offscreen, to `target/tmp/wizard-steps/<step>.png`, dark, with the Game step in light; a machine with no graphics adapter skips the pictures.
- Tests that use the Baseplate find it at `PLACEWRIGHT_BASEPLATE` or in `fixtures/places/`.

## Not built yet

- **The exit test**, on a clean machine: the wizard and the packager shipped together with their runtimes, and a developer making the Baseplate's outputs with no command typed.
- Starting the real window, its dialogs and the file manager has not been tried by an automated run; the owner starts it.
