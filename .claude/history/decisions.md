# Decision log

A record of when things were decided. This is not guidance: the docs in `.claude/docs/` say how things are now. Newest entries go at the bottom. One line each.

## 2026-12-18

- Version 1 scope set: default Baseplate only; own engine in Rust; Windows and browser clients; Linux and Windows servers; tiers 1 to 3 built, platform tier designed for only; place files as the only input; guest key-pair login; no account recovery; own original default rig; open core under MPL-2.0 with a contributor agreement, to be confirmed in the legal review; "PlaceWright" as a working name; repo private until the legal review.
- Account model: the user id is a coordinator record, a guest key is one credential on it, and saved data is keyed on the user id.
- Version 1 includes the full client and server split.
- The default control, camera and animation code is written as Luau scripts against our own API, not as native Rust.
- Output modes single player, client and server confirmed. Host and play left proposed.
- One codebase for four tiers confirmed as a goal. The role breakdown left proposed.
- Rapier chosen for physics. Other library choices left proposed.
- A legal review is required before the first public commit, before outside contributions, and before asset download is built.
- PlaceWright grows by a ladder of more advanced places. The rungs left proposed.
- Not building on Gargantuan.
- Prior art checked by web search.
- Roadmap written, as a proposal.
- The roadmap's recommendation to ask the lawyer one question early was dropped; that question stays in the full legal review.
- Each player's client simulates their own character (client-owned), as on Roblox.
- Open design choices follow Roblox's behaviour by default.
- Docs are kept lean: no dates or "decided" labels in them; what a doc states is decided unless marked Proposed; dates and logs go in `.claude/history/`.
- Baseplate saved from Studio 0.751.0.7511587 in both formats (`.rbxl` and `.rbxlx`) on 2026-12-18. Contents listed in `baseplate-contents.md`, as a proposal.
- The saved Baseplate keeps its stray `PluginToolbar`; the loader skips that class.
- Version 1 reads the streaming settings and replicates the whole place; instance streaming waits for the ladder.
- Version 1 lighting: sky, sun, shadows and ambient required; atmosphere, bloom and sun rays best effort.
- The owner makes the default rig and its walk, jump and idle animations.
- `baseplate-contents.md` signed off as the version 1 scope. M1 complete.
- Build order confirmed as written.
- The owner asked for the M2 spikes to start: the first code, throwaway, in `spikes/`.
- M2 spikes run on 2026-12-18. All four passed in headless Chrome 159 and on Windows; results in `spikes.md`. 
- Confirmed after the spikes: Luau through `mlua`; `wgpu` for rendering; QUIC with `quinn` natively and WebTransport in the browser. The WebTransport crate left open until M6.
- The owner asked for M3 to start: the real workspace.
- Workspace layout: four crates (core, script, place, cli), named with the full `placewright-` prefix. CI on GitHub Actions with a local script running the same checks.
- `wtransport` chosen as the WebTransport crate, over `web-transport-quinn`.
- `rbx-dom` confirmed for place loading. Its bundled reflection database accepted as the source of class data, and added to the questions for the legal review.
- Signals support both deferred and immediate modes in version 1, read from `Workspace.SignalBehavior`.
- The owner asked for all of M3 to be built, checking in only when a decision is needed, with work divided among subagents where possible.
- Tree event order measured in Studio 0.751 on 2026-12-18 and adopted. Core design written as a proposal in `core-design.md`; a fifth crate, `placewright-classdata`, added.
- Corrected `baseplate-contents.md` after the loader check: Players and StarterPlayer values are the template's, not class defaults; the binary file has five extra `FilteredSelection` instances.
- M3 built on 2026-12-18: core, classdata, place, script and cli crates; 155 tests pass locally; the exit test passes on both Baseplate files. Not committed; CI not yet run on GitHub.
- The owner chose to push to the public GitHub repo ahead of the legal review, replacing the rule that the repo stays private until then. The first commit was already public.
- `core-design.md` signed off.
- The default rig is 15 rigid parts, not a skinned mesh.
- Asset decisions: painted clouds in the sky, sun and moon additive on black, a fourth animation (fall), assets and their sources kept in `assets/` in the repo.
- Script timeout added on 2026-12-18, following Studio: 10 seconds by default, error `Script timeout: exhausted allowed execution time`, on a clock the host supplies. Script-facing error texts, property coercion and the re-entrancy limit of 80 brought in line with measurements in Studio 0.751.
- M4 started on 2026-12-18. Slice 1 adds two crates: `placewright-render` (client-safe renderer interface over `wgpu`) and `placewright-player` (the window). The player steps the scheduler at a fixed 60 steps a second.
- 2026-12-18: correction. The rig and its animations are made in this repo by the coding agent, not by the owner; the earlier "You make them" answer was misread. Who makes the seven images is to be confirmed.
- 2026-12-18: M4 slices 2, 4 and 6 built. New crates `placewright-scene` and `placewright-physics`. Physics runs between `Stepped` and `PostSimulation` and its moves fire no `Changed`, following Roblox.
- 2026-12-18: the owner asked for the Baseplate to match Studio's look, colours included. Stand-in images now follow the originals' layout, colour and kind of symbol, drawn by us; image files are still never copied.
- 2026-12-18: the seven images are made in this repo too, not by the owner. The owner asked for commits as work goes; pushing still needs an explicit ask.
- 2026-12-18: M4 slices 3 and 5 built, and the default rig with its four animations. New crates `placewright-character` and `placewright-rig`. Lighting constants are fitted to Studio captures of the Baseplate.
- 2026-12-18: M4 slices 7, 8 and 9 built. New crates `placewright-players` and `placewright-starter`; original default control, camera and animation scripts in `assets/scripts/`.
- 2026-12-18: Mouse lock shows its own pointer, a ring and dot drawn in this repo, through `UserInputService.MouseIcon`. A held pointer is drawn in the picture, not by the window system, so it cannot run ahead of the camera; a free one is the window system's wearing our arrow. Owner asked for the shift lock cursor.
- 2026-12-18: Plastic's look is matched in M4: a grain made in the shader for parts whose `Material` is `Plastic`, and grid lines widened to the widths measured in Studio. Other materials stay smooth plastic. Owner chose "now, in M4".
- 2026-12-18: Shadows fitted to Studio: the edge has the constant width measured in Studio, and a shaded point keeps only part of the sky's light. Owner asked for shadows to match Studio.
- 2026-12-18: Shadows refitted to Studio on red and white plates and a head-on-torso stand-in: a caster must stand 0.35 studs off the point it shades, and shade keeps more of the sky's light and half of its mirror. The player takes `--hidden`, and automated runs must use it. Owner asked for both.
- 2026-12-18: Every material a part can have is drawn with its own pattern, made in the shader and fitted to Studio captures of a grey block of each; no material image is read. Surface types are drawn on plastic (studs, inlets, universal, glue and weld), as Studio shows them only there. `Block.grain` became `Block.material` and `Block.finish`. Owner asked for all the materials and noted the studs.
- 2026-12-18: Shadows refitted to Studio on four upper-body stand-ins: the faces turned to the sun cast, and shade fades in over 2.5 studs towards the light, so a head barely shades the shoulders beside it. A part's shadow is a little light where it meets the ground. Owner said the shoulder and arm shade looked wrong.
- 2026-12-18: The launcher manages the game servers on its own machine: it tracks each one it runs and reports exits to the coordinator, as well as starting and stopping them. Owner's requirement. M5 started.
