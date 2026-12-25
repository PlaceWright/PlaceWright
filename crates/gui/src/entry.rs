//! What typing needs of the machine the player is on, and what the machine tells of it:
//! the clipboard, the input method that composes text, and the on-screen keyboard. A
//! host serves [`Gui::entry`] after each frame and hands over what its system says with
//! [`Gui::hand`].

use placewright_core::input::InputEvent;
use placewright_core::InstanceId;

use crate::Gui;

/// The clipboard that the keys for copying, cutting and pasting use.
pub trait Clipboard {
    fn put(&mut self, text: &str);
    /// The text on it, if there is any.
    fn text(&mut self) -> Option<String>;
}

/// A clipboard of the interface's own, for a host that gives it none.
#[derive(Debug, Default)]
pub(crate) struct Kept(String);

impl Clipboard for Kept {
    fn put(&mut self, text: &str) {
        text.clone_into(&mut self.0);
    }

    fn text(&mut self) -> Option<String> {
        Some(self.0.clone())
    }
}

/// What a system does to the text being typed other than by keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// An input method is composing this, which is shown where the caret is and is not in
    /// `Text` yet. An empty one takes back what was composed.
    Compose {
        text: String,
        /// The part of it that is being chosen, or the caret where both ends are one, in
        /// bytes. None hides the caret.
        clause: Option<(usize, usize)>,
    },
    /// The input method is done, and this is what it made.
    Commit(String),
    /// This was pasted.
    Paste(String),
    /// What is selected was cut: the host has it from [`Gui::selected`].
    Cut,
}

macro_rules! numbered {
    ($(#[$about:meta])* $name:ident { $first:ident, $($item:ident),* $(,)? }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name {
            #[default]
            $first,
            $($item,)*
        }

        impl $name {
            pub(crate) fn from_number(number: u32) -> $name {
                const ALL: &[$name] = &[$name::$first, $($name::$item),*];
                ALL.get(number as usize).copied().unwrap_or_default()
            }
        }
    };
}

numbered!(
    /// What a text box is for, which picks the keyboard: the items of `TextInputType`.
    TextKind {
        Default,
        NoSuggestions,
        Number,
        Email,
        Phone,
        Password,
        PasswordShown,
        Username,
        OneTimePassword,
        NewPassword,
        NewPasswordShown,
        AlphanumericCode,
    }
);

numbered!(
    /// What the on-screen keyboard's return key says: the items of `ReturnKeyType`.
    ReturnKey { Default, Done, Go, Next, Search, Send }
);

/// The text box being typed in, for a host to serve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub id: InstanceId,
    /// Another number says that what an input method was composing is over: typing began,
    /// or the box took what was composed as it stood.
    pub session: u64,
    /// How many times a finger asked for the keyboard. None did where it is 0.
    pub taps: u32,
    pub kind: TextKind,
    pub return_key: ReturnKey,
    pub multi_line: bool,
    /// Whether the player can change the text, and not only select it.
    pub editable: bool,
    /// Where the caret is in the window, in the interface's pixels: its corner and its
    /// size. None while the box is not to be seen.
    pub caret: Option<[f32; 4]>,
}

impl Gui {
    /// Hands over what the system did to the text being typed. It is done when the event
    /// this returns is delivered, which puts it in order with the keys: the host pushes
    /// that event, and no other in its place.
    #[must_use = "the edit is made when the event is delivered"]
    pub fn hand(&mut self, edit: Edit) -> InputEvent {
        if self.is_attached() {
            self.edits.push_back(edit);
        }
        InputEvent::EDIT
    }
}
