//! The roles a game is run by, as interfaces: coordinator, launcher, data store and
//! identity, each with an implementation that lives in the caller's own process.
//!
//! A tier is a wiring of these roles, made once at startup. Code that needs a role
//! takes the interface and never asks which implementation is behind it.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that. An
//! implementation that needs any of those lives in a crate that is not client-safe.
//!
//! - [`Coordinator`] answers a join by picking a server with room or having a
//!   launcher start one, and keeps the registry of running servers.
//! - [`Launcher`] manages the game servers on its own machine: it starts and stops
//!   them, keeps track of each one and reports the ones that have exited.
//! - [`DataStore`] keeps what must outlive a game server, under keys that carry the
//!   game id.
//! - [`MemoryStore`] keeps quick, short-lived values a game's servers share, each
//!   until it expires; [`Messaging`] carries messages by topic between them.
//! - [`Web`] makes a game server's requests to web services, and [`TextFilter`] says how
//!   a text a player wrote may be shown.
//! - [`Identity`] turns a login into a stable user id, keeping its [`UserRecords`].
//! - [`admit`] takes a client's own [`ClientJoin`]: its build, then its login, then
//!   the coordinator's join.
//! - [`BUILD_ID`] is this build's id, which a client, its coordinator and its game
//!   server must share.
//! - [`CoordinatorLink`] is a client's way to its coordinator: asked, then polled.
//! - [`TicketIssuer`] makes the tickets the coordinator answers a join with. A
//!   client carries a [`Ticket`] as bytes; the game server checks it.
//! - [`hex`] writes and reads bytes as hexadecimal digits.
//!
//! The interfaces are synchronous and single-threaded, like the rest of the engine:
//! no method waits on anything, and none needs `Send`. What takes time, as a data
//! store's answer does, is asked for in one call and collected by a later one.
//!
//! The design is in `.claude/docs/design/roles.md`.

pub mod build;
#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
mod coordinator;
pub mod hex;
mod identity;
mod ids;
mod outside;
mod stores;

pub use build::BUILD_ID;
pub use coordinator::client_join::{admit, AdmitError, ClientJoin};
pub use coordinator::launcher::{
    Exit, InProcessLauncher, LaunchError, Launcher, ReportSink, RunningServer, ServerReport,
    ServerSpec, ServerState, ServerStatus, Unreachable,
};
pub use coordinator::link::{CoordinatorLink, InProcessLink, Joined};
pub use coordinator::teleport::{
    uuid, Arrival, Destination, Refused, Reservation, ServerAsk, ServerReply, Teleport,
    TeleportError, Teleported, MOST_TELEPORTED,
};
pub use coordinator::ticket::{Seat, Ticket, TicketIssuer, TicketKey};
pub use coordinator::{
    Coordinator, InProcessCoordinator, JoinAnswer, JoinError, JoinRequest, NoticeSink,
    ServerNotice, ServerRecord, WhenEmpty,
};
pub use identity::{
    Challenge, Credential, GuestProof, GuestPublicKey, Identity, LocalIdentity, Login, LoginError,
    LoginRefusal, MemoryUserRecords, UserRecord, UserRecords, CHALLENGE_LEN,
};
pub use ids::{GameId, PlaceId, ServerAddress, ServerId, UserId};
pub use outside::filter::{FilterRequest, TextContext, TextFilter, WordFilter};
pub use outside::web::{
    may_reach, Web, WebAnswer, WebError, WebHeader, WebMethod, WebRequest, WebSecret,
};
pub use stores::data::{
    kept_until, Change, DataError, DataKey, DataReply, DataRequest, DataResult, DataStore, Entry,
    Info, ListKeys, ListStores, ListVersions, RequestId, Sorted, StoreInfo, Update, Version,
    VersionInfo, Write, KEPT_MS,
};
pub use stores::data_memory::MemoryDataStore;
pub use stores::memory::{
    check_expiry, parse_read_id, read_id, Bound, InProcessMemoryHub, InProcessMemoryStore, MapKind,
    MapName, MemoryClock, MemoryEntry, MemoryError, MemoryKey, MemoryReply, MemoryRequest,
    MemoryResult, MemoryStore, MemoryWrite, Position, QueueName, Range, SortKey, MAX_BYTES,
    MAX_EXPIRY, MAX_ITEMS,
};
pub use stores::messaging::{
    check_request, InProcessMessageHub, InProcessMessaging, Message, Messaging, MessagingError,
    MessagingEvent, MessagingRequest, Topic, MAX_MESSAGE_LEN, MAX_TOPIC_LEN,
};
