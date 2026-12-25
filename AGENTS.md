# PlaceWright

PlaceWright is a Roblox-compatible game engine. It runs a Roblox game's places and scripts on its own runtime, as a standalone game the developer owns and hosts: place files and assets go in, a single-player exe or a client exe plus self-hosted server files come out.

**Status: M3, the headless core, is built; M4 is under way: slices 1 to 9 are built; the feel pass and the exit test remain. M5, all roles in-process, is built. M6 is under way: slices 1 to 6 are built; slice 7 has run against a Linux virtual machine on one computer, and the exit test on separate machines remains. M7, the browser client, is built. M8 is under way: slices 1 to 7 are built; the run on a clean machine remains. M9's seven slices are built; its exit test on a clean machine remains. M10 is under way: slices 1 to 5 are built; the run on two machines remains.** The real code is the Cargo workspace in `crates/`. Work one roadmap slice at a time and do not start a later milestone until the owner asks. Run `bash scripts/check.sh` before calling a slice done.

## Read what the task needs

| Doc | Read when |
|---|---|
| [project-overview.md](.claude/docs/project-overview.md) | Before any task. It opens with a section map; read by section. |
| [roadmap.md](.claude/docs/roadmap.md) | Planning or sequencing work: milestones, exit tests, gates and the decisions each milestone needs. Proposed, not decided. |
| [features/index.md](.claude/docs/features/index.md) | Choosing what to build next, or after building or widening a feature: every Roblox feature a game can use, most important first, with what is built; detail files beside it list properties one by one. |
| [baseplate-contents.md](.claude/docs/baseplate-contents.md) | Working on loading, rendering, the character or assets: what the saved Baseplate contains, what it leaves out, and the version 1 requirement list. |
| [spikes.md](.claude/docs/spikes.md) | Building for the browser, choosing or setting up `mlua`, `wgpu`, `quinn` or WebTransport: what the spikes proved and the build rules they found. |
| [packager.md](.claude/docs/packager.md) | Working on the packager or the project file: `placewright.toml`, `check` and `build`, baking, the defaults mapped to our originals, and what each side's pack holds. Proposed, not decided. |
| [wizard.md](.claude/docs/wizard.md) | Working on the developer wizard: its steps, its state, the styling layer and how its screens are tested with no window. Proposed, not decided. |
| [core-design.md](.claude/docs/core-design.md) and [design/](.claude/docs/design/) | Working in any crate. `core-design.md` is the index: the crate table, and one line for each topic file in `design/` saying when to read it. Read the index, then only the topic files the task needs. |
| [packs.md](.claude/docs/packs.md) | Working on game content: the pack layout, the asset loader on disk and over HTTP, what reaches the client through it, and the `pack` command. Proposed, not decided. |
| [asset-brief.md](.claude/docs/asset-brief.md) | Making or importing the original images, the default rig or its animations: sizes, formats, names and clean-room rules. Proposed, not decided. |
| [physics-places.md](.claude/docs/physics-places.md) | Comparing our physics with Studio's, or adding a physics test: the 32 station places in `fixtures/places/03-physics`, and the record of what Studio did with each. |
| [terrain-place.md](.claude/docs/terrain-place.md) | Comparing our terrain with Studio's, or adding a terrain test: the place in `fixtures/places/04-terrain`, and the record of what Studio reads and ray casts there. |
| [meshes-place.md](.claude/docs/meshes-place.md) | Working on the asset step, mesh loading or drawing meshes: the place in `fixtures/places/05-meshes`, with models that use custom meshes and images. |
| [gui-place.md](.claude/docs/gui-place.md) | Working on the interface, or comparing it with Studio's: the place in `fixtures/places/06-gui`, page by page, with every element's path. |
| [viewports-place.md](.claude/docs/viewports-place.md) | Working on `ViewportFrame`, `VideoFrame`, `Path2D`, gradients, shadows, drag detectors or style sheets: the place in `fixtures/places/15-viewports`, cell by cell. |
| [highlight-place.md](.claude/docs/highlight-place.md) | Working on highlights, or comparing them with Studio's: the place in `fixtures/places/07-highlight`, station by station. |
| [constraints-place.md](.claude/docs/constraints-place.md) | Working on constraints, movers or welds: the place in `fixtures/places/08-constraints`, what each of its 30 stations should do, and which constraint classes are built. |
| [effects-place.md](.claude/docs/effects-place.md) | Working on particles, beams, trails, local lights or explosions, or comparing them with Studio's: the place in `fixtures/places/09-effects`, row by row, with a camera position for each. |
| [assets-place.md](.claude/docs/assets-place.md) | Working on asset types, references or models by id: the place in `fixtures/places/13-assets`, with a file of every type an asset may be. |
| [sound-place.md](.claude/docs/sound-place.md) | Working on sound, or listening to it: the place in `fixtures/places/12-sound`, station by station, and its clips. |
| [services-place.md](.claude/docs/services-place.md) | Working on `HttpService`, `TextService`, localisation, notifications or the stores, or trying them by hand: the place in `fixtures/places/16-services`, a button for each. |
| [materials-place.md](.claude/docs/materials-place.md) | Working on `MaterialVariant`, `TerrainDetail` or material overrides, on parts or terrain: the place in `fixtures/places/14-materials`, station by station. |
| [interaction-place.md](.claude/docs/interaction-place.md) | Working on click detectors, prompts, drag detectors or the chat, or trying them by hand: the place in `fixtures/places/17-interaction`, station by station. |
| [hosting.md](.claude/docs/hosting.md) | Running a server on Linux or for players on other machines: building it, the flags, the game key, and the ports a firewall must let in. |
| [release.md](.claude/docs/release.md) | Shipping PlaceWright itself: the two programs, the release folder, its zip and installer, `scripts/release.sh`, the release workflow, and CI with how to run its jobs locally. Proposed, not decided. |
| [working-notes.md](.claude/docs/working-notes.md) | Before starting subagents, or on a machine new to the repo: the setup script, the pool of built worktrees a subagent is given, how to split work, and which model they run on. |

