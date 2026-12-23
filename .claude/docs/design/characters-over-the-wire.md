# Characters over the wire

Part of the [headless core design](../core-design.md): a client's own character across the boundary, and other players' characters.

## The character across the wire

The client simulates its own character and tells the server the result; the server spawns, respawns and judges death, as in [character ownership](../project-overview.md#character-ownership). This is Roblox's network ownership of a player's character, whose owning client's moves, and the animations it plays through the `Animator`, reach the server and the other clients.

**What the client says**, once a frame after its steps (`Client::send`):

- `Moved` each frame the root part's `CFrame`, its velocity or the `MoveDirection` changed, as a datagram with a sequence number one above the last. The first frame nothing changed, the same movement goes once more on the reliable channel, so the place it came to rest cannot be lost. A movement too large for `max_datagram_size()` goes reliably.
- `Humanoid` when the `Humanoid` entered a state or its `FloorMaterial` changed: every state the controller entered since the last, in order, so the server passes through the one-step `Jumping` however many steps a frame ran. `Dead` is never said. It jumped if `Jumping` is among them.
- `Animation` when a track of the character's `Animator` starts, stops, changes speed or loop or priority, or begins a fade: the whole list of tracks that play or fade out. Time passing alone is not told; each side moves its tracks on by itself.
- `Ask` for what its scripts did that is [the server's to do](seats-tools-teams.md#what-a-client-asks): a tool taken in the hand, used or dropped, a seat's pedals, its own death.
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

The server is the authority for every unanchored part that is no living character's, and the client follows. The client's physics world holds each as a fixed body of its shape where the tree puts it (`Physics::follow_unanchored`): it is moved when its `CFrame` arrives, never written back and never destroyed for falling. The server's world moves them, and their `CFrame`s and velocities cross as changes each turn they move, on the reliable channel; the client sees a part where the server had it at its last turn.

**Pushing.** A player's character stops against a loose part on its own client, which holds the part still, and the server holds that character as a fixed capsule where the client put it, so neither side's physics pushes. The server pushes instead (`push_loose` in the character crate): each step, for each living character a client moves whose `MoveDirection` is not zero, it sweeps the character's capsule along that way, once where it is and once lowered to 0.2 studs above the floor so that a part under the floating capsule is met where the legs would meet it. The first unanchored part met within 0.25 studs plus 0.05 seconds of walking, other than what the character stands on, has its velocity along the way raised towards 1.5 times the walking speed, by at most a force of 20,000 (mass times studs per second squared) over the step. The part moves on the server and reaches the client before the character does, so a ball is kicked ahead and a block slides ahead of a walking character; a block of plastic much larger than 4 studs does not move. **Proposed:** all of it, our choice; Roblox gives the client ownership of the parts its character touches, which is not built.

## Other players' characters

Each client sees the other players' characters move as their own clients moved them: the server passes on what it took, and each client draws it a little in the past. A client never simulates another player's character. This follows Roblox, whose clients see other players' characters move from what their owners simulate, and whose animations reach every client through the `Animator`.

**What the server sends.** After each turn's changes, `Replicator::remote` gives each client, for every living player's character but its own player's:

- `Moved` with a sequence number one above the last it sent that client for that character, each turn the root part's `CFrame` or velocity changed, as a datagram. The server's time of the turn goes with it. The first a client hears of a character, and once it has not moved for `REST_AFTER` (0.25 seconds), the same movement goes on the reliable channel marked at rest, so the place it stopped cannot be lost. **Proposed:** `REST_AFTER`, our choice: a turn in which the owner's datagram was lost must not look like a stop.
- `States` with each state the `Humanoid` entered, in order, as its owner said them, and with a state the server set itself. `Dead` is not sent: death crosses as the `Health` and the broken joints, as any change does.
- `Animation` with the whole list of tracks, each time the owner's list changed and once when the client first sees the character.

A dead character leaves the stream, and its parts cross as changes again, as [loose parts](#loose-parts) do. A respawned one joins it when it arrives. On the Baseplate in release, one client is sent 60 datagrams and 5,460 bytes a second for each other character that walks, and almost nothing reliable.

**What the client does.** `placewright_replication::Interpolator` keeps each character's movements, at most `BUFFER_SECONDS` (1 second) of them, in the order of the server's time. A repeated one is dropped, a late one goes into its place, and a lost one leaves a longer gap to cross. Each frame the client draws the root part where the server had it `INTERPOLATION_DELAY` (0.1 seconds) before the newest it has heard, blending the two movements on either side: position in a straight line, turn by the shortest arc, velocity in a straight line. Past the newest it carries on at that velocity for at most `MOST_EXTRAPOLATION` (0.1 seconds), then holds still; at rest it is exactly where the server has it. The root part's `CFrame` and `AssemblyLinearVelocity` are written quietly, and the client's own placing of jointed parts puts the rest round it. The `States` are set and `Follower` fires the same signals the server fires for its own copy, `Running` included from the drawn velocity; the `Animation` is played by `Runtime::mirror_tracks` on the client's copy of the `Animator`. **Proposed:** the three times, our choice. Roblox does not publish how far behind it draws other players' characters.

**Solid.** On each side the controller holds every living character it does not move as a fixed capsule of its own shape where the root part is, moved there each step. So a client's own character stands against another player's and walks round it, and is never pushed by it; the server does the same for every player's character. Two characters that walk into each other each stop against where the other was, a little in the past, as on Roblox. Nothing pushes a character another side moves.
