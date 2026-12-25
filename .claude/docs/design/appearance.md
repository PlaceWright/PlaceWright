# Appearance

Part of the [headless core design](../core-design.md): how a character looks, and how a player's own look is to reach it. The code is `appearance` in `placewright-players`; clothes are drawn by `parts/clothing` in `placewright-scene`. What is built of each member is in [the feature list](../features/characters.md#humanoid-looks).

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

**What an asset id stands for.** A description names clothes, accessories and limbs by asset id. `Runtime::add_model(id, instance)` gives the server one of the game's own models for an id, and the first `Accessory`, `Shirt` or limb in it is copied. Clothes and faces with no such model take the id as that of an image. Any other id that is not there gives a warning and is passed over. Nothing is ever fetched. No host calls `add_model` yet; the pack holds the models, and [a feed](game-models.md) gives them out.

An `AccessoryDescription` or `BodyPartDescription` may hold the thing itself, as its `Instance`, and that needs no asset.

## Layered clothing

A garment is a `MeshPart` with a `WrapLayer`, whose inner cage is `ReferenceMeshContent` and outer cage `CageMeshContent`. It is bent so that its inner cage lies on the outer cage of what is under it: the `WrapTarget`s of the body, then each lower layer by `Order`. Points of two cages with the same image coordinates are the same point of the body. **Proposed:** all of how, which is ours; what the public pages leave open is 405 to 421 in the [list to verify](to-verify.md).

- `placewright-mesh` (`wrap`) does the sums. `fit` takes the limbs, the layers and the garment and gives one mesh in the space of the garment's part. Each vertex moves with the nearest place on the inner cage, as that place moves and turns.
- Its bones are the limbs, named `#0`, `#1` and so on, the bones in them (`#0/Name`) and its own. A garment made with bones named as the limbs or their bones takes those; `AutoSkin` gives it the weights of the body under it.
- **What wears it** is the nearest model above it that is not itself worn. The limbs are its parts that have a `WrapTarget`, or that `Motor6D`s or `AnimationConstraint`s move, and that are not in an accessory or a tool. They are taken at rest, by the joints alone and without their `Transform`, so an animation changes nothing. `WeldConstraint`s and rigid constraints count, so a model a script or a place dresses is one too.
- A garment that is off, that has a cage missing, or that no joint holds to a body is drawn as an accessory is.

**When it is worked out.** `placewright-scene` (`parts/worn.rs`) reads what a garment is made from, its recipe, and reads it again only when the tree's journal tells of a change to that. A mesh is named by its recipe (`fit:<hash>`), so clothes alike on bodies alike are one mesh. The [feed](meshes.md#loading) fetches the cages and makes the mesh, off the frame's thread where the host has others; the last fit is shown until the next is there. A frame then reads only where the limbs are. Nothing crosses the wire for it: each client fits what it sees.

**What it costs.** Twenty characters in three garments each take 1.3 ms a frame to read from the tree, the same as with the garments not fitted. One garment of 6,000 corners over two others takes 28 ms, once; in the browser that is one long frame. These are times of a release build on the development machine.

A `WrapDeformer` reshapes its `MeshPart` by what lies between the cage of the `WrapTarget` beside it and its own, by the same sums, and clothes lie on its cage.

## A player's own look

PlaceWright is to have its own system by which a player picks how they look when they first play a game, which the developer can turn off or customise when packaging. It is not built. What it plugs into is:

1. **It arrives as the properties of a `HumanoidDescription`.** `Runtime::set_appearance(user_id, look)` takes each property that is not as usual, by name, before the player joins or while they play.
2. **It is kept with the user** until they leave, and worn at every spawn through the same path as `ApplyDescription`. `CharacterAppearanceLoaded` fires once it is on.
3. **Scripts see it.** `Humanoid:GetAppliedDescription` and `Players:GetHumanoidDescriptionFromUserId` give it back, and `Player.CharacterAppearanceId` may name another user who is here.
4. **What comes first,** as on Roblox: `LoadCharacterWithHumanoidDescription`, then the place's own `StarterCharacter`, which no choice dresses, then its `StarterHumanoidDescription`, then the player's choice unless `CanLoadCharacterAppearance` is false, then our default rig.

The options come only from the game's own pack or our own originals, never from Roblox's avatar items.

**Proposed,** for when it is built:

- **What the options are:** body colours, height and width, and a small set of our own hair, faces and clothes, to which a game adds its own.
- **Where the choice is kept:** with the player's saves on their own computer. A client sends it in its join and the server checks it against what the game offers.
- **The project file:** the table `[avatar]`, which the packager already sets aside: whether players choose at all, which options are offered, and the look a game gives everyone.

## Clothes as they are drawn

A `Shirt` or `Pants` is one image of 585 by 559 pixels, cut as the public template shows. Each face of a limb shows its piece, by an image repeated so large that no second copy is seen. The parts of an R15 limb share the height of its piece by their own heights. `Pants` lie under a `Shirt`, that under a `ShirtGraphic`, and a part's own decals over them all. **Proposed:** how an R15 limb shares its piece.
