//! A game server's way to the web.
//!
//! - [`WebClient`] makes the requests of a game's scripts, over HTTP and HTTPS.
//! - [`ServiceFilter`] asks a service of the developer's how a text may be shown, and
//!   [`text_filter`] makes that or a list of words out of one setting.
//! - [`read_secrets`] reads the file of what scripts may send and not read.
//! - [`Settings`] is the three as flags of the program that runs a server.
//!
//! Each runs on threads of its own, so a game server that asks never waits. The design is
//! in `.claude/docs/design/web-services.md`.

mod address;
mod client;
mod filter;
mod pool;
mod secrets;
mod settings;

pub use client::{Reach, WebClient};
pub use filter::{text_filter, ServiceFilter};
pub use secrets::{read_secrets, LONGEST_SECRET, MOST_SECRETS};
pub use settings::{Opened, Settings};
