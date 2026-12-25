//! What the system does for a text box that is typed in: the clipboard, the input method
//! that composes text, and the on-screen keyboard. The interface says what it needs
//! ([`Entry`]); this asks the window and the system for it.

use placewright_gui::{Clipboard, Edit, Entry};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::Window;

/// The system's clipboard, and one of our own while the system gives none.
#[derive(Default)]
pub struct SystemClipboard {
    /// Opened when it is first used. A connection to the system that fails once is not
    /// tried again.
    system: Option<Option<arboard::Clipboard>>,
    kept: String,
}

impl SystemClipboard {
    fn system(&mut self) -> Option<&mut arboard::Clipboard> {
        self.system
            .get_or_insert_with(|| arboard::Clipboard::new().ok())
            .as_mut()
    }
}

impl Clipboard for SystemClipboard {
    fn put(&mut self, text: &str) {
        let put = self.system().map(|system| system.set_text(text));
        if !matches!(put, Some(Ok(()))) {
            text.clone_into(&mut self.kept);
        }
    }

    fn text(&mut self) -> Option<String> {
        match self.system() {
            // One that holds a picture has no text to give.
            Some(system) => system.get_text().ok(),
            None => Some(self.kept.clone()),
        }
    }
}

/// What is to be asked of the window and the system.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    /// Lets the input method have the keys, or no longer.
    Method(bool),
    /// Drops what the input method composes: the box has taken it as it stood.
    Restart,
    /// The caret is here, in the interface's pixels, for the list of candidates to be
    /// by it.
    Caret([f32; 4]),
    /// Brings the on-screen keyboard up, or puts it away.
    Keyboard(bool),
}

/// What changed of the box that is typed in since it was last served.
fn orders(before: Option<&Entry>, now: Option<&Entry>, composing: bool) -> Vec<Order> {
    let mut orders = Vec::new();
    let before = before.filter(|entry| entry.editable);
    let now = now.filter(|entry| entry.editable);
    match (before, now) {
        (None, Some(_)) => orders.push(Order::Method(true)),
        (Some(_), None) => orders.push(Order::Method(false)),
        (Some(before), Some(now)) if before.session != now.session && composing => {
            orders.push(Order::Restart);
        }
        _ => {}
    }
    let fresh = !orders.is_empty();
    if let Some(caret) = now.and_then(|now| now.caret) {
        if fresh || before.and_then(|before| before.caret) != Some(caret) {
            orders.push(Order::Caret(caret));
        }
    }
    let taps = |entry: Option<&Entry>| entry.map_or(0, |entry| entry.taps);
    let same = before.map(|entry| entry.id) == now.map(|entry| entry.id);
    if taps(now) > 0 && (!same || taps(now) != taps(before)) {
        orders.push(Order::Keyboard(true));
    } else if taps(before) > 0 && taps(now) == 0 {
        orders.push(Order::Keyboard(false));
    }
    orders
}

/// Serves the text box that is typed in, frame after frame.
#[derive(Default)]
pub struct TextEntry {
    served: Option<Entry>,
    /// Whether the input method is composing, so that keys are its own.
    composing: bool,
    /// Whether it was told to drop what it composed, whose end it may still tell of
    /// before the next frame.
    dropped: bool,
    modifiers: ModifiersState,
    /// Asks nothing of the system: a hidden run.
    quiet: bool,
    keyboard: keyboard::Keyboard,
    /// What of the window the on-screen keyboard was last told to cover.
    covered: Option<[f32; 4]>,
}

impl TextEntry {
    /// One for a window that is `hidden`, or not.
    pub fn new(hidden: bool) -> TextEntry {
        TextEntry {
            quiet: hidden,
            ..TextEntry::default()
        }
    }

    /// The clipboard for a game in this window. A hidden run leaves the user's alone.
    pub fn clipboard(&self) -> Option<Box<dyn Clipboard>> {
        (!self.quiet).then(|| Box::new(SystemClipboard::default()) as Box<dyn Clipboard>)
    }

    pub fn modifiers(&mut self, now: ModifiersState) {
        self.modifiers = now;
    }

    /// Whether a key's event is the input method's, which the game does not hear. One let
    /// go of is never kept from it.
    pub fn takes_key(&self, event: &KeyEvent) -> bool {
        self.takes(event.state, &event.logical_key)
    }

    fn takes(&self, state: ElementState, key: &Key) -> bool {
        state == ElementState::Pressed && (self.composing || *key == Key::Named(NamedKey::Process))
    }

    /// Whether a key types a character. With the Command key it asks for something.
    pub fn types(&self) -> bool {
        !self.modifiers.super_key()
    }

