# The developer wizard

The wizard is a window for developers who would rather not write a project file by hand. It is the binary crate `placewright-wizard`, [M9](roadmap.md#m9-developer-wizard-m)'s, a face on the [packager](packager.md) and not a second packager: every answer it takes is a field of `placewright.toml`, it reads, checks and writes the file with the packager's own functions, and its messages are the packager's. It is drawn with `egui`.

**Proposed:** the steps, the look and everything else in this doc but `egui`.

```text
placewright-wizard [placewright.toml]
```

## Steps

| Step | Holds |
|---|---|
| 1. Project | New project, or open a project file made here or by hand |
| 2. Places | One card for each place: its file, what `inspect` found (instances, scripts, asset references mapped, set aside and unresolved), its id, the players a server takes, and the start place. Add place files by dialog or by dropping them on the window |
| 3. Outputs | A placeholder for slice 4: the outputs and the hosting; until then the file's `[outputs]` are kept as they are |
| 4. Game | The game's name; a placeholder for slice 5's icon and saves |
| 5. Build | A placeholder for slice 6: the build, its log, the report and the output folder |

Back and Next move one step; a step's tab is reached only when every step before it has nothing stopping it: Places needs one place, Game a name the packager accepts. Save writes the project where it was opened or saved, and asks where the first time. A project file dropped on the window is opened; any other file is added as a place.

## State

`state::Wizard` is a plain struct, with no window: the packager's `Project` in memory, where it is saved, what `inspect` found in each place, the step shown, whether it has changed, and the last notice, what was done or why it was refused. The screens draw it and call its functions; the tests call them directly.

- **Adding a place** runs `inspect` on it; a file that is not a place, or not there, is refused with `inspect`'s own message. The first place is the start place and, if the game has no name, names it. Each new place takes the next free id.
- **Saving** writes each place's file from the project file's folder when it is inside it, and in full otherwise; the text is `Project::to_toml`, checked by `project::parse` before it is written. Comments, layout and every field the wizard does not know are kept.
- **Opening** is `project::read` and `inspect` on each place; the notice names the fields kept as written that the wizard does not show.
- The packager gained `Project::new`, a project with no file behind it, and `project::check_name`, its rule for a game's name.

## The look

All styling is in one module, `style`: the colours for light and dark (the system's choice), spacing, titles, cards and buttons (`page_title`, `card`, `primary_button` and the rest). No screen calls a styling library. Inside it the theme and widgets are [`modern-egui`](https://crates.io/crates/modern-egui) 0.3 (MIT or Apache-2.0), with the accent the logo's blue; it is young, has one author and follows one `egui` version, so it is kept behind `style`, and dropping it changes that module alone.

## Dependencies

| Crate | Version | Licence | For |
|---|---|---|---|
| `eframe` (`egui`) | 0.38 | MIT or Apache-2.0 | The window, drawn through `wgpu` |
| `rfd` | 0.18 | MIT | The system's file dialogs |
| `modern-egui` | 0.3 | MIT or Apache-2.0 | The look, inside `style` |
| `egui_kittest` | 0.38 | MIT or Apache-2.0 | Tests only: the screens with no window |

`eframe` 0.38 draws with `wgpu` 30, so the wizard builds a second `wgpu` beside the engine's 31. Only the wizard links them; the server and the browser client do not.

## How it is tested

No test opens a window.

- `tests/state.rs` drives `Wizard` directly: the steps, a file that is not a place refused with the packager's message, ids and the start place, a project saved and read back the same, and a hand-made file with fields the wizard does not know opened, changed, saved twice and still holding them.
- `tests/screens.rs` runs the screens in `egui_kittest`, which runs `egui` with no window, with the dialogs replaced: it clicks New project, adds the Baseplate, drops a second place and a file that is not a place, makes each the start place, types the name, goes to Build and saves, and reads the file back the same. Each step is drawn through `wgpu`, offscreen, to `target/tmp/wizard-steps/<step>.png`, dark, with the places step in light too; a machine with no graphics adapter skips the pictures.
- Tests that use the Baseplate find it at `PLACEWRIGHT_BASEPLATE` or `places/`, and otherwise use a small place of our own.

## Not built yet

- **Slices 4 to 6.** Outputs needs the packager's outputs (the folder, the attached exe, the client, the server files and the browser's) and offers only what it can build; Game needs the icon and saves fields acted on by the packager; Build needs `build` and `build::write` run off the window's thread, their progress shown as a log, the report shown, and the output folder opened. Each step's placeholder is where it goes.
- Starting the real window has not been tried by an automated run; the owner starts it.
