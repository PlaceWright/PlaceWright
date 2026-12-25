//! Edits of the text box that is typed in, as the host's system makes them.

use placewright_gui::Edit;
use placewright_script::Runtime;

/// Makes an edit of the text box that is typed in, in its turn among the keys. While the
/// core menu is open, or no box is typed in, nothing is.
pub fn edit(runtime: &Runtime, menu_open: bool, edit: Edit) {
    if menu_open || !runtime.is_typing() {
        return;
    }
    let due = runtime.gui().hand(edit);
    runtime.push_input(due);
}
