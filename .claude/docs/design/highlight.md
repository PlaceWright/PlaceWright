# Highlights

Part of the [headless core design](../core-design.md): the `Highlight` instance from the tree to the picture. [The highlight place](../highlight-place.md) shows each case. The frame it is drawn in is in [rendering](rendering.md).

A `Highlight` lays a colour over a part or a whole model and draws an outline round it as one shape. Every property is read each frame, so a script, a tween or a change the server sends shows in the next one.

## What the public documentation says

- It marks its `Adornee`, or its parent where that is not set. It may be kept in storage, with an `Adornee` in the world.
- A client shows 255 at once; more are left out silently, and those with `Enabled` off count.
- `AlwaysOnTop` shows through whatever is before it, `Occluded` does not.
- One off the screen, switched off or wholly clear costs nothing to draw.

The guide's pictures show the rest that is not a guess: a fill is mixed with the picture as sRGB numbers and is not lit; an `AlwaysOnTop` fill lies on the wall's own look; and the outline of an `Occluded` one goes round what can be seen of it, along the edge of what hides the rest.

## From the tree

`placewright_scene::blocks_and_highlights` gives a frame's blocks and its `Highlight`s, each with the numbers of the blocks it marks. `DataModel::instances_of` lists the instances of a class in the order they were made without walking the tree, so a place with no highlight pays nothing.

Each of these is **Proposed**, and [to verify](to-verify.md) 174 to 178:

- The 255 are the first made of all in the tree, wherever they are.
- A part belongs to the innermost highlight round it: its own, else that of the nearest model. One switched off leaves its parts to the one outside it; one that is on and wholly clear keeps them. Of two that mark one thing, the one made last shows.
- A highlight on a part marks that part alone, not the parts inside it. One that comes to `Workspace` itself, or to anything not a part or a model, marks nothing.
- A part with a `Transparency` of 1 is not marked. Any less, and it is marked in full.
- A `ForceField`'s ball is not marked.

## In the picture

`highlight/mod.rs` draws them after everything in the world but the interfaces, in two passes:

1. **Marks.** What is marked is drawn again into a picture of numbers, one byte for each of the four samples of a pixel, with a depth of its own. Each highlight has a number, 1 the frontmost. An `Occluded` one leaves out the samples that something solid stands before, by the picture's depth. An `AlwaysOnTop` one has the nearer half of the depths to itself, so it shows through the other highlighted things. A custom mesh that its image cuts out is cut out here too.
2. **Lay.** Each pixel that can be reached reads the numbers near it. A sample with a number gets that highlight's fill; the nearest highlight in front of it, within an outline's width, gets its outline over that. Only the 32-pixel squares that a marked part's box touches are drawn.

So the cost hangs on how much of the picture is marked, not on how many highlights mark it, and a model's parts have no line between them. The pass is mixed through a view of the picture as sRGB numbers; where a device has no such view it is mixed in linear light instead.

Each of these is **Proposed**, and [to verify](to-verify.md) 179 to 182:

- An outline is 3 pixels wide on a picture 900 high and grows with it. It lies outside the shape.
- The numbers go `AlwaysOnTop` first, then by the nearest point of what is marked, and one inside another before it. So the outline of the nearer lies on the fill of the farther.
- What can be seen through hides no highlight. Highlights lie over glass and water, and under interfaces in the world.

## Cost

On the highlight place at 1600 by 900, with four rows of stations in view, highlights take the device 0.06 ms of 0.26 on a GeForce RTX 5090 Laptop and about 2.3 ms of 11 on the integrated Intel adapter. With no highlight in the place, a frame costs what it does without the feature. At a lower [quality level](rendering.md#quality-levels) they are drawn at the picture's lower resolution.
