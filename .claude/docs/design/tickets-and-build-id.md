# Tickets and the build id

Part of the [headless core design](../core-design.md): join tickets, and the build id every side checks.

## Tickets

A ticket is what lets a user into the server a join was answered with: signed by the coordinator, checked by the game server itself with no call back to the coordinator. The roles crate holds what every side shares: `Ticket`, bytes; `Seat`, what a ticket gives (game, place, server, user id, `Name`, `DisplayName` and, for a [teleported](teleports.md) player, the `Arrival`); `TicketKey`, a 32-byte public key; and the trait the coordinator signs through:

```rust
trait TicketIssuer {
    fn issue(&mut self, seat: &Seat) -> Ticket;
    fn key(&self) -> TicketKey;
    fn random(&mut self) -> [u8; 16];
}
```

`random` gives bytes nobody can guess, never the same twice, from which the coordinator makes a server's `JobId` and a reserved server's access code.

`placewright-ticket` holds the one scheme, and it is not client-safe. A client carries a ticket as bytes it does not read and links none of it.

- **Scheme.** Ed25519 through `ed25519-dalek`. `TicketSigner` holds the private key and implements `TicketIssuer`; `TicketSigner::generate` draws the key from the operating system's randomness through `getrandom`. `TicketGate` holds the public key and the game, place and server it guards. It is a signature with a key pair, so that a server, on whatever machine it runs, can check tickets and cannot make one; a shared secret (HMAC) would be simpler but would let any server mint tickets for every other.
- **Time.** Neither side reads the wall clock. Each is handed a `Clock`, milliseconds since the Unix epoch, at startup; the programs' reads the machine's clock, as `placewright_ticket::wall_clock` does, and tests hand in one they move. A ticket admits for `TICKET_LIFETIME_MS`, 30 seconds, from when it is issued.
- **Nonce.** 16 bytes: 8 drawn at random when the signer is made, then a count of the tickets it has issued. No two tickets share one.

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | Version, `TICKET_VERSION`, 2 |
| 1 | 8 | Game id |
| 9 | 8 | Place id |
| 17 | 8 | Server id |
| 25 | 8 | User id, as the `i64`'s bits |
| 33 | 4 + n | `Name`: a `u32` length, then UTF-8 |
| | 4 + m | `DisplayName`, the same way |
| | 1 | 1 for a teleported player, whose arrival follows; 0 otherwise |
| | | The arrival: the game and place it left, everyone teleported with it, the spawn, the data's SHA-256 or nothing, the access code of the reserved server, and whether a script of a server asked |
| | 8 | Issued at, in milliseconds |
| | 8 | Expires at: the first moment it no longer admits |
| | 16 | Nonce |
| | 64 | Ed25519 signature of every byte before it |

Numbers are little-endian, written with the transport's `Writer` and read with its `Reader`, as a payload is.

`TicketGate::admit(bytes)` returns the seat or a `Refusal`, checking in this order: empty is `Missing`; bytes that do not read as a whole ticket of this version are `Malformed`; a signature that does not match (`verify_strict`) is `Altered`; a clock at or past the expiry is `Expired`; another game, place or server is `Elsewhere`; a nonce it has admitted before is `Used`. It keeps the nonce of each ticket it admits until that ticket expires, so one ticket admits one connection.

## The build id

Every client, game server and coordinator knows its build's id, `placewright_roles::BUILD_ID`, and refuses another: the coordinator before a login or a server, the game server before a ticket. **Proposed:** until the packager stamps one, the id is `dev-`, the workspace's version, `-wire` and `WIRE_REVISION`, as `dev-0.0.0-wire1`. `WIRE_REVISION` in `crates/roles/src/build.rs` is raised by one whenever anything that crosses changes: the frame, the replication messages, the ticket, the login messages. A test, `crates/login/tests/wire_revision.rs`, encodes a sample of each with a ticket and sums them, and fails until the revision is raised and the sum recorded. `PLACEWRIGHT_BUILD_ID` set when the roles crate is compiled replaces the id. It is read by `option_env!` at compile time, which the [tier guard](tier-guard.md)'s `env-read` rule does not cover: it is fixed in the binary, the same in every tier, and nothing at run time can switch it. No build script runs and nothing is fetched.

So two runtimes with the same version and the same wire are the same build: they can talk, so letting them is harmless. Builds that cannot talk always differ.

**A game's build.** The runtime is the same for every game, so a game's own build id is in its pack: `<runtime build>-game-<12 hex digits>`, which the [packager stamps](../packager.md#the-build-id) on every pack of one build. At startup the player and the server read their pack's index and call `build::set_game` with its build, which must be this runtime's or a game's build of it; from then on `build::id()`, which every comparison and every message above uses, is the game's. A process given no pack keeps `BUILD_ID`. So two builds of one game with any content changed refuse each other with the same words. **Proposed:** the form, and the id kept in the pack and set at startup.

What a player is told, the same whichever end found it out: `This copy of the game is a different version from the server's (yours is build X, the server's is build Y). Get the current version of the game and try again.` A request or join that does not read at all, which a client of the same build never sends, gets: `This copy of the game cannot talk to the server, which is build Y: it is probably a different version. Get the current version of the game and try again.`
