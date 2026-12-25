# Appearance

Part of the [headless core design](../core-design.md): how a character looks, and how a player's own look reaches it. The code is `appearance` in `placewright-players`; clothes are drawn by `parts/clothing` in `placewright-scene`. What is built of each member is in [the feature list](../features/characters.md#humanoid-looks).

It is the server's work. A client's copy receives what came of it, as parts, welds and values. A script's own change is followed at once, and the rest is looked at each step.

## Attachments

The default rig gets the attachments an R15 body has, as it is built: each joint's `<joint>RigAttachment` on both of its parts, and the points things hang on, such as `HatAttachment` on the head, `BodyBackAttachment` on the upper torso and `RightGripAttachment` on the hand. Their names are the documented ones and their places are worked out from our own parts. A `StarterCharacter` keeps its own.

## Accessories

An `Accessory` in a character is held by a `Weld` named `AccessoryWeld` in its `Handle`, from the first attachment of the handle whose name a limb's attachment has too. One with attachments that match nothing stays unattached, as documented. One with none hangs on top of the head by its `AttachmentPoint`. The handle then neither collides nor weighs anything. One that leaves the character loses its weld.

## Colours

A `BodyColors` colours the parts of its character once when it comes, and after that each limb whose colour in it changes. So a script may still colour one part by itself.

## Size

Six `NumberValue`s in the `Humanoid` say the size of an R15 body: `BodyWidthScale`, `BodyHeightScale`, `BodyDepthScale`, `HeadScale`, `BodyTypeScale` and `BodyProportionScale`. While `AutomaticScalingEnabled` is on, a change of one resizes the parts, their attachments and file meshes, the ends of the joints, the hip height and what is worn; the soles stay where they are.

Sizing goes from what the body is to what it should be. The `Humanoid` and each accessory keep the scale they were last brought to in hidden properties, so a copy of a scaled character is not scaled twice. A body whose parts hold an `OriginalSize`, as one saved from a running game does, is taken to be at its size already.

**Proposed:** `BodyTypeScale` 1 makes a body 1.25 times as tall, and `BodyProportionScale` 1 with it 0.85 times as wide and deep. The real body types have shapes of their own, which are Roblox's.

## Descriptions

`Humanoid:ApplyDescription` does, in order: the limbs and their colours, the clothes, the face, the sizes, the accessories and the animations. It then keeps a copy of the description in the `Humanoid`, in place of the one before, and fires `ApplyDescriptionFinished`; a client fires it as the copy arrives. An `AccessoryDescription` gives its `Order` and `Puffiness` to a garment with a `WrapLayer`, and its place and size to any other; the copy says in `IsLayered` which it was. It takes off only what the last description put on, and `ApplyDescriptionReset` takes off every accessory.

- `GetAppliedDescription` gives a copy of the one it keeps. For a character that was never dressed it gives one that says how it looks, so putting that back changes nothing.
- A colour is only acted on once it was set: a description made by a script and left without colours does not turn a body black. **Proposed.**
- Clothes drawn on our own rig are taken off the half of the body that a shirt or trousers cover.

**What an asset id stands for.** A description names clothes, accessories and limbs by asset id. The call that dresses waits until every model named [has come from the pack](game-models.md), as a first spawn does, and the first `Accessory`, `Shirt` or limb in it is copied. An R15 limb is what the asset's folders `R15ArtistIntent`, `R15Fixed` or `R15` hold, an R6 one its `CharacterMesh`. Clothes and faces with no such model take the id as that of an image. Any other id that is not there gives a warning and is passed over. Nothing is ever fetched. An id below zero is a piece of [our own](#a-players-own-look).

**Make-up.** Each `MakeupDescription` becomes a `Decal` on the head, the lowest `Order` lowest. **Proposed:** an asset of several images makes one `Decal` of each.

An `AccessoryDescription` or `BodyPartDescription` may hold the thing itself, as its `Instance`, and that needs no asset.

## Layered clothing

A garment is a `MeshPart` with a `WrapLayer`, whose inner cage is `ReferenceMeshContent` and outer cage `CageMeshContent`. It is bent so that its inner cage lies on the outer cage of what is under it: the `WrapTarget`s of the body, then each lower layer by `Order`. Points of two cages with the same image coordinates are the same point of the body. **Proposed:** all of how, which is ours; what the public pages leave open is 405 to 421 in the [list to verify](to-verify.md).

- `placewright-mesh` (`wrap`) does the sums. `fit` takes the limbs, the layers and the garment and gives one mesh in the space of the garment's part. Each vertex moves with the nearest place on the inner cage, as that place moves and turns.
- Its bones are the limbs, named `#0`, `#1` and so on, the bones in them (`#0/Name`) and its own. A garment made with bones named as the limbs or their bones takes those; `AutoSkin` gives it the weights of the body under it.
- **What wears it** is the nearest model above it that is not itself worn. The limbs are its parts that have a `WrapTarget`, or that `Motor6D`s or `AnimationConstraint`s move, and that are not in an accessory or a tool. They are taken at rest, by the joints alone and without their `Transform`, so an animation changes nothing. `WeldConstraint`s and rigid constraints count, so a model a script or a place dresses is one too.
- **Fitting maps** have a patch of the garment keep its shape. `TargetShaping` says how much of its own size it keeps there too: at 0 it is as large as the body has it, at 1 as it was made.
- A garment that is off, that has a cage missing, or that no joint holds to a body is drawn as an accessory is.

