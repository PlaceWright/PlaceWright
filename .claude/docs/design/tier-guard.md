# The tier check guard

Part of the [headless core design](../core-design.md): the test that holds design rule 6.

`crates/player/tests/tier_guard.rs` holds [design rule 6](../project-overview.md#design-rules) in the tests, which `scripts/check.sh` runs with `cargo nextest`. A role is what code is: a client, a game server. Code may know its role, since every tier has the same ones: a `GameServer` is the server, a client has `Players.LocalPlayer`, and `RunService:IsServer()` tells a script its side. A tier is which implementations stand behind the roles, and only startup may know it.

The test reads every manifest, build script and file under a crate's `src` and fails on any of these outside startup, naming the file, the line, the rule and what to do instead:

| Rule | Finds |
|---|---|
| `concrete-role` | A role implementation by name: `InProcessCoordinator`, `InProcessLauncher`, `MemoryDataStore`, `SqliteDataStore`, `LocalIdentity`, `GuestIdentity`, `MemoryUserRecords`, the `Loopback` types, and any name starting `InProcess`, `Loopback`, `Sqlite`, `Quic`, `WebTransport`, `Postgres` or `Redis` |
| `tier-name` | A name made of words that name a tier or a way of deploying, in any spelling: `tier`, `single player`, `multiplayer`, `dedicated`, `listen server`, `one machine`, `many machines`, `is platform`, `offline mode`, `host mode` and the like |
| `process-switch` | A bare yes or no about the process: `is_server`, `is_client`, `is_local`, `is_online` and the like. A predicate named for what it tests, as `is_server_source`, is fine |
| `downcast` | `downcast`, `downcast_ref`, `as_any`, `type_id` and their kin |
| `env-read` | Reading an environment variable through `std::env` |

Startup is `crates/player/src/roles.rs`, and `main`, `parse`, `Options` and `run` in the player's `main.rs`; for the [server executable](server-executable.md#the-server-executable), `crates/server/src/place.rs`, `crates/server/src/run.rs`, `crates/server/src/start.rs` (the start with no command) and `main` in its `main.rs`; and for the [browser client](browser-client.md), `start` in `crates/browser/src/lib.rs`. A rule may allow more, each with its reason: the crates that define the implementations (`roles`, `transport`, `store`, `netstore`, `quic`, `identity`, `http`) may name them, and names starting `Https` are role implementations too; `process-switch` allows `on_this_machine` in `crates/http/src/client.rs`, which asks whether a coordinator's address is a loopback one to decide whether plain HTTP may be spoken to it; `downcast` allows the place reader's value in `classdata/src/convert.rs`, a caught panic in `place/src/lib.rs`, a server thread's panic in `ended` in `crates/server/src/host.rs`, and `quinn`'s handshake data in `handshake` in the QUIC listener; `env-read` allows `save_folder` in the store, which finds the user's application data; `tier-name` allows `STANDALONE_FOLDER` in `crates/packager/src/outputs.rs`, the name of the single-player game's folder on disk, which no running game reads. Another test fails if an allowed file or item is gone.

It is a token scan, not a parser. Comments, doc text and string literals with a space are prose and are not read; a string with no space is a name (a flag, a feature, a `cfg` value, a variable's name) and is. Code only tests build is not read: `tests/`, and what `#[cfg(test)]` leaves out, with the files of its modules. It cannot see a check under a name it does not list, a value that carries the tier under an innocent name (a `bool` passed down from startup), names a macro builds, `#[path]` modules, Luau scripts, or a `cfg` on the target (`windows`, `wasm32`), which is a platform and not a tier.
