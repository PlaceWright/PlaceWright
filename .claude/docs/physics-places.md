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

| Line | Meaning |
|---|---|
| `A,<id>,<seconds>` | How long Studio agrees with itself about the part: three recordings of the station keep it within a quarter stud, a twentieth of how far it has gone and how far it goes in a fiftieth of a second. 20 if they never part |

Studio does not play a place the same way twice. A part that tumbles, is struck or balances ends somewhere else each time, hundreds of studs away in the worst cases, so what a part does after its `A` time is chance and nothing is held to it.

## Making a record

1. `recorder.luau` records one play and prints it to Studio's output; it says how at its top.
2. `extract.py <log file>` writes `record/` from Studio's log.
3. `agree.py <second recording> <third recording>` writes the `A` lines from the same stations recorded again.

The record was made with no character in the place, each station cloned alone into a play session that was already running. A place played from its file starts with a hitch: Studio drops frames while it loads, and the first samples are late.

## The tests

`crates/physics/tests/studio_record.rs` has one test for each station but 23. It plays the place in our physics for the same 20 seconds and holds each part to Studio's, sample by sample, until the part's `A` time. Our part may be half a stud from Studio's, plus 15 hundredths of how far Studio's has gone, plus how far it goes in a twentieth of a second. A part matches if it stays within that throughout; a part Studio agrees about for less than half a second is left out. The test names the share of parts that must match: what we reach now, less a little.

`cargo test -p placewright-physics --test studio_record report -- --ignored --nocapture` prints every station's score. With `STATION=07` it lists each part of the stations whose names start so, and with `PART=<path>` as well it prints where Studio and we have that part.

## Where we differ

| Stations | Share matching | Why |
|---|---|---|
| 04, 05, 13, 14, 15, 16, 26, 27, 29 | 96 to 100% | |
| 01, 02, 03, 07, 08, 09, 20, 28 | 90 to 97% | The misses are cylinders dropped from a height, which Studio tips onto an end, and sliding blocks that turn as they leave a ramp |
| 06, 10, 17, 18, 19, 21 | 80 to 89% | Parts dropped on a corner or an edge tumble another way, and launched balls keep more of their speed along the ground than Studio's |
| 11, 12, 25, 31 | 59 to 73% | Studio's round parts slow as they roll and stop; ours roll on. A round part comes back off a wall at another speed. Dominoes fall at another pace. Collision groups are not built |
| 22 | 33% | Blocks that strike on a floor with no friction slide for the rest of the run, so a small difference in the blow becomes a large one. The balls are left out, see below |
| 24 | 16% | An anchored part with a velocity carries nothing with us |
| 32 | 94% | A block turned by an `AngularVelocity`, a link of a chain and the longest pendulum drift from Studio's |
| 30 | 72% | Welded balls and wheels that are dropped or roll differ as loose round parts do, and one dumbbell takes another way down its ramp |
| 23 | none | Left out, see below |

## Broken in Studio

Studio does these every time and they are not physics, so we do not match them. The parts they reach are held to nothing: `BROKEN_IN_STUDIO` in `crates/physics/tests/studio/mod.rs` lists them.

- **A resting ball that does not move when struck.** In station 22 a ball sliding without friction at 40 studs a second strikes an identical ball at rest. The first time, the ball at rest stays where it is and the moving one comes back off it as off a wall; struck again two seconds later, it moves. Blocks in the same lanes pass their speed on as they should. Every part named `Ball...` is left out.
- **Stacks that sink and fall.** In station 15 a tower of 12 plastic cubes saved at rest sinks half a stud in the first tenth of a second, sways, and falls over within about four seconds. Towers of ice fall; towers of metal stand. Every part named `Tower...` or `DensityTower...` is left out.
- **Fast parts pass through thin walls.** In station 23, 55 of 90 parts end below the world. The whole station is left out and has no test.
