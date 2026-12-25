//! The bar along the top of the game, in the interface's pixels: how high it is, and
//! where its round buttons are. The menu's button comes first, from the left, then the
//! chat's and then the player list's.
//!
//! The page of the browser client and the default scripts cannot read these, so they
//! write them out; this crate's tests hold them to these.

/// How high it is.
pub const HEIGHT: f32 = 58.0;

/// How wide and how high a button is.
pub const BUTTON: f32 = 44.0;

/// How far a button is from the top of the screen: in the middle of the bar.
pub const BUTTON_TOP: f32 = (HEIGHT - BUTTON) / 2.0;

/// How far the first button is from the left of the screen.
pub const EDGE: f32 = 12.0;

/// The space after a button.
pub const GAP: f32 = 8.0;

/// How much of the bar the menu's button takes, from the left of the screen.
pub const TAKEN_BY_MENU: f32 = EDGE + BUTTON + GAP;
