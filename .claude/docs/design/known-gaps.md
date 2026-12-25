# Known gaps

Part of the [headless core design](../core-design.md): what is not built yet, across every topic.

These are not built. Each is needed by the milestone named.

2. **Hostile place files.** `rbx-dom`'s binary reader panics on some malformed input and sizes allocations from the file's own counts. The loader checks the framing first and catches panics, so truncated and corrupted copies of the Baseplate return errors, but a crafted file can still abort the process. Acceptable while the packager reads only the developer's own files.
4. **The script API's methods and events are listed by hand.** They move to the public API dump when the script API widens (rung 2).
5. **Part of what is solid is only a box.** A union that [cannot be made](meshes.md#unions) from its parts is its box. The rough terrain materials, slate, rock, basalt, cracked lava and ice, are rough by a noise of our own, as Studio's cannot be known from its results, so a point of their ground is up to a stud from where Studio has it.
7. **Physics is not yet Studio's to the last part.** [The physics places](../physics-places.md#where-we-differ) list what differs. The furthest off are parts that only friction makes roll, and welded balls and wheels on a ramp. [Air](physics.md#air) has never been compared.
8. **The sync walks every instance under `Workspace` each step.** It moves to change signals when place size makes that cost matter.
9. **Parts are drawn in our own materials.** A material's pattern and a finish lie on a head, a bevel, a round or a slope as on the nearest face of its box, so a wedge's slope shows its top surface stretched along the slope. Materials are our own patterns, not Studio's images, so each is like Studio's in kind and colour and not in detail. Glass does not bend or hide what is behind it, a force field has no moving pattern, neon has a glow only from a `BloomEffect`, and metal mirrors only the sky's light, not the scene.
10. **See-through blocks are sorted by their centres,** so two that cross, or a large one round a small one, can blend in the wrong order.
11. **An image is drawn only if the pack holds it:** nothing is fetched by id as the game runs, and a surface naming any other is not drawn.
12. **The whole scene is re-read every frame,** and only custom meshes and terrain are left out where they are out of view. It moves to change signals when place size makes that cost matter.
13. **Input the interface takes is only marked.** `gameProcessedEvent` is true for it. A layer's `InputSinkEnabled`, which no public page describes, is not read.
14. **Some input falls short.** Keys are named as on a US keyboard, a trackpad's pan is a wheel, the motors in triggers do not run, a phone does not shake, and a browser hears only gamepads of the standard layout. [The input list](../features/input.md) has every member.
17. **The default player module has no `GetCameras`.** [Pathfinding](pathfinding.md) takes every part that collides to be in the way, whatever its collision group.
19. **A `Humanoid` falls over only when told to,** as one box and not limb by limb. It does not trip, and a swimmer's or climber's capsule stays upright while its body leans.
20. **A character is a capsule** with its colliding limbs beside it, so an arm that a script has collide is a box or a hull and the torso is round. `CollisionType` is not read. One moved by a [`ControllerManager`](controllers.md) is a box about the head and the trunk.
21. **A floor steeper than about 75 degrees holds no character,** whatever `MaxSlopeAngle` says, and neither does a gap narrower than the capsule that lies under its middle: the character drops until the capsule itself rests on the sides.
23. **The controller walks every instance under `Workspace` each step** to find the characters, as the physics sync does for parts.
24. **A hidden character casts no shadow,** because no see-through block does.
25. **What a script welds to a limb follows it.** An anchored part welded to a limb is carried along instead of holding the character.
26. **Part of animation is not built.** `Animator:RegisterEvaluationParallelCallback`, root motion and what an `AnimationRigData` holds are on no public page, a `ValueCurve` from a file has no keys, and the poses of a face in a mesh file are not read, so only a face whose poses a script gave moves. [Animation](../features/animation.md) lists every member.
27. **What an animation graph picks at random is each side's own.** The sides send each other a track's parameters and not what its nodes have chosen, so a `RandomSequence` with a `Seed` of -1 plays in another order on each client, and a client that joins late starts a graph from its beginning.
28. **The default animation script has one clip for each thing a character does.** No blend between a walk and a run, the chat's `/emote` plays none, and none of the values a place sets to change the default animations. `PlaceWrightDev.DefaultRig()` is temporary.
29. **Joints are found by walking every instance under `Workspace` each step,** and each `Animator` walks its rig. Both move to change signals when place size makes that cost matter.
30. **The default rig is simple shapes,** and its look has been judged from still pictures only. The head and hair of a tall character stand above the controller's capsule.
31. **Post effects work from the finished picture,** after its tone curve, so everything past white glows alike, and `ColorGradingEffect`'s retro tones are only a cut at white. What is seen through is as sharp as what is behind it. A colour table (`ColorLutContent`) is not read.
32. **Clouds are only in the sky.** They are not in the water's mirror. `Lighting.AmbientOcclusionIntensity` and `LightAttenuationMode`, which no public page describes, are not read.
33. **Shadows are simple.** See-through blocks cast none, nothing past 520 studs is shadowed, and there is no darkening in corners. Of the lights in the world, 24 shadow maps' worth cast shadows, a `PointLight` taking six of them, and parts that can be seen through cast none.
34. **Reflections are only the sky.** Smooth and reflective things mirror its images or its six colours, and nothing mirrors the scene.
36. **Clothes on the default character are laid by our own rule.** The image coordinates of the cages Roblox garments are made for are in Roblox's own files, which this repo does not hold, so a garment goes [by where it is](appearance.md#on-the-default-character) and not by its image, and one made for a body of quite another shape can sit wrong. `BodyPartDescription.HeadShape` is only held.
37. **A dead character built with `AnimationConstraint`s** does not go limp: they hold as they did, with `BreakJointsOnDeath` on or off. One that did goes on stirring by about 0.02 studs a second, so its parts are sent until it is gone.
38. **`Player.Presence` says `Connected` from the start.**
40. **A `ForceField` is a plain ball,** with no sparkle and with flat sides at its rim, and only `TakeDamage` asks about it.
41. **Destroyed instances are never released.** A destroyed character leaves the tree but keeps its slots in the `DataModel`, as every destroyed instance does: nothing knows when no script refers to it any more.
42. **Health and the spawn locations are found by walking every instance under `Workspace`,** the first once a step.
43. **One thin ray finds what is in the camera's way,** so the edge of the view can still cut into a wall or the ground.
46. **Not everything is shown between steps.** What a tween or a script does to the interface, a size, a colour or the controls of a face also goes once a step.
47. **A track a script registered an animation for is seen on one side,** as on Roblox.
49. **QUIC's limits.** A client that joins in the moment a certificate is renewed may hold the old address and be refused until it asks again, an address without a certificate hash is refused, a browser client has no WebTransport fallback where UDP is blocked, and nothing holds back a client that sends faster than its server reads: what arrives is queued without a limit, on the loopback too.
50. **The coordinator's API is the first cut.** A join that starts a server holds every request behind it until that server is up; a native client cannot check a public authority's certificate against the system's roots; a game server that hangs but does not exit is not told from a healthy one; and the windowed player cannot play alone and let others join in one run.
51. **Walls that muffle and echo are our own guess.** What `AcousticSimulationEnabled` does to a sound was not compared with Studio by ear. See [sound](sound.md#where-it-is-heard-from).
52. **A character pushes loose parts by a rule of ours,** with a set force and not by a contact. A part another side simulates is pushed after the time the word takes to cross.
54. **Part of the interface is out of scripts' reach.** `Play`, `Pause` and the events of a `VideoFrame` work in the engine and are not given to Luau. [The GUI list](../features/gui.md) has every member.
55. **Words in the world have no mipmaps,** so they shimmer far away, and shadows do not fall on a GUI.
56. **A layer of the interface is painted whole** when anything in it changes: 2.7 ms for 3,000 labels.
57. **A respawn clears only what was copied.** An interface a script made in `PlayerGui` on the client stays.
58. **Highlights are ordered whole.** Which of two overlapping highlights draws its outline over the other goes by the nearest point of each, so one round a long wall that passes the camera counts as nearer than a figure standing before its far end. A `Highlight` does not mark a `ForceField`'s ball. [Highlights](highlight.md) lists what is guessed.
59. **Some constraints fall short.** A long chain of hinges is left to the engine's own solver, which lets it stretch. What lands on a rope is felt by its other links only after the step. A `WeldConstraint`'s stored `State` is not read. [Constraints](constraints.md) lists what is guessed.
60. **Particles are only pictures on the client.** A particle that cuts into a part shows the cut as a hard edge. The images that warp a particle or add detail to it are not read, and `FlipbookIncompatible` is not shown.
61. **How far an explosion throws a part** and the shape of its crater are guesses.
62. **Effects are sorted by their middles.** Two emitters inside each other are drawn one wholly over the other, and a long beam or trail by its middle alone.
65. **A `Collection` whose selector has `:in-radius` and no tag** looks at every instance under its root in each step, since a part can move into range without telling. One is cheap; many in a large place are not.
66. **A separate server has no images of the pack**, so `CreateEditableImageAsync` and `ComposeDecalAsync` of one raise an error there; on a client and in single player they work. A decal with maps and no colour image is not drawn.
67. **Trigonometry is 64-bit** where Studio's is 32-bit, so a result can differ in its last digits.
68. **The persistent players of a model, `Capabilities` and `Sandboxed` are only kept.** There is no streaming for the first, and no script has fewer rights than another.
69. **Solid modelling holds up the step it runs in.** An operation is worked out on the thread the game runs on, and one that comes to over 60,000 faces is an error, where Roblox makes the result simpler. A solid [off the middle of its part](solid-modelling.md#operations-on-parts) is drawn and collides where it is, but a query of parts' boxes, a selection box, and water or air take the part's own box. Content the game made that only a script variable names may be dropped once 32 MB more is made.
70. **A pointer in the way of handles goes by what physics sees.** A part with both `CanQuery` and `CanCollide` off hides a handle in the picture and not from the pointer, and a clear part of an `ImageHandleAdornment`'s image is pressed as the rest.
71. **A mesh has the levels of detail its file holds.** None is made for a file or a union that has only one, so that is drawn in full at any distance.
72. **A coordinator that stops forgets its reserved servers.** An access code a game saved is then no longer good, where Roblox keeps it for good. Reserving again gives a new one.
73. **Videos are decoded by the processor.** The browser client decodes between its frames, so one much above 1280 by 720, or several at once, costs it frames. The decoded sound of a video stays in memory until the client ends. [Video](video.md#not-built) lists what scripts cannot reach.
74. **Scripts do not reach clicks, prompts, drags or the chat.** The engine does all of them on both sides, and their signals, callbacks and methods are not given to Luau; nor does `SetCoreGuiEnabled` with `Chat`, `SetCore` with `ChatActive` or the game's text filter reach the chat. The [interaction list](../features/interaction.md) and the [chat list](../features/chat.md) say which.
