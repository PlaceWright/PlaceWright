# Changing a place in the editor

Part of the [headless core design](../core-design.md): how `crates/editor` changes a place. Its window is in [the editor's window](editor-window.md), and what the whole editor is to be in [editor.md](../editor.md).

## One way in

A place is changed by `State::edit(name, |edit| ..)` and no other way: the panels, the view's tools and plugins all go through it. `Edit` has what can be done: properties, attributes, tags, making, copying, moving in the tree, deleting, moving by the pivot and scaling. If any of it fails none of it is done, and the output says why.

- What one call does is one step to undo. A tool that changes something as the pointer moves calls `State::begin(name)` first, and all until `finish` is one step. The window finishes it when the pointer lets go, and Esc takes it back.
- `History` keeps what each stored property was and became, and where each instance was among its parent's children. A property changed again and again in one step is kept once. A thousand steps are kept.
- An instance that is deleted only leaves the tree, so that it is the same one when that is undone.
- Each state of the place has a number, and undoing to a state gives its number again. `History::first` is what the place was when it was opened, of all that was changed since.
- A service is not moved, deleted, copied or renamed, nor is what a place has one of, such as the terrain.

`core`'s `DataModel::put_back` and `put_among` are there for this: they put back what was not set at all, and an instance's place among others, which scripts cannot.

## Properties

A field of the registry draws a property and changes it: `words`, `typed`, `switch`, `choice`, `colour`, `instance` and `tag`. Of several instances, one value that is not the same for all is shown as `different`, and a new value goes to all of them.

What is typed is in the form it is shown in, with all its digits (`values::typed` and `values::read`). It is taken with Enter, Tab or a click elsewhere, and left with Esc, and it goes to what was selected when the typing began. An instance is picked by a click in the view or the explorer.

## The explorer

Rows are dragged to another row to change their parent. F2 names an instance in its row. The right button opens the **Edit** menu, there and in the view.

## Building in the view

`building` has what is done to several things at once, such as `State::insert`, `paste`, `duplicate_selected`, `group_selected` and `turn_selected`, and `Group`, things that are moved as one. `handles` is the arithmetic of a handle: where a ray comes nearest to a line, and how far round an axis it is. The tools **Move**, **Resize** and **Turn** are in `built_in/build.rs`, and the actions in `built_in/arrange.rs`.

- **Handles.** An arrow, a square or a ring for each axis, with the axis's letter, so that none is told by its colour alone. Each is named, as `Move along +X` is, and can be come to with Tab and pulled with the arrow keys.
- **Steps.** A stud and 15 degrees to begin with, set in **File > Preferences**. Steps are of how far a thing is moved from where it was. While something is moved or turned, Shift does without them, or with them where they are off.
- **Axes.** The world's, or with Ctrl+L those of the last thing selected. A part is always resized along its own.
- **Resizing.** The side is pulled and the other stays. Ctrl pulls both, and Shift keeps the shape. A model and several things grow every way alike.
- **Dragging** with the select tool rests the thing on the surface under the pointer. What is inserted or pasted lands there too, or in the middle of the view when the pointer is elsewhere.
- Each picture of a drag is worked out from how things were when it began, by `State::edit_anew`, so that nothing drifts.
- What is copied is kept in a tree of its own, and a reference between two things that are copied together joins the copies.

A property has no entry in a menu: the menus hold tools, and the properties panel has the rest. `Anchored` and `Locked` are switched so often that they have keys, as in Studio, and their names in the panel tell of them.

| Keys | What they do |
|---|---|
| Ctrl+1 to Ctrl+4 | Select, move, resize, turn |
| Ctrl+I | The list of every class, to insert one |
| Ctrl+C, X, V, D, Shift+V | Copy, cut, paste, duplicate, paste into what is selected |
| Ctrl+G, Ctrl+Alt+G, Ctrl+U | Group as a model or a folder, ungroup |
| Ctrl+R, Ctrl+T | Turn or tilt a quarter of a turn |
| Alt+A, Alt+L | Switch `Anchored`, `Locked` |