    /// What the input method did, as an edit of the box.
    pub fn heard(&mut self, event: &Ime) -> Option<Edit> {
        let cancelled = Edit::Compose {
            text: String::new(),
            clause: None,
        };
        match event {
            Ime::Enabled => {
                // It asks where the caret is anew.
                if let Some(served) = &mut self.served {
                    served.caret = None;
                }
                None
            }
            Ime::Preedit(text, clause) => {
                self.composing = !text.is_empty();
                Some(Edit::Compose {
                    text: text.clone(),
                    clause: *clause,
                })
            }
            Ime::Commit(text) => {
                self.composing = false;
                (!self.dropped).then(|| Edit::Commit(text.clone()))
            }
            Ime::Disabled => std::mem::take(&mut self.composing).then_some(cancelled),
        }
    }

    /// After a frame: serves the box that is typed in now. `scale` is how many of the
    /// window's pixels one of the interface's is. Returns what the on-screen keyboard
    /// covers of the window, in the interface's pixels, where that changed.
    pub fn serve(
        &mut self,
        now: Option<Entry>,
        window: &Window,
        scale: f32,
    ) -> Option<Option<[f32; 4]>> {
        self.dropped = false;
        if self.quiet {
            return None;
        }
        for order in orders(self.served.as_ref(), now.as_ref(), self.composing) {
            match order {
                Order::Method(on) => {
                    self.dropped |= !on && self.composing;
                    self.composing &= on;
                    window.set_ime_allowed(on);
                }
                Order::Restart => {
                    self.composing = false;
                    self.dropped = true;
                    window.set_ime_allowed(false);
                    window.set_ime_allowed(true);
                }
                Order::Caret(caret) => {
                    let [x, y, wide, high] = caret.map(|n| f64::from(n * scale));
                    window.set_ime_cursor_area(
                        PhysicalPosition::new(x, y),
                        PhysicalSize::new(wide, high),
                    );
                }
                Order::Keyboard(up) => self.keyboard.ask(window, up),
            }
        }
        self.served = now;
        let covers = self.keyboard.covers(window, scale);
        let changed = covers != self.covered;
        self.covered = covers;
        changed.then_some(covers)
    }
}

/// The touch keyboard of Windows, through the interface it has for a program with a
/// window of its own.
#[cfg(windows)]
mod keyboard {
    use windows::core::factory;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::IInputPaneInterop;
    use windows::UI::ViewManagement::InputPane;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    #[derive(Default)]
    pub struct Keyboard {
        /// Had once it is first asked for, and asked of from then on.
        pane: Option<InputPane>,
    }

    #[allow(unsafe_code)]
    fn pane(window: &Window) -> Option<InputPane> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let interop = factory::<InputPane, IInputPaneInterop>().ok()?;
        // SAFETY: the handle is of a window that is open for as long as it is borrowed.
        unsafe { interop.GetForWindow(HWND(handle.hwnd.get() as *mut _)) }.ok()
    }

    impl Keyboard {
        /// Asks for the keyboard to come up or to go. Windows shows it for a finger and
        /// as the player's settings have it, so either may come to nothing.
        pub fn ask(&mut self, window: &Window, up: bool) {
            if self.pane.is_none() && up {
                self.pane = pane(window);
            }
            if let Some(pane) = &self.pane {
                let _ = if up { pane.TryShow() } else { pane.TryHide() };
            }
        }

        /// What of the window it covers, in the interface's pixels.
        pub fn covers(&self, window: &Window, scale: f32) -> Option<[f32; 4]> {
            let rect = self.pane.as_ref()?.OccludedRect().ok()?;
            // It is told in the screen's pixels at 100%.
            let display = window.scale_factor() as f32;
            let corner = window.inner_position().ok()?;
            let size = window.inner_size();
            super::covered(
                [rect.X, rect.Y, rect.Width, rect.Height].map(|n| n * display),
                [corner.x as f32, corner.y as f32],
                [size.width as f32, size.height as f32],
            )
            .map(|part| part.map(|n| n / scale))
        }
    }
}

/// Elsewhere the desktop itself brings its keyboard up, for a window that lets an input
/// method in, and tells of nothing.
#[cfg(not(windows))]
mod keyboard {
    use winit::window::Window;

    #[derive(Default)]
    pub struct Keyboard;

    impl Keyboard {
        pub fn ask(&mut self, _: &Window, _: bool) {}

        pub fn covers(&self, _: &Window, _: f32) -> Option<[f32; 4]> {
            None
        }
    }
}

/// What a keyboard on the screen covers of a window: its corner in it and its size. Both
/// are given in the screen's pixels.
#[cfg_attr(not(windows), allow(dead_code))]
fn covered(keyboard: [f32; 4], corner: [f32; 2], size: [f32; 2]) -> Option<[f32; 4]> {
    let [mut from, mut to] = [[0.0; 2]; 2];
    for axis in [0, 1] {
        let start = keyboard[axis] - corner[axis];
        from[axis] = start.clamp(0.0, size[axis]);
        to[axis] = (start + keyboard[axis + 2]).clamp(0.0, size[axis]);
    }
    let [wide, high] = [to[0] - from[0], to[1] - from[1]];
    (wide > 0.0 && high > 0.0).then_some([from[0], from[1], wide, high])
}

