//! How players pay for what a game sells.
//!
//! A [`Provider`] is a service that takes players' money: its name in the project file,
//! what it needs of the developer for each way a game is played, and how a payment is
//! begun and then asked after. Everything about one provider is in its own module;
//! nothing outside it names one, but for the list in [`providers`]. The project file, the
//! wizard and the game server all go through that list.
//!
//! A game may choose several, each serving the platforms it says: PayPal the players who can
//! pay on a web page, and another those whose device has a store of its own.
//!
//! A new provider is a new module with an implementation of [`Provider`], and a line in
//! [`providers`].
//!
//! - [`Sales`] is what a game sells and what a Robux is worth in it.
//! - [`Till`] is the providers a game chose with their settings, as a hosted game has them, and
//!   [`Cashier`] is all of them at work.
//! - [`Renewals`] looks after the subscriptions of players who are away.
//! - [`Alone`] is how a game played on the player's own machine sells: by a [`relay`], for which
//!   [`hosts`] are the services it can run on, or by the store of the device.
//! - [`google_play`] is Google Play's billing, and what puts a game's list there.
//!
//! The design is in `.claude/docs/design/purchases.md`.

mod asks;
pub mod fake;
pub mod fake_store;
mod fault;
pub mod google_play;
mod guide;
pub mod hosts;
mod paypal;
mod provider;
pub mod relay;
mod renewals;
mod sales;
pub mod stand_in;
mod till;

pub use asks::{Asks, Internet, Method, Piece, Reply, Request, Took};
pub use fault::Fault;
pub use guide::Step;
pub use hosts::{host, hosts, Host};
pub use provider::{
    env_var, planned, provider, providers, serving, Closer, Field, FromFile, Provider, Renewed,
    Settings, Store, Teller, Use, DEFAULT_PROVIDER, PAGES,
};
pub use relay::Relay;
pub use renewals::{CancelledAll, Chargeable, Left, Renewals, Tellers};
pub use sales::{amount, Item, Sales};
pub use till::{Alone, Cashier, Practice, Till};
