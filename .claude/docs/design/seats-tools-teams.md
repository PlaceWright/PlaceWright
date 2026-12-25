# Seats, tools and teams

Part of the [headless core design](../core-design.md): what the server of the players decides beside life and death, in `placewright-players`, and how a client asks for it. What is built of each member is in the feature lists of [characters](../features/characters.md#seats) and [players](../features/players.md#tools).

## Who touches what

Seats, team spawns and dropped tools work by touch. A living character touches with its limbs, the parts right under its model, within 0.1 studs, as [`Touched`](physics.md#touches) has it for a limb. `touch` finds by the boxes of the parts who may, and the physics world, if the host gave one, says by their true shapes who does. It does not wait for `Touched`, and fires none. `CanTouch` of both is read.

## Seats

A character that touches a `Seat` or `VehicleSeat` that is free and not `Disabled` sits in it, as `Seat:Sit(humanoid)` makes it. The server:

1. Puts a `Weld` named `SeatWeld` in the seat, to the root part.
2. Sets the seat's `Occupant`, and the `Humanoid`'s `SeatPart` and `Sit`.
3. The [controller](character.md#sitting) then puts the character on the seat and enters `Seated`.

It gets up when it jumps, when `Sit` is set false, when the weld or the seat goes, or when it dies. The weld is destroyed, both properties are cleared and a `VehicleSeat`'s pedals go back to zero. It takes no seat for `STAND_SECONDS` (3) after. **Proposed:** those seconds, and that a seated root part is held half a stud above where its legs would let it rest.

**A rider is a part of what it rides on.** The physics world passes over a `SeatWeld` as a joint, and each side places the rider from the seat. The seat's body has the rider's mass and, one by one, those of its parts that collide: a rider's head that meets a beam stops the car. They keep their own surface and answer for themselves in `Touched`, and touch nothing the seat is joined to. **Proposed:** the parts themselves are solid and not the capsule the character stands in. When the rider is scaled, the weld's `C0` moves by half of what its root part grew, so that it stays on the seat.

**Pedals.** The driver of a `VehicleSeat` sets `ThrottleFloat` and `SteerFloat` by the way it asks to walk, by keys, thumbstick, stick or the triggers; `Throttle` and `Steer` are the same as whole numbers. What the seat turns with them is in [vehicles](controllers.md#vehicles).

## Tools

At each spawn a copy of everything in `StarterPack`, and of everything in the player's `StarterGear`, goes into its `Backpack`.

A tool is held when it is a child of a character. When one comes or goes, whoever moved it, the server welds its `Handle` to the right hand, `RightGrip`, by `RightGripAttachment` and the tool's `Grip`, or takes the weld away, and fires `Equipped` or `Unequipped`. A second tool puts the first away. A tool with no `Handle` is held only if `RequiresHandle` is off. The dead put theirs away.

A tool that is let go into `Workspace` lies 5 studs before the character and is not picked up again for a second. A player's character that touches a handle lying in `Workspace` takes the tool: into the hand if that is empty, or else into the backpack. **Proposed:** those numbers, and the hand before the backpack.

`Activate` fires `Activated` if the tool is held and `Enabled`.

## Teams

`Player.Team`, `TeamColor` and `Neutral` say one thing in three ways. When a script sets one, the others follow at once, and `Team.PlayerRemoved` and `PlayerAdded` fire. A player who joins goes to the team with the fewest players among those that are `AutoAssignable`, or to none. `RebalanceTeams` evens those out. A `SpawnLocation` with `AllowTeamChangeOnTouch` puts a player who touches it on the team of its colour, or on none if it is `Neutral`.

## What a client asks

A client's own scripts call `EquipTool`, `Activate` and the rest on its copy of the tree, which nothing sends to the server. So the client does it at once on its own copy and asks the server for the same, with `ToServer::Ask`:

| Request | Asked when |
|---|---|
| `Equip`, `Unequip`, `Drop` | The local player's script did so, by a method or by moving the tool |
| `Activate`, `Deactivate` | The tool in its hand was used |
| `Drive` | The pedals changed |
| `Die` | Its `Humanoid` died here, as when a script sets `Health` to 0 |

The server does it for that player's own character alone, and only if it may: the tool must be in its backpack or its hand, and pedals are those of the seat it sits in. While a character is seated the server takes no movement for it: it moves with the seat.

A client's own weld for a tool gives way to the server's when that comes.