#[cfg(test)]
mod tests {
    use placewright_gui::{ReturnKey, TextKind};

    use super::*;

    fn entry(session: u64, taps: u32) -> Entry {
        let mut model =
            placewright_core::DataModel::new(std::rc::Rc::new(placewright_classdata::class_db()));
        Entry {
            id: model.create("TextBox").unwrap(),
            session,
            taps,
            kind: TextKind::Default,
            return_key: ReturnKey::Default,
            multi_line: false,
            editable: true,
            caret: Some([1.0, 2.0, 1.0, 14.0]),
        }
    }

    #[test]
    fn the_input_method_is_let_in_while_a_box_is_typed_in() {
        let caret = Order::Caret([1.0, 2.0, 1.0, 14.0]);
        let first = entry(1, 0);
        assert_eq!(
            orders(None, Some(&first), false),
            [Order::Method(true), caret]
        );
        assert_eq!(orders(Some(&first), Some(&first), true), []);
        let moved = Entry {
            caret: Some([5.0, 2.0, 1.0, 14.0]),
            ..first
        };
        assert_eq!(
            orders(Some(&first), Some(&moved), true),
            [Order::Caret([5.0, 2.0, 1.0, 14.0])]
        );
        assert_eq!(orders(Some(&first), None, false), [Order::Method(false)]);
        // Only what was being composed is dropped with a session.
        let next = entry(2, 0);
        assert_eq!(orders(Some(&first), Some(&next), false), []);
        assert_eq!(
            orders(Some(&first), Some(&next), true),
            [Order::Restart, caret]
        );
        let fixed = Entry {
            editable: false,
            ..first
        };
        assert_eq!(orders(None, Some(&fixed), false), []);
        assert_eq!(
            orders(Some(&first), Some(&fixed), false),
            [Order::Method(false)]
        );
    }

    #[test]
    fn a_tap_brings_the_keyboard_up_and_leaving_the_box_puts_it_away() {
        let keyboard = |before: Option<&Entry>, now: Option<&Entry>| {
            orders(before, now, false)
                .into_iter()
                .find(|order| matches!(order, Order::Keyboard(_)))
        };
        let (tapped, again) = (entry(1, 1), entry(1, 2));
        assert_eq!(keyboard(None, Some(&entry(1, 0))), None);
        assert_eq!(keyboard(None, Some(&tapped)), Some(Order::Keyboard(true)));
        assert_eq!(keyboard(Some(&tapped), Some(&tapped)), None);
        assert_eq!(
            keyboard(Some(&tapped), Some(&again)),
            Some(Order::Keyboard(true))
        );
        assert_eq!(keyboard(Some(&again), None), Some(Order::Keyboard(false)));
        let fixed = Entry {
            editable: false,
            ..tapped
        };
        assert_eq!(keyboard(None, Some(&fixed)), None);
    }

    #[test]
    fn keys_are_the_input_methods_while_it_composes() {
        let mut typing = TextEntry::new(true);
        let a = Key::Character("a".into());
        assert!(!typing.takes(ElementState::Pressed, &a));
        // The key that begins it is marked by the system.
        assert!(typing.takes(ElementState::Pressed, &Key::Named(NamedKey::Process)));
        let edit = typing.heard(&Ime::Preedit("a".to_owned(), Some((1, 1))));
        assert_eq!(
            edit,
            Some(Edit::Compose {
                text: "a".to_owned(),
                clause: Some((1, 1))
            })
        );
        assert!(typing.takes(ElementState::Pressed, &a));
        assert!(!typing.takes(ElementState::Released, &a));
        typing.heard(&Ime::Preedit(String::new(), None));
        let edit = typing.heard(&Ime::Commit("x".to_owned()));
        assert_eq!(edit, Some(Edit::Commit("x".to_owned())));
        assert!(!typing.takes(ElementState::Pressed, &a));
        // The end of what was dropped is not typed a second time.
        typing.dropped = true;
        assert_eq!(typing.heard(&Ime::Commit("x".to_owned())), None);
        assert_eq!(typing.heard(&Ime::Disabled), None);
    }

    #[test]
    fn a_hidden_run_leaves_the_clipboard_alone() {
        assert!(TextEntry::new(true).clipboard().is_none());
        assert!(TextEntry::new(false).clipboard().is_some());
    }

    #[test]
    fn the_keyboard_covers_what_of_the_window_is_under_it() {
        let covers = |corner, size| covered([0.0, 600.0, 1000.0, 400.0], corner, size);
        assert_eq!(
            covers([100.0, 200.0], [500.0, 600.0]),
            Some([0.0, 400.0, 500.0, 200.0])
        );
        assert_eq!(covers([100.0, 0.0], [500.0, 600.0]), None);
        assert_eq!(covered([0.0; 4], [0.0; 2], [500.0, 600.0]), None);
    }
}
