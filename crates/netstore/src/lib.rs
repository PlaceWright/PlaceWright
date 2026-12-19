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
mod users;

use std::time::Duration;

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

/// Starts the thread every store of this crate runs on, with its runtime.
fn start_thread(
    name: &str,
    body: impl FnOnce(tokio::runtime::Runtime) + Send + 'static,
) -> Result<std::thread::JoinHandle<()>, String> {
    let named = name.to_owned();
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => body(runtime),
                // The body never ran, so its channels drop and the opener hears so.
                Err(error) => eprintln!("{named}: cannot start the runtime: {error}"),
            }
        })
        .map_err(|error| format!("cannot start the thread `{name}`: {error}"))
}
