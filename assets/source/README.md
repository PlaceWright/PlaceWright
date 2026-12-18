# Sources and provenance of the assets

Everything in `assets/` is original work made in this repo, from an empty file. Nothing is traced, converted or imported from another rig or animation, and nothing third-party is used. The default rig's joint places and part sizes are numbers measured on a default R15 character in Studio; its shapes, colours, face and clothes are our own.

| Asset | Source | Made with |
|---|---|---|
| `assets/rigs/default.rig` | Itself: written by hand as text | A text editor |
| `assets/animations/idle.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/jump.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/fall.anim` | Itself: written by hand as text | A text editor |
| `assets/animations/walk.anim` | `make_walk.rs` | The Rust toolchain of the workspace |
| The default character's face and clothes, `placewright://avatar/...` | `crates/scene/src/avatar.rs`: drawn in code when the player starts, so no image file exists | The Rust toolchain of the workspace |

To remake the walk, from the repo root in a POSIX shell:

```text
cargo run -p placewright-rig --example make_walk > assets/animations/walk.anim
```

The formats are described in `crates/rig/src/rig.rs` and `crates/rig/src/clip.rs`. The rig faces -Z.
