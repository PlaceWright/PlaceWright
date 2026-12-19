# The physics places

`fixtures/places/03-physics/` holds 32 places, each one station of loose parts set up to show one thing about physics, and a record of what Studio did with each. Read a station's record to compare our physics with it.

## The places

Each place is the Baseplate with a 2048 stud floor and one folder, `Workspace.Stations.<NN name>`. The folder's `About` attribute, and the sign by the spawn, say what the station shows. The station is centred on X and starts at Z = 20; the spawn is at the origin. No place holds a script.

| Stations | Show |
|---|---|
| 01 to 06 | Drops: every material and shape, heights and sizes, elasticity and its weight, density |
| 07, 08, 14, 16 | Sliding: friction against slope, friction weight, every material on every material, tipping and overhang |
| 09 to 13 | Rolling: shapes down slab and wedge ramps, by material, by friction, into a loose block |
| 15, 17, 18, 25 to 27 | Resting and falling: stacks, drop orientation, scale and odd sizes, dominoes, seesaws, piles and a pegboard |
| 19 to 24, 28, 29 | Parts saved moving: launches, sliding to a stop, spin, collisions, fast parts against thin walls, conveyors and turntables, stairs, half-pipes |
| 30 to 32 | Welded assemblies, flags and odd starts (CanCollide off, collision groups, parts saved sunk into others), constraints |

A part's name gives what it tests, such as `Ball_e0.3_on_e0.5` or `Block_Ice_on_Rubber`, and is unique among its siblings.

## The record

`record/<place name>.csv` is Studio playing that station alone for 20 seconds, sampled 20 times a second. Each line is one of:

| Line | Meaning |
|---|---|
| `I,<key>,<value>` | About the run: the Studio version, gravity, samples a second, simulated seconds, frames |
| `P,<id>,<path>` | A loose part and its path below the station folder |
| `T,<seconds>` | The simulated time of the lines that follow. The first is 0: the place as saved |
| `M,<id>,x,y,z,qx,qy,qz,qw` | The part's position and rotation, written only when it has moved since its last `M` line |
| `X,<id>` | The part is gone: it fell below `FallenPartsDestroyHeight` |

A part with no line at a time has not moved. Anchored parts are not recorded.

`recorder.luau` makes a record and `extract.py` writes the files from Studio's log; each says how at its top. The record was made with no character in the place.
