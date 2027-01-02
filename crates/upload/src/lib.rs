//! A project's own assets on Roblox: which of its files were uploaded, sending those that
//! were not, and the ids in place of the paths, for a place that is opened in Studio. No
//! game we build needs any of it.
//!
//! [`items`] looks at the files of the assets folder and says where each
//! [stands](State) with one owner and what would be sent for it. [`run`] sends those that
//! are chosen, each once: what was sent is in
//! [`assets.lock.toml`](placewright_native::asset_lock) before it is, and after.
//! [`Ids`] has the ids of those that are there, for an export and for the source files.
//! Nothing here asks the developer anything: a caller shows what would be sent, and sends
//! only when told to.

mod guard;
mod ids;
mod mesh;
mod plan;
mod run;

pub use ids::Ids;
pub use placewright_native::asset_lock::{Lock, To};
pub use plan::{counts, items, Item, Sends, State, Sums, LARGEST, LONGEST_SOUND, MOST_SIDE};
pub use run::{run, start, Event, Job, Pace, Service, Summary};
