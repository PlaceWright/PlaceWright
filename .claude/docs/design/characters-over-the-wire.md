# Characters over the wire

Part of the [headless core design](../core-design.md): a client's own character across the boundary, and other players' characters.

## The character across the wire

The client simulates its own character and tells the server the result; the server spawns, respawns and judges death, as in [character ownership](../project-overview.md#character-ownership). This is Roblox's network ownership of a player's character, whose owning client's moves, and the animations it plays through the `Animator`, reach the server and the other clients.

**What the client says**, once a frame after its steps (`Client::send`):

- `Moved` each frame the root part's `CFrame`, its velocity or the `MoveDirection` changed, as a datagram with a sequence number one above the last. The first frame nothing changed, the same movement goes once more on the reliable channel, so the place it came to rest cannot be lost. A movement too large for `max_datagram_size()` goes reliably.
- `Humanoid` when the `Humanoid` entered a state or its `FloorMaterial` changed: every state the controller entered since the last, in order, so the server passes through the one-step `Jumping` however many steps a frame ran. `Dead` is never said. It jumped if `Jumping` is among them.
- `Animation` when a track of the character's `Animator` starts, stops, changes speed or loop or priority, or begins a fade: the whole list of tracks that play or fade out. Time passing alone is not told; each side moves its tracks on by itself.
- `Ask` for what its scripts did that is [the server's to do](seats-tools-teams.md#what-a-client-asks): a tool taken in the hand, used or dropped, a seat's pedals, its own death. What the player [chose to look like](appearance.md#a-players-own-look) is one too, `Request::Look`, said first of all.
- Nothing else while its `Humanoid` is dead.

**What the server takes** (`ClientView`):

- `Moved`, only for the root part of that client's own living character. One whose sequence number is not above the last one heard, or whose correction is not the last one sent, is dropped as stale. One with a number that is not finite, or that went farther than the [limits](#the-limits-of-a-movement) allow, is refused. Otherwise the root part's `CFrame` and `AssemblyLinearVelocity` are written quietly, as a simulation's move is, and the server's own [placing of jointed parts](rig-and-animation.md#joints) puts the rest round it. `MoveDirection` is set, and its `Changed` fires.
- While the character sits in a seat its `Moved` is not taken and nothing is corrected: both sides place it from the seat.
- `Humanoid`, only for that character's `Humanoid` while it lives: `FloorMaterial` and `Jump` are set, firing `Changed`, then each state in turn. `Dead`, and anything once the server's `Humanoid` is dead, are skipped: death is the server's word. `placewright_character::Follower` fires for each change what the controller fires: `Jumping` or `FreeFalling` for the state left, `StateChanged`, then the signal of the state entered, and `Running(speed)` on entering `Running` and, from the velocity of each `Moved`, by the controller's rule. `Died` and `HealthChanged` are the server's own.
- `Animation`, only for an `Animator` in that character. `Runtime::mirror_tracks` loads a track for each key not seen before, from the clip its `AnimationId` names, and puts every mirrored track in the state told: playing, time, speed, weight and fade, loop and priority. A track no longer told fades out. `Stopped` fires when a track stops; `Ended`, `DidLoop` and the pose follow from the server's own step, so its parts are posed as the client's are, a frame behind. `Runtime::animator_tracks` is the client's side of it.

**Corrections.** After each turn's changes the server looks at the root part of each client's living character. If it is not where that client last put it, a server script moved it; if a movement was refused since the last look, the client is wrong. Either way the server sends `Correct` with the next correction number and the `CFrame` the server has. The client sets its root part there as a script would, so its controller moves the body and keeps its velocity, and names that number in every movement after. What it said before is stale, so a server-set `CFrame` teleports the character, as on Roblox. **Who wins in one turn:** the server takes what arrived first and runs its steps after, so a server script that sets the `CFrame` in the same turn wins. A correction keeps the character's velocity, as a script's move does on the client.

Every other property a server script sets on a player's character, `WalkSpeed`, `JumpPower`, `Health` and the rest, crosses as any change does, and the client's controller reads it the next step.

### The limits of a movement

`MovementLimits` is data; `MovementLimits::default()` gives these. The numbers are chosen to catch the impossible, such as a teleport the server did not make, and never a real player. Anti-cheat beyond this is the developer's own server scripts, as on Roblox.

| Limit | Default | Means |
|---|---|---|
| `walk_factor`, `walk_slack` | 2, 10 | Over the ground, `WalkSpeed` times 2 plus 10 studs a second |
| `rise_factor`, `rise_slack` | 1.5, 10 | Up, the speed of a jump times 1.5 plus 10: `JumpPower`, or with `UseJumpPower` false the speed that rises `JumpHeight` |
| `fall_seconds` | 3 | Down, what `Workspace.Gravity` gives after 3 seconds: 589 studs a second |
| `most_elapsed`, `time_slack` | 1, 0.25 | The speeds are allowed for the seconds since the last movement taken, at most 1, plus 0.25. The first movement is allowed the full second |
| `distance_slack` | 4 | Studs allowed in every direction on top |

A refused movement is not taken, and the client is corrected when the server next tells it.

### Loose parts

Every unanchored part is simulated by one side: the server, or the client of one player, as Roblox's network ownership has it. So a part a player walks into moves at once on that player's screen. Who has what is decided for whole mechanisms: assemblies, welded or jointed into one body, and the assemblies constraints connect to them (`placewright_core::mechanism`). An anchored assembly is the server's always, and connects nothing.

**Who owns what** (`game/ownership.rs` in `placewright-server`), decided every 0.2 seconds and before the next step after a script asks:

1. A mechanism with a part of a player's character in it is that player's, a seat it sits in among them. Of several players in one, who sits in a `VehicleSeat` has it. What is welded to the character goes where the character goes.
2. One with a dead character that is no player's, a loose limb of one, or two such characters welded into one body is the server's.
3. What a script last asked for any of its parts, with `SetNetworkOwner`.
4. Otherwise the player whose living character is nearest, within 40 studs of one of its bodies. It stays with its owner to 50 studs, unless another player is nearer by more than 10. A player has at most 128 mechanisms this way.
5. Otherwise the server.

**Proposed:** the numbers; Roblox documents that the choice goes by nearness and by what the client's machine can do, and not how.

**The owner** is told with `Own`: a group number, an epoch and every part. Its physics then moves those parts (`Physics::follow_all_but`), welded and constrained to each other as on a server, and holds every other loose part as a fixed body where the server puts it. It never destroys one for falling. Each frame it says where the root part of each body that moved is, with its velocities, in `Parts`: up to 12 bodies in a datagram, and each once more on the reliable channel when it has come to rest. Its own scripts may move what it owns, and that reaches the server.

**The server** holds the parts its clients own as fixed bodies (`Physics::follow_only`), moves each body where its owner says, and tells the other clients as it tells any change. The owner is not told its own parts' `CFrame` and velocities. If a server script moves one, the owner is told where all of the group is and given it anew under the next epoch; what it said under the last is dropped. A velocity a script or an explosion sets is told as it is. When a mechanism changes owner or shape, the group is taken with `Disown`, and a client that lost a part is told where it is.

**A character that is no player's** is one body of its mechanism (`OwnedBody::character`), and is given as any. Both sides keep who has one in `Ownership::give`, which each side's character controller asks: the owner's walks it, the server's holds it as it holds a player's. The owner says where its root part is, in `Parts`, and its states, `FloorMaterial` and jumps, in `ToServer::Humanoid`, as of its own character. A server script's `Move`, `MoveTo`, `Jump` and `ChangeState` reach the owner as changes to the `Humanoid`, `MoveToFinished` fires on both sides, and the server works out `MoveDirection` itself. While a seat has it, its owner's word of its place is not taken: it is where the seat is.

**Shown a moment ago.** A client shows a loose part another side moves as it shows [other players' characters](#other-players-characters): `INTERPOLATION_DELAY` in the past, between two words of where it was (`smooth.rs` in the client crate). The words are the `CFrame` and velocity changes themselves, and `Clock` before their list gives the server's time of them. A part a list says nothing of is at rest where it was last told, exactly. One that is new or the client's own, or that went further than 20 studs at once, is there at once. Writing it queues no event.

**Anchored parts** the server moves, and what is joined to them, are where its word puts them at once, for scripts and the simulation alike, with the events of any change; so a script that hears of a move finds the part there, and who stands on it is carried by what is seen. They are [shown between steps](client-and-server.md) as what the client moves itself is. The words come once a turn but not evenly, so a part goes one turn's way in a step (`turns.rs` in the client crate): the second of two words between two steps waits for the next step, and one word of two or three turns, from a server that was late, is parted into as many. At most 6 places wait. **Proposed:** those numbers, and all of it: Studio shows such a part jump from word to word.

**What an owner may say.** Numbers must be finite, a rotation a rotation, a speed at most 2000, and a body may not go further than 1.5 times its speed (at least 50 studs a second) for the time since it was last heard of, at most a second, plus 10 studs. Anything else is refused and the group is given anew. **Proposed:** all of it: Roblox documents that it checks nothing here, so its scripts must, as ours still should.

**Pushing.** The side that simulates a part pushes it, for every character that walks into it, whichever side moves the character: a client the parts it owns, the server the rest (`push_loose` in the character crate). A part another side has stands still for a character that walks into it, until the word of the push comes back. Each step, for each living character whose `MoveDirection` is not zero, the side sweeps the character's capsule along that way, once where it is and once lowered to 0.2 studs above the floor so that a part under the floating capsule is met where the legs would meet it. The first unanchored part met within 0.25 studs plus 0.05 seconds of walking, other than what the character stands on, has its velocity along the way raised towards 1.5 times the walking speed, by at most a force of 20,000 (mass times studs per second squared) over the step. **Proposed:** all of it.

## Other players' characters

Each client sees the other players' characters move as their own clients moved them: the server passes on what it took, and each client draws it a little in the past. A client never simulates another player's character. This follows Roblox, whose clients see other players' characters move from what their owners simulate, and whose animations reach every client through the `Animator`.

**What the server sends.** After each turn's changes, `Replicator::remote` gives each client, for every living player's character but its own player's:

- `Moved` with a sequence number one above the last it sent that client for that character, each turn the root part's `CFrame` or velocity changed, as a datagram. The server's time of the turn goes with it. The first a client hears of a character, and once it has not moved for `REST_AFTER` (0.25 seconds), the same movement goes on the reliable channel marked at rest, so the place it stopped cannot be lost. **Proposed:** `REST_AFTER`, our choice: a turn in which the owner's datagram was lost must not look like a stop.
- `States` with each state the `Humanoid` entered, in order, as its owner said them, and with a state the server set itself. `Dead` is not sent: death crosses as the `Health` and the broken joints, as any change does.
- `Animation` with the whole list of tracks, each time the owner's list changed and once when the client first sees the character.

A dead character leaves the stream, and its parts cross as changes again, as [loose parts](#loose-parts) do. A respawned one joins it when it arrives. On the Baseplate in release, one client is sent 60 datagrams and 5,460 bytes a second for each other character that walks, and almost nothing reliable.

**What the client does.** `placewright_replication::Interpolator` keeps each character's movements, at most `BUFFER_SECONDS` (1 second) of them, in the order of the server's time. A repeated one is dropped, a late one goes into its place, and a lost one leaves a longer gap to cross. Each frame, by a clock that goes on between steps, the client draws the root part where the server had it `INTERPOLATION_DELAY` (0.1 seconds) before the newest it has heard, blending the two movements on either side: position in a straight line, turn by the shortest arc, velocity in a straight line. Past the newest it carries on at that velocity for at most `MOST_EXTRAPOLATION` (0.1 seconds), then holds still; at rest it is exactly where the server has it. The root part's `CFrame` and `AssemblyLinearVelocity` are written quietly, and what is joined to it goes along in the same frame. The `States` are set and `Follower` fires the same signals the server fires for its own copy, `Running` included from the drawn velocity; the `Animation` is played by `Runtime::mirror_tracks` on the client's copy of the `Animator`. **Proposed:** the three times, our choice. Roblox does not publish how far behind it draws other players' characters.

**Solid.** On each side the controller holds every living character it does not move as a fixed capsule of its own shape where the root part is, moved there each step. So a client's own character stands against another player's and walks round it, and is never pushed by it; the server does the same for every player's character. Two characters that walk into each other each stop against where the other was, a little in the past, as on Roblox. Nothing pushes a character another side moves.
