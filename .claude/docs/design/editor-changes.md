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
