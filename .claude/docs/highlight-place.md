# The highlight place

`fixtures/places/07-highlight/Highlight.rbxlx` is the Baseplate with 38 stations that show what a `Highlight` does, for work on [highlights](design/highlight.md) and for comparing them with Studio's. `placewright.toml` beside it makes the folder a project, and `assets/` holds its three meshes and two images, all our own. There is no record of what Studio shows yet; [what to compare](#what-to-compare-with-studio) lists what one should settle.

A station is a model on a dark pad, with a `BillboardGui` that says what it shows. They stand 15 studs apart in rows, each row a folder in `Workspace.Stations`. The character spawns facing the first four rows; `RunTime` is behind it. Where nothing else is said, a `Highlight` has its default look: red at half, a white outline.

## Adornees, at Z -22

| Station | Shows |
|---|---|
| `OnPart` | A `Highlight` in a part |
| `OnMeshPart` | In a `MeshPart`, a ring, so the outline has an inner edge |
| `OnModel` | In a model of seven parts, outlined as one shape |
| `OnSpecialMesh` | In a part whose `SpecialMesh` draws a star larger than the part |
| `AdorneePart` | `Adornee` names the ball; the `Highlight` is `Workspace.Elsewhere.ToPart` |
| `AdorneeModel` | `Adornee` names the table; the `Highlight` is `ReplicatedStorage.ToModel` |
| `NoAdornee` | One in a folder with no `Adornee`. It must show nothing, as must `Workspace.Elsewhere.ToNothing` |
| `Shapes` | A block, a ball, a cylinder, a wedge and a corner wedge, one `Highlight` each |

## Looks, at Z -48

The same rig with each look: `Fill0`, `FillHalf` and `Fill1` for `FillTransparency` 0, 0.5 and 1; `OutlineHalf` and `Outline1` for `OutlineTransparency` 0.5 and 1; `Orange` and `Blue` in colours of the public guide; and `BothClear`, both at 1, which must show nothing.

## Depth, at Z -74

Each stands partly behind a wall.

| Station | Shows |
|---|---|
| `TopPart`, `TopModel` | `AlwaysOnTop` |
| `OccludedPart`, `OccludedModel`, `OccludedMesh` | `Occluded` |
| `OccludedGlass` | `Occluded` behind a wall of glass |
| `Through` | An `AlwaysOnTop` part behind an `Occluded` one |
| `Off` | `Enabled` false: must show nothing |

## Together, at Z -100

| Station | Shows |
|---|---|
| `Overlap` | Two parts, one before the other, each with its own |
| `Nested` | A model with one, inside a model with another |
| `NestedPart` | A rig with one, whose head has its own |
| `Character` | A rig whose `HumanoidRootPart` has a `Transparency` of 1 and is larger than its torso |
| `SeeThrough` | Parts of `Transparency` 0.5, 0.9 and 1 |
| `Decals` | Parts with a `Decal`, under fills of 0.5 and 1 |
| `CutOut` | A flat mesh cut out by the alpha of its `SurfaceAppearance` |
| `Twice` | Two in one part, `First` red and `Second` green |

## RunTime, at Z 30

`StarterPlayer.StarterPlayerScripts.HighlightsAtRunTime` changes these on the client.

| Station | Does |
|---|---|
| `Toggle` | Turns `Enabled` over each second |
| `Colours` | Tweens `FillColor` and `OutlineColor` |
| `Fades` | Tweens `FillTransparency` to 1 as `OutlineTransparency` goes to 0 |
| `Moves` | Moves `Adornee` from a ball to a box to a rig |
| `Makes` | Makes a `Highlight` in a star each two seconds and destroys it a second later |
| `Many` | The L key makes 300 boxes with one each, and takes them away again. The public limit is 255, so the last of them stay plain |

The script also highlights what the mouse is over, in any station: the model a part is in, or the part where only the station holds it.

## The assets

| Id | What |
|---|---|
| 900070000000001 | Mesh of a ring |
| 900070000000002 | Mesh of a five-pointed star |
| 900070000000003 | Mesh of a flat square |
| 900070000000004 | Image of a target, clear outside it |
| 900070000000005 | Image of a flower with holes, for its alpha |

They are not on Roblox, so Studio shows the meshes and images only once they are uploaded and the ids changed in a copy.

## What to compare with Studio

The numbered list is 174 to 182 of [to verify](design/to-verify.md).
