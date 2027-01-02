# Saving in the editor

Part of the [headless core design](../core-design.md): how what was [changed in the editor](editor-changes.md) comes to the project's files, and what is kept until it does. The rules for the files are in [project folders](project-folders.md#saving-a-place), and why saving is automatic in [editor.md](../editor.md#git-in-the-editor).

## When

Only a place of a project is saved. One that is only looked at cannot be changed.

- **By itself,** a second after the last change and never while a step is open: what is dragged is written once it is let go. **File > Save by itself** turns that off; it is one person's preference, `auto-save`.
- **When asked,** with Ctrl+S. The bar says **not saved** for as long as something in the place is not in the files.
- **Before the place is let go of.** Closing, quitting and opening another save first, or with saving by hand ask: save, do not save, or cancel. `State::leave` is the one way out.

`Document::is_saved` compares the number of the state the place is in with that of the last save, so undoing back to what was saved is saved too.

## What cannot be saved

The rest is saved, and the place stays **not saved** until the change is taken back, or can be saved after all. `Document::refused` says what it is, by instance, file and what to do. So do the output, once for each, and the bar's **not saved**. Nothing is tried again until something else is changed or the person asks. Leaving the place lists it, and asks whether to try again or to do without.

Where another program changed one of the files since the place was opened, nothing is written, and that is the reason given.

## What was not saved

A moment after each change, before it is saved, what saving would write is kept in `.placewright/recovery`, in one file for each place: each of the project's files that would change, a hash of what is in it now, and what it is to hold. Where no file can take all of it the whole place is kept there too, as `project::whole_place` writes it. It is taken away once the place is saved or the person does without the changes. So a program that is ended at any time loses at most the step that was not finished, and what was done in the last quarter of a second.

Opening a place that has such a file asks first, with the files listed: **Put them back** writes them and opens the place, and **Do without them** takes them away. What no file could take is then made again in the open place, as one step to take back, and is as little saved as before: `editor::recovering` finds what differs from the place that was kept and changes that alone. What a place file does not hold, such as a part's `CollisionFidelity`, is not among it. Files that were changed since are not written over; the question stays, and says which.

`native::files::own_folder` makes `.placewright/` with an ignore file of its own, so nothing in it comes into the project's git.

## Questions

`State::question` is a question over the window: its words, a list, and answers that each do something to `State`. It can always be cancelled, and no shortcut works meanwhile.

## In code

| Part | What it is |
|---|---|
| `editor::saving` | When a place is saved or kept, for one place |
| `project::Files` | What is to be in the files, and writing it |
| `editor::recovering` | Making a place what one that was kept is |
| `project::Recovered` | Reading and writing what was kept |

The changes panel, commits and checkpoints are not built.
