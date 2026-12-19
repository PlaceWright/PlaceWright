# Identity

Part of the [headless core design](../core-design.md): the identity role for guests, their keys and the login wire.

```rust
trait Identity {
    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError>; // default: Unsupported
    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError>;
}

trait UserRecords {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String>;
}
```

A `Login` is what a user shows: `Local`, whoever is at the machine, or `Guest`, a `GuestProof`. A `UserRecord` is the user id, `Name` and `DisplayName`. A user id is not within a game: it is the same user in every game. The [account model](../project-overview.md#version-1-scope) holds: a user id is a record the identity role keeps, and what a user proves themselves with is a `Credential` attached to it. The one kind is `GuestKey`, a 32-byte Ed25519 public key; other kinds join the enum later, and saved data never sees a credential.

`LocalIdentity` answers every local login with one fixed user, by default `Player` with the id 1, and takes no other kind. Single player keeps it: the overview gives a fixed local user to that wiring, and a guest key would add a file and a step that prove nothing when nobody else can join.

**The guest's key.** `placewright-login`, which is client-safe, holds the client's half. `GuestKey` is an Ed25519 key pair made from a 32-byte seed; the seed is all that is kept, in a `KeyStore`: `load` gives the seed kept or none, and `keep` keeps a seed unless one is kept already and returns the one kept, so two runs that start at once end with one key. A seed that is there but does not read is an error, never replaced, since it stands for a user. `GuestKey::load_or_make(store, random)` loads the key or makes one from `random`, the platform's secure randomness, which the crate does not draw itself, so it builds for the browser, where the store is the origin's `localStorage` ([the browser client](browser-client.md#the-guest-key)). `MemoryKeyStore` is for tests.

A native client keeps it in `guest.key` in the game's save folder: `placewright_store::guest_key(folder)` with `GuestKeyFile`. The file is two lines, each with a line end: the form and its protection, `placewright guest key 1 dpapi-user` or `placewright guest key 1 plain`, then the payload in lower-case hexadecimal digits. A new key is made with `create_new`, so it never overwrites another run's.

- **Windows:** `dpapi-user`. The payload is the seed wrapped with DPAPI, `CryptProtectData` for the current user, not the machine, with the entropy `placewright guest key 1` so the blob is good for this purpose alone, and no dialog ever. The calls are in `crates/store/src/dpapi.rs`, the one module where `unsafe` is allowed.
- **Linux and other Unix:** `plain`. The payload is the seed itself, in a file made with mode 600, readable by its owner alone. There is no keyring.

What it stops: a copy of a Windows key file, from a copied folder, a backup or another account on the machine, is no use; only the Windows account that made it, on that machine, unwraps it. What it does not stop: software running as the same user, which unwraps it as the game does, and on Unix anything that reads the user's files as that user or as root. Since the key is tied to the Windows account, a guest no longer moves with the save folder to another machine or account, and a Windows reinstall, or a password reset by an administrator, loses it.

Reading a file:

1. A file in the first form, the seed alone as 64 hexadecimal digits, is read, and so is a `plain` file on Windows. Either is rewritten in the form this platform writes: a new file `guest.key.<process id>.new` beside it, written and synced, then renamed over it, so a whole key is on disk at every moment. If the rewrite fails, the key is used as it is, and the next run tries again. The key is the same before and after.
2. A file in the form this platform writes is not rewritten.
3. A file that cannot be read is an error, and is left as it is, since it stands for a user. A `dpapi-user` file that does not unwrap, made by another account or machine, or damaged, says so and says to play from the account that made it or delete the file to play as a new guest; on Unix, a `dpapi-user` file says it was made on Windows. A first line from a newer version, or a protection this version does not know, says which.

**The proof.** A login is a challenge and its answer:

1. The client asks for a challenge for the game. The identity role gives 32 random bytes and remembers them with the game and the time they expire.
2. The client signs `proof_message(LOGIN_PURPOSE, game, challenge)`: the purpose `placewright guest login 1` as a `u32` length and the UTF-8, the game id as a `u64`, then the 32 bytes, little-endian, with the transport's `Writer`. A `GuestProof` is the game, the public key, the challenge and the 64-byte signature. The purpose and the game in what is signed keep a signature made for one thing from being good for another.
3. The identity role checks, in this order: a challenge it did not give out, or gave out and has had answered, is `UnknownChallenge`; a clock at or past its expiry is `ChallengeExpired`; a proof for another game than the challenge's is `WrongGame`; a public key that is no Ed25519 point, or a weak one, is `BadKey`; a signature that is not the key's (`verify_strict`) is `BadSignature`. A challenge is spent by any answer, good or not. Each is a `LoginRefusal` in `LoginError::Refused`.
4. On success the user is the one the key is attached to, made the first time the key is seen.

`GuestIdentity` in `placewright-identity`, which is not client-safe, is that role: `GuestIdentity::new(records, clock)` with a `Box<dyn UserRecords>` and a `Clock` in milliseconds, as the ticket crate's; challenges are drawn through `getrandom`. A local login is `Unsupported`: to a coordinator others reach, nobody is whoever is at the machine. It holds at most `MAX_WAITING`, 10,000, challenges waiting at once, forgetting the expired ones as it gives out the next, and refuses one more as `Busy`. A challenge is good for `CHALLENGE_LIFETIME_MS`, 30 seconds. It keeps the waiting challenges in its own memory, so two identity processes cannot share them yet.

**The records.** `UserRecords::user_for` finds the user a credential is attached to, or makes one, in one step, so that two logins with the same new key at once give one user. It is asked only at login, never in a frame, so it answers at once and an implementation that crosses a thread waits behind it. User ids are positive and count up from 1, as Roblox's are, and are never given twice. A guest's `Name` is `Guest` and its id, as `Guest12`, and its `DisplayName` the same, as Roblox's is the user name until the user sets one. `MemoryUserRecords` keeps them in a map. `SqliteUserRecords` in `placewright-store` keeps them in a file of their own, `users.sqlite`, apart from the game's data, since they are the coordinator's and not a game server's; `open(file)` and `open_in(folder)`, as the data store's. It has a thread of its own with its connection, like the data store, and `user_for` waits for that thread's answer, so a caller in an async runtime calls it where blocking is allowed.

| Table | Columns | Holds |
|---|---|---|
| `users` | `id` integer primary key `AUTOINCREMENT`, `name` text, `display_name` text | One row a user. `AUTOINCREMENT` never gives an id twice, even after the highest is removed |
| `credentials` | `kind` text, `id` blob, `user` integer; the first two are the primary key | One row a credential: `guest-key` and the 32 bytes |

A new user is made in one `BEGIN IMMEDIATE` transaction: the row in `users`, its names from its id, and the credential. The schema's version is `user_version` 1, and the file has the data store's settings: WAL, full sync, a 5-second busy wait.

`PostgresUserRecords` in `placewright-netstore` keeps them in Postgres, so a coordinator on one machine and agents on others share one set of users; `connect(url)`, as the [Postgres data store's](data-store.md#the-postgres-store), whose thread, timeouts and migrations it shares, as the `users` part. Its tables are `users` (`id` bigint primary key, `name`, `display_name`) and `credentials` (`kind`, `id` bytea, `user_id`), and ids come from the sequence `user_ids`, which never gives a number twice. Finding or making a credential's user is one transaction that first takes an advisory lock named by the credential, so two logins with the same new key, on any machines, take turns and the second finds the user the first made. `run --users-url <url>`, or `PLACEWRIGHT_USERS_URL`, opens it instead of `users.sqlite`. **Proposed**, as the Postgres store is.

**Joining as a client.** A `JoinRequest` names its user and is trusted: in-process wiring and a game server asking on a player's behalf make it. A client makes a `ClientJoin` instead, which names nobody: its build id, the game, the place and its `Login`. `admit(identity, coordinator, &client_join)` takes it in this order, and returns the `JoinAnswer` and the user:

1. Another build is refused, `AdmitError::WrongBuild`, before anything else, so no challenge is spent and no server started. See [the build id](tickets-and-build-id.md#the-build-id).
2. A guest's proof for another game than the join's is refused as `WrongGame`.
3. The identity role logs the client in; a refusal is `AdmitError::Login`.
4. The coordinator answers the join for that user; a failure is `AdmitError::Join`.

`Display` of an `AdmitError` is words for the player.

**Proposed:** that the join carries the proof itself, and the coordinator's process hands it to the identity role, rather than the identity role handing out a signed session token the coordinator checks. For: one key fewer to make and hand round; nothing long-lived that a thief could replay; a separate identity process later is the coordinator passing the proof on, and the challenge is spent there, so a proof still logs in once. Against: a challenge and its round trip for every join, and a call from the coordinator to the identity role for each once they are apart. A session token can be added when a login costs more, as a platform account's would. Also proposed: user ids counting up from 1, the 30-second challenge, the bound of 10,000 waiting, the purpose string, the `Guest<id>` names, the key file's form and the DPAPI entropy string, and the records' own file.

**Over the wire.** `placewright_login::wire` holds the requests and answers between a client and its coordinator as [frames](transport.md#the-frame), so whatever carries them, an HTTPS body or a call in one process, carries bytes. **Proposed**, as the replication messages are.

| Message | Kind | Holds |
|---|---|---|
| `ToCoordinator::Challenge` | 1 | The build id, the game |
| `ToCoordinator::Join` | 2 | The build id, the game, the place, and the `GuestProof`: its game, key, challenge and signature |
| `FromCoordinator::Challenge` | 1 | The 32 bytes |
| `FromCoordinator::Joined` | 2 | The server id, its address, the ticket, and the user: id, `Name`, `DisplayName` |
| `FromCoordinator::Refused` | 3 | A code and words for the player |

Every request starts with the build id, a string, and keeps it there. A local login has no form on the wire, so only a guest's proof reaches a coordinator from outside.

- `serve(identity, coordinator, request) -> answer` is the coordinator's side, one call from a request's bytes to the answer's. A request that does not read as a frame of this build, or of another build id, is refused as `WRONG_BUILD` (1); a refused login as `LOGIN` (2); a join that fails after the login as `JOIN` (3). The codes are in `placewright_login::wire::refusal`.
- The client's side: `challenge_request(game)`, `join_request(key, game, place, challenge)`, and `read_challenge` and `read_joined`, which turn a refusal or an answer that does not read into an error of words for the player.
