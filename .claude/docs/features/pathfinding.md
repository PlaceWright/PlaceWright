# Pathfinding

Part of the [feature index](index.md). How it works is in the [design](../design/pathfinding.md). It works alike in server and client scripts, in the browser too.

## `PathfindingService`

| Member | Status | Note |
|---|---|---|
| `CreatePath` | Built | A key it does not know is ignored; a value of the wrong type raises an error |
| `FindPathAsync` | Built | Older. A path for the default agent |
| `ComputeRawPathAsync`, `ComputeSmoothPathAsync` | Built | Older. Over 512 studs they raise "MaxDistance is too large"; a longer path is cut there and its `Status` is `ClosestOutOfRange`. The smooth one has points only where it turns |
| `EmptyCutoff` | Kept | It does nothing, as documented |

| Agent parameter | Status | Default |
|---|---|---|
| `AgentRadius` | Built | 2 |
| `AgentHeight` | Built | 5 |
| `AgentCanJump` | Built | true |
| `AgentCanClimb` | Built | false. `TrussPart`s only |
| `WaypointSpacing` | Built | 4. `math.huge` gives points only where the way turns |
| `Costs` | Built | None. By material name, by the label of a modifier or a link, and `Water`, `Jump` and `Climb`; `math.huge` is not crossed |
| `PathSettings` | Not built | On no public page |

## `Path`

| Member | Status | Note |
|---|---|---|
| `ComputeAsync` | Built | It answers at a later step |
| `Status` | Built | `Success` and `NoPath`, and `ClosestOutOfRange` from the older methods. `NoPath` before anything is computed |
| `GetWaypoints` | Built | Empty if there is no path |
| `Blocked`, `Unblocked` | Built | Within a tenth of a second, with the index of the waypoint the closed stretch leads to |
| `CheckOcclusionAsync`, `GetPointCoordinates` | Built | Older |

A `PathWaypoint`'s `Action` and `Label` say how it is come to: `Jump` and "Jump" where a jump lands, `Walk` and "Climb" at the far end of a climb, `Custom` and the link's label at the far end of a link.

## Modifiers and links

| Member | Status | Note |
|---|---|---|
| `PathfindingModifier.Label` | Built | Names a part that is walked on, or with `CanCollide` off the space it fills, for `Costs` |
| `PathfindingModifier.PassThrough` | Built | The part is not in the way |
| `PathfindingLink.Attachment0`, `Attachment1`, `Label`, `IsBidirectional` | Built | |

## What a path knows

| Thing | Status |
|---|---|
| Parts, meshes and unions, by the shape they collide with | Built |
| Slopes to 60 degrees, steps to 1.9 studs | Built |
| Jumps up to 6.5 studs, down to 20 and over gaps | Built |
| Terrain, and water swum on at its surface | Built |
| What is `CanCollide` false, and characters | Not in the way |
| Collision groups | Not built: every part that collides is in the way |
