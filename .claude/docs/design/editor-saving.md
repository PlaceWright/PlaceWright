# Saving in the editor

Part of the [headless core design](../core-design.md): how what was [changed in the editor](editor-changes.md) comes to the project's files, and what is kept until it does. The rules for the files are in [project folders](project-folders.md#saving-a-place), and why saving is automatic in [editor.md](../editor.md#git-in-the-editor).

## When

Only a place of a project is saved. One that is only looked at cannot be changed.

- **By itself,** a second after the last change and never while a step is open: what is dragged is written once it is let go. **File > Save by itself** turns that off; it is one person's preference, `auto-save`.
- **When asked,** with Ctrl+S. The bar says **not saved** until then.
- **Before the place is let go of.** Closing, quitting and opening another save first, or with saving by hand ask: save, do not save, or cancel. `State::leave` is the one way out.

`Document::is_saved` compares the number of the state the place is in with that of the last save, so undoing back to what was saved is saved too.

What cannot be saved is said in the output, by instance, file and what to do, and the rest is saved. Where another program changed one of the files since the place was opened, nothing is written and the output names the file.

## What was not saved

A moment after each change, before it is saved, what saving would write is kept in `.placewright/recovery`, in one file for each place: each of the project's files that would change, a hash of what is in it now, and what it is to hold. It is taken away once the place is saved or the person does without the changes. So a program that is ended at any time loses at most the step that was not finished, and what was done in the last quarter of a second.

Opening a place that has such a file asks first, with the files listed: **Put them back** writes them and opens the place, and **Do without them** takes them away. Files that were changed since are not written over; the question stays, and says which.

`.placewright/` gets a `.gitignore` of its own when it is first made, so nothing in it comes into the project's git.

## Questions

`State::question` is a question over the window: its words, a list, and answers that each do something to `State`. It can always be cancelled, and no shortcut works meanwhile.

## In code

| Part | What it is |
|---|---|
| `editor::saving` | When a place is saved or kept, for one place |
| `project::Files` | What is to be in the files, and writing it |
| `project::Recovered` | Reading and writing what was kept |

The changes panel, commits and checkpoints are not built.
