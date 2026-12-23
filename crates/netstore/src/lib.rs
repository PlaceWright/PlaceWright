//! The stores reached over the network, which game servers and coordinators on
//! different machines share: the data store and the user records in Postgres, and
//! the memory store and messaging in Redis.
//!
//! This crate is native only, and only the server executable links it, so neither
//! database client reaches the player or the browser client. Each store has a thread
//! of its own that owns a current-thread `tokio` runtime and its connections, as the
//! SQLite store does: a request crosses to it on a channel and its outcome comes back
//! on another for the next `poll`, so nothing a game calls waits on the network.
//!
//! A URL is given at startup and is never written into an error or a log: what is
//! said is the host, the port and the database, never the user or the password.
//!
//! The design is in `.claude/docs/design/data-store.md` and
//! `.claude/docs/design/messaging-and-memory-store.md`.

mod migrate;
mod postgres;
mod redis_memory;
mod redis_messaging;
mod redis_server;
mod users;

use std::time::Duration;

use placewright_roles::native::worker::OpenError;

pub use postgres::PostgresDataStore;
pub use redis_memory::RedisMemoryStore;
pub use redis_messaging::RedisMessaging;
pub use users::PostgresUserRecords;

/// How long a request waits for a connection, or for a database's answer, before
/// it fails. A database that is down fails each request after this, and the next
/// request tries again.
pub const NETWORK_TIMEOUT: Duration = Duration::from_secs(5);

/// The key and channel prefix the Redis stores use when none is given.
pub const DEFAULT_PREFIX: &str = "placewright";

/// Gives `body` the runtime every store's thread of this crate runs on. `name` is the
/// thread's.
fn with_runtime(name: &str, body: impl FnOnce(tokio::runtime::Runtime)) {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => body(runtime),
        // The body never runs, so its channels drop and the opener hears so.
        Err(error) => eprintln!("{name}: cannot start the runtime: {error}"),
    }
}

/// Why a store did not open, in words; `stopped` is what is said of a thread that
/// ended without a word.
fn not_opened(name: &str, stopped: String, error: OpenError) -> String {
    match error {
        OpenError::Thread(error) => format!("cannot start the thread `{name}`: {error}"),
        OpenError::Failed(why) => why,
        OpenError::Stopped => stopped,
    }
}