**When it is worked out.** `placewright-scene` (`parts/worn.rs`) reads what a garment is made from, its recipe, and reads it again only when the tree's journal tells of a change to that. A mesh is named by its recipe (`fit:<hash>`), so clothes alike on bodies alike are one mesh. The [feed](meshes.md#loading) fetches the cages and makes the mesh, off the frame's thread where the host has others; the last fit is shown until the next is there. A frame then reads only where the limbs are. Nothing crosses the wire for it: each client fits what it sees.

**What it costs.** Twenty characters in three garments each take 1.3 ms a frame to read from the tree, the same as with the garments not fitted. One garment of 6,000 corners over two others takes 28 ms, once; in the browser that is one long frame. These are times of a release build on the development machine.

### On the default character

A garment made for Roblox's bodies pairs with them by the image coordinates of its cages, and those of the bodies are in Roblox's own files. So the default character has cages of ours, one box with round edges about each limb and a rounder one about the head (`wrap/plain.rs`), whose image coordinates lie beyond any image. A garment on such a body is laid by where it is: each point of its inner cage goes to the nearest place on the limb it is at, and a limb that faces another way than the cloth counts as further off, so the inside of a sleeve goes to the arm and not to the chest beside it. A second garment pairs with the first by its image as usual. **Proposed:** all of it.

### Images by a cage

A `Decal` with a `WrapTextureTransfer`, in a `MeshPart` with a `WrapTarget`, is an image drawn for the cage. `Transfer` in `placewright-mesh` (`wrap/transfer.rs`) lays the part's mesh out by it: each corner takes the image coordinates of the nearest point of the cage, `UVMinBound` at 0 and `UVMaxBound` at 1, and what is outside is cut off. A triangle over a seam of the cage's image keeps to the side its middle is on. Where a `ReferenceCageMeshContent` is given, what of the cage that lacks is left out.

- **Drawn,** it is a block of its own over the part, the same mesh a little off it, made by the feed as a fitted garment is and bent by the same bones and face.
- **For scripts,** `CreateTextureInCageSpaceAsync` and `CreateTextureInTargetSpaceAsync` carry an `EditableImage` between the two layouts, two pixels past each edge so that no seam shows, and `PrepareProjectionMeshDataAsync` keeps the laid out mesh for the projecting brushes until what it was made of changes.
- **Proposed:** the distance of 0.004 studs, the size of a carried image, which is that of the one given, and a transfer that cannot be made, whose image is not shown.

A `WrapDeformer` reshapes its `MeshPart` by what lies between the cage of the `WrapTarget` beside it and its own, by the same sums, and clothes lie on its cage.

## A player's own look

A player's Roblox avatar is never fetched. In its place the player chooses how it looks: the first time it plays a game that offers a choice, a panel asks, and the core menu opens it again. **Proposed:** all of how; that there is such a choice, that a developer can turn it off or change it, and that its options are never Roblox's avatar items, is decided.

**What is offered** (`appearance/choice.rs`) is in the list of [details](game-models.md#what-a-pack-says-of-assets) both sides have: our own 29 pieces, being hair, faces, shirts and trousers (`appearance/own.rs`, their meshes and images made in `placewright-scene`, `pictures/wardrobe.rs`); what the game adds by asset id, with one accessory at a time; 14 colours of skin; and a height and width from 80% to 120%. The [project file's `[avatar]`](../packager.md#the-project-file) says which. A place with no project offers nothing.

**From the choice to the character:**

1. The client keeps the choice as text and tells the server as its first word after joining, as [`Request::Look`](characters-over-the-wire.md), empty if there is none yet. The first character waits for that word, 3 seconds at most.
2. The server takes of it only what is offered, and makes a `HumanoidDescription` of it over the look everyone has. It goes the same way as `ApplyDescription`, and `CharacterAppearanceLoaded` fires once it is on.
3. While the panel is open each press is told too, and the character wears it at once. **Done** has the host keep it.

`Humanoid:GetAppliedDescription` and `Players:GetHumanoidDescriptionFromUserId` give it back, and `Player.CharacterAppearanceId` may name another user, who is here or whose look the pack has.

**What comes first,** as on Roblox: `LoadCharacterWithHumanoidDescription`, then the place's own `StarterCharacter`, which no choice dresses, then its `StarterHumanoidDescription`, then what a host or a player chose unless `CanLoadCharacterAppearance` is false, then the pack's look for that user or for everyone, then our default rig. A place with either of the first two of its own has no panel. A host may still give a user's look itself, with `Runtime::set_appearance`.

**The panel** (`placewright-client`, `looks`) is made of real instances in the client's `CoreGui`, so it is pressed as any interface is, in the native player and in the browser. It shows the character in a `ViewportFrame` beside a row for each thing offered.

**Where it is kept:** `look.txt` with the [player's saves](../packager.md#the-project-file), and in a browser the page's storage. A choice names pieces by id, so an id once given stays that piece's; one that is no longer offered is passed over.

## Clothes as they are drawn

A `Shirt` or `Pants` is one image of 585 by 559 pixels, cut as the public template shows. Each face of a limb shows its piece, by an image repeated so large that no second copy is seen. The parts of an R15 limb share the height of its piece by their own heights. `Pants` lie under a `Shirt`, that under a `ShirtGraphic`, and a part's own decals over them all. Where two parts of a limb meet, the faces that touch show the row of the image at the joint, so that a bent knee shows no gap in the cloth. **Proposed:** how an R15 limb shares its piece, and the faces between.