New docs go in `.claude/docs/`. Add a row here for each one.

Do not read `.claude/history/` unless the task is about past decisions. It is a log, not guidance.

## Rules for every task

- **Clean room.** Work only from public documentation, the public Roblox API dump, observed behaviour and the reflection database bundled with `rbx-dom`. Never read, use or cite leaked, decompiled or reverse-engineered Roblox code.
- **No Roblox-owned content.** Never copy Roblox's own scripts, avatars, default assets or marketplace items into this repo.
- **No Roblox branding.** Do not use the Roblox name or logo in the product, and never imply affiliation. The interface a game gets by default looks as Studio's does, drawn by us from observation: see [the rule](.claude/docs/project-overview.md#follow-roblox-by-default). The one use of the name allowed there is to say what PlaceWright is compatible with, as in "Roblox-compatible game engine", with "Not affiliated with Roblox Corporation" near it.
- **What a doc states is decided.** The only exception is an item marked **Proposed**. Do not treat a proposed item as settled, and do not change a decided one without the owner.
- **Keep docs lean.** This file and everything in `.claude/docs/` state how things are now, and nothing else. Do not write dates, who decided something, "decided" labels, change notes or what a thing used to be. If a date or a record of a change is worth keeping, put it in `.claude/history/`.
- **Follow Roblox by default.** When a design choice is open, recommend what Roblox does, from public documentation and observed behaviour, and say so. Recommend otherwise only with a stated reason. See [the rule](.claude/docs/project-overview.md#follow-roblox-by-default); it never overrides the rules above.
- **One codebase for every tier.** Follow the [design rules](.claude/docs/project-overview.md#design-rules); in particular, no code may check which tier it is running in outside startup.
- **Run the player hidden.** An automated run of `placewright-player` passes `--hidden`, so no window opens on the desktop of whoever is at the machine.
- **Keep the overview current.** When a decision is made, update the overview in the same change, remove the **Proposed** mark or the matching open question, and add a line to the [decision log](.claude/history/decisions.md).

## Git

- Commit as work is finished and checked. Never push unless the owner explicitly asks in the conversation.
- A push is not finished until its GitHub Actions run passes. After every push, watch the run (`gh run list --limit 3`, then `gh run watch <id>` or `gh run view <id> --log-failed`) and report its result; if it fails, fix it before other work. The runners have no display and no graphics card, so a test can pass on this machine and fail there: a passing local `scripts/check.sh` does not stand in for the run.
- The repo is public. Everything pushed is published, so check a commit for anything that must not be: binary place files, Roblox-owned content, secrets.
- Place files in the repo are XML (`.rbxlx`) fixtures in `fixtures/places/`, and every test that reads a place reads one of them. A binary file (`.rbxl`) is never committed: the one test of the binary format writes a fixture out as binary and checks that it loads as the same tree. There is no `places/` folder; a place is edited in Studio where its fixture is.

- A fixture place's folder holds the place, and its project file and assets when it has them. When asked to build a place, store the place and not the way it was made: no build script, generator or cache goes in `fixtures/places/`.

## Answering

- Short and simple: lead with the answer, no preamble. Detail goes in the docs.
- Notes live in this repo under `.claude/`, never in a home directory.
