# Place loading and the command

Part of the [headless core design](../core-design.md): reading place files into the tree, and the headless `placewright-cli` command.

## Place loading

`placewright_place::load(bytes, &ClassDb) -> Result<DataModel>` takes bytes and detects the format. It uses the bundled reflection database explicitly.

- `load_dom` and `load_dom_model` load instances that did not come from a file's bytes, such as a [project folder's](project-folders.md), by the same conversion, and say which instance was made from which. `load_dom_over` loads some into a tree that is there already, setting what they state over the instances that are in both. `read_dom` is the first half alone: a file's bytes to the reader's own tree. `write_dom` writes such a tree as a file of either format.
- Top-level instances become services, matched by class. Anything that is not a known service class is skipped, which covers `PluginToolbar` and `FilteredSelection`. The Baseplate loads as 84 instances from either format. Service order can differ between the two formats; nothing else does.
- A [view](values-and-class-data.md#linked-properties) in a file sets the property it is a view of, so only the stored one is held: `TextureContent`, never `Texture`. Where a file states both, the stored one wins.
- The readers are built with the feature that forces the bundled database, because by default they consult the machine before any database can be passed in.
- A truncated or corrupted file returns an error; see [known gaps](known-gaps.md) for the limit of that.
- Properties are stored under their script names. Unknown properties are kept as `Other` in both formats.
- **`CollisionFidelity`** (`fidelity.rs`). Files from Studio do not state it, and the reflection database marks it as not saved, so Rojo leaves it out of a binary place even where a model's text states it. A `MeshPart` or a union has the fidelity its saved collision shape, `PhysicalConfigData`, was cut for, which the start of the shape gives: the text `CSGPHS`, a four-byte version, then in version 8 the number 1 for `Hull`, 2 for `Default` and 3 for `PreciseConvexDecomposition`; in version 0 the text `BLOCK` for `Box`. A shape of another version does not say, and is `Default`. A `MeshPart` with no shape saved is `Box`, as in Studio. **Proposed:** a file that does state it is believed, where Studio goes by the shape alone; and a union with no shape saved is `Default`.
- Per-instance bookkeeping (`UniqueId`, `HistoryId`, `SourceAssetId`, `Capabilities`, `DefinesCapabilities`, `SerializedOverrides`) is dropped.
- References are resolved to `InstanceId`s after every instance exists.
- The result is deterministic: children keep file order.

The same crate reads animations saved from Studio; see [a game's own animations](rig-and-animation.md#a-games-own-animations).

## The command

A `<place>` is a place file or a [project folder](project-folders.md#opening-a-place).

`placewright-cli tree <place>` prints the instance tree: class, name, and with `--properties` every explicitly set property, sorted. Views are not listed; the properties that hold their values are.

`placewright-cli run <place> [--script <file.luau>]... [--steps N] [--timeout <seconds>] [--animation <id>=<file>]...` loads the place, starts its scripts, has [the player join](players.md#joining), runs the given scripts, steps the scheduler N times at 60 steps per simulated second (60 by default) and prints the output. Each step simulates [physics](physics.md) and [the characters](character.md), as a game server's do, through `placewright_simulation::attach`. `print` goes to standard output, warnings and errors to standard error, and the command fails if anything was written as an error. `--timeout` sets the script timeout, measured on the machine's clock; 0 means no limit. Each `--animation` reads an [animation from Studio](rig-and-animation.md#a-games-own-animations) and makes it loadable under the id, as `--animation rbxassetid://123=walk.rbxm`.
