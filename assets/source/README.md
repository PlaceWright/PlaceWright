# Sources and provenance of the assets

Everything in `assets/` but `assets/fonts` is original work made in this repo, from an empty file. Nothing is traced, converted or imported from another rig or animation, and nothing third-party is used but the fonts. The default rig's joint places and part sizes are numbers measured on a default R15 character in Studio; its shapes, colours, face and clothes are our own.

| Asset | Source | Made with |
|---|---|---|
| `assets/rigs/default.rig` | Itself: written by hand as text | A text editor |
| `assets/animations/idle.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/jump.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/fall.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/climb.anim`, `sit.anim`, `toolnone.anim`, `toolslash.anim`, `toollunge.anim`, `wave.anim`, `point.anim`, `laugh.anim`, `cheer.anim`, `dance.anim`, `dance2.anim`, `dance3.anim` | Themselves: written by hand as text | A text editor |
| `assets/animations/classic/*.anim` | `make_classic.rs`, from the clips of the same names above | The Rust toolchain of the workspace |
| `assets/rigs/classic.rig` | Itself: written by hand as text | A text editor |
| `assets/animations/walk.anim` | `make_walk.rs` | The Rust toolchain of the workspace |
| `assets/animations/swim.anim`, `assets/animations/swimidle.anim` | `make_swim.rs`: poses set by hand, joined by smooth curves. Drawn from watching a character swim from outside; no animation was read or measured | The Rust toolchain of the workspace |
| `assets/terrain/*.png`, a colour, a normal and a roughness image for each terrain material, and the same for steep faces in `assets/terrain/sides` | `terrain/<name>-<seed>.json`: the prompt, seed and settings each generated image came from, in words of our own and with no reference image; then `make_terrain_tiles.py`, which makes each tile, draws the brick, pavement and plank layouts, sets the colours and derives the normal and roughness images | The Qwen Image 2.1 model run locally in ComfyUI through `scripts/comfy-gen.mjs`; Python with Pillow and NumPy |
| The default character's face and clothes, `placewright://avatar/...` | `crates/scene/src/pictures/avatar.rs`: drawn in code when the player starts, so no image file exists | The Rust toolchain of the workspace |
| `assets/sounds/*.wav`, but for `death.wav` | `make_sounds.py`: noise and tones, with no recording and no sound of another's | Python with NumPy and SciPy |
| `assets/fonts/*.ttf` | Openly licensed fonts, unmodified; [their list](../fonts/README.md) gives each one's source and licence | Nothing: they are as published |

To remake the walk, from the repo root in a POSIX shell:

```text
cargo run -p placewright-rig --example make_walk > assets/animations/walk.anim
```

To remake the two swims:

```text
cargo run -p placewright-rig --example make_swim -- assets/animations
```

To remake the clips of the body of six parts, after a change to one of the others:

```text
cargo run -p placewright-rig --example make_classic -- assets/animations/classic
```

The formats are described in `crates/rig/src/rig.rs` and `crates/rig/src/clip.rs`. The rig faces -Z.
