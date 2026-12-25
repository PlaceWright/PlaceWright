# Pathfinding

Part of the [headless core design](../core-design.md). What scripts get is listed in the [feature file](../features/pathfinding.md). The design is ours: public pages say what a path is like, not how it is found. The guesses are 342 to 359 in [to verify](to-verify.md).

`placewright-path` holds the search. It knows nothing of the tree or of Rapier: whoever owns the solids hands them over through its `Source` trait. `crates/script/src/world/paths` feeds it and gives scripts its answers.

## The world it searches

The ground is cut into upright columns one stud square, 16 by 16 of them to a tile. A tile is read the first time a search comes there. A column holds:

- its **obstacles**: each solid that crosses it, with its lowest and highest point there and how near it comes to the middle, in eight directions;
- its **floors**: each top under the middle that is no steeper than 60 degrees and is not buried, with the material and the labels it goes by. Water deeper than a step is a floor at its surface, and a bank by the water counts as one however steep it is.

For each size of agent a tile gives a graph: the floors with room for it, and the neighbour each of the eight ways that is no more than a step (1.9 studs) up or down, or as far as its slope explains. Room is looked for from the feet outwards, following the ground, so a stair or a slope is ground and a wall on it is not. The room asked for is the radius less 0.7, and no less than 0.65 of it: a column is judged at its middle, which may be that far off, and a doorway the agent fits through must not be lost to that.

## The search

A* from floor to floor. A step costs its length times the cost of the material or label under it, and half as much again beside a drop. Where walking ends, jumps in the eight directions are worked out from the default character's jump; each costs its length and 10 studs more, so a short way round is walked. Trusses that stand on each other are one climb. Links join the floors nearest to their ends.

- For its first 2000 floors a search looks for the cheapest way of all. From then on it makes for the end more and more, so a long way through a crowded place is found soon and may be a little longer than the shortest.
- After 2000 floors it also looks from the end backwards at every floor it might be come to from. If that ends within 3000 floors without meeting the start, there is no way, and the rest of the world need not be searched: the usual case of someone on a roof nobody can get up to.
- It gives up after 250,000 floors.

What it finds is pulled straight wherever a straight line costs no more, and points are put along it `WaypointSpacing` apart.

## Following the tree

The feed keeps a [follower](instance-tree.md) of the tree. At each step it tells the search where parts moved, came, went, changed shape or stopped colliding, and only the tiles there are read again. A stir of less than 0.05 studs does not count. The solids come from the physics world through `PartWorld::solids_between`, the road a script's ray cast takes; `PartWorld::shapes_given` says when a mesh that was being read has come, and then every tile is read again. Terrain comes from its [mesh](terrain.md#the-mesh), chunk by chunk as it is needed.

With nothing asked or listened to for ten seconds all of it is let go.

## The work of a step

Searches run at the start of a step, before scripts, and a thread is resumed at the step its search ends. A step does 3000 units of work, a unit being about one floor looked at, in turns of 750 for each waiting search. Work is counted and not timed, so a run is the same on every machine.

A path is watched only while `Blocked` or `Unblocked` is connected. Every sixth step the stretches near which something changed are tried again, up to 1500 units. If several closed at once the first is told.

In a release build on the development machine, among 5000 parts over 800 by 800 studs with twelve agents each asking again 0.2 s after its last answer, about 40 paths a second in all, pathfinding adds 1.8 ms to a step on average, and a path takes 0.09 s to come. `cargo test --release -p placewright-simulation --test all paths:: -- --ignored --nocapture` prints it. Parts that move at every step near the agents cost more, since their tiles are read again each time: with 50 of them turning a path took about 1.1 s.

## `ClickToMove`

The [default control script](client-scripts.md#the-control-script) uses it as a game's script would.
