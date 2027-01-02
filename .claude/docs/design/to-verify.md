# To verify

Part of the [headless core design](../core-design.md): behaviour still to check against Studio or public documentation, across every topic.

1. Whether `SignalBehavior.AncestryDeferred` defers only the events of changes in ancestry, as Roblox's page on the enum says. The design defers all.
2. Whether "Attempt to set `X` as its own parent" shows the full name or the name alone. The design shows the full name; the measurement used an instance with no parent, where the two are the same.
3. `Stepped` receiving the time and the step length. Public documentation says so; it could not be measured in edit mode.
4. What happens to the task that would be the 81st in a chain of deferred tasks. The design keeps it for the next resumption point.
5. The re-entrancy error for a signal: whether the class named is the instance's or the one that declares the signal, what a signal from `GetPropertyChangedSignal` is called (the design writes `TransparencyChanged`), and whether the script is named in full or by its `Name`.
6. Whether a thread that waits on a signal (`Wait`, `WaitForChild`) is still resumed by an event dropped at the re-entrancy limit. The design resumes it.
7. What a number property does with a value that is not a number, a string, a boolean or nil, such as a table. The design raises the wrong-type error.
8. Whether an instance property other than `Parent` raises the `invalid argument #3` error for a wrong value. The design raises the wrong-type error.
9. What an enum property does with an item of another enum, and with a number that is not whole. The design raises for both.
10. How a float shows in `tostring` of a `Vector3` and the other value types when it is not exact, such as 0.1. The design prints the shortest text that reads back as the same 32-bit float.
11. The error for a missing argument of `Connect`, and for an argument of the wrong type to a method.
12. Whether a thread shares the script timeout of the thread that started or resumed it.
13. Physics against Studio: how far a dropped part bounces and how soon it rests, whether an anchored part below `FallenPartsDestroyHeight` is left alone (the design leaves it), and whether the height is compared with a part's centre.
14. The capsule's surface and bounce, and the 0.28 m stud as the physics length unit. All three are choices, not measurements.
15. Which way up an image lies on each face, and whether a face mirrors it. The design is in [the frame](rendering.md#the-frame); public documentation does not say.
16. Where the first tile of a `Texture` starts and which way `OffsetStudsU` and `OffsetStudsV` move it. The design starts at the face's top left corner and moves the tiles left and up. The Baseplate cannot tell: its face is a whole number of tiles from any corner or from the middle.
17. How a tint and a transparency blend a `Decal` over its part. The design multiplies the image's colour by `Color3` and its alpha by one less `Transparency`, and mixes it with the part's colour as sRGB numbers. The mixing is fitted to the Baseplate's ground alone.
18. Whether a `Decal` still shows on a part whose `Transparency` is 1. The design shows it.
19. Whether a key held when the window loses focus gets an `InputEnded`, in what order, and with which `UserInputState`. Public documentation says only that input events do not fire without focus. The design ends each with `End`, before `WindowFocusReleased`.
20. Whether one `InputObject` is reused for every press of a key. Public documentation says an object is made when an input begins and lasts until it ends. The design keeps one for each key, button, the movement and the wheel.
21. `GetMouseDelta()` while the mouse is free. Its own documentation says zero; the documentation of `MouseBehavior` says it is the same locked or free. The design gives zero.
22. The order of `PreRender`, `RenderStepped` and the functions bound to the render step, and whether deferred signals are flushed between input events. The design runs the bound functions, then `PreRender`, then `RenderStepped`, and has a resumption point after each event.
23. What binding a name twice with `BindToRenderStep` does. Studio raises nothing; the design replaces the first function.
24. `JumpRequest`. Public documentation says it fires several times for one request and not at all without a character. The design fires it once for each press of Space.
25. The `Position` of a keyboard `InputObject`, and the `Delta` of a mouse button's. The design gives zero for both.
26. How far `CFrame.lookAt` may be from straight up or down before the X axis is taken as up, and what it does when `up` is given and runs along the look. The design switches only when the two are parallel, for any `up`.
27. The text of an error for a wrong argument to a value method such as `CFrame:Lerp`. Studio writes `Unable to cast double to CoordinateFrame`; the design writes `invalid argument #2 to 'Lerp' (CFrame expected, got number)`.
28. Whether `Humanoid:Move` with `relativeToCamera` follows the camera as it turns afterwards. The design turns the direction once, when the call is made; the control script calls it every frame.
29. The order of `Jumping`, `FreeFalling` and `StateChanged` for one change, whether `Jumping(false)` fires at all, and how long `Jumping` lasts. The design fires the signal of the state left, `StateChanged`, then the signal of the state entered, and leaves `Jumping` after one step.
30. When `Running` fires and with which speed. The design tells the measured speed over the ground when it changes by more than 0.1.
31. Whether `MoveDirection`, `FloorMaterial` and `Jump` fire `Changed` when the engine changes them. The design fires them.
32. What `Humanoid.Jump` set in the air does, and how soon it reads false again. The design drops it in the next step.
33. `ChangeState(Jumping)` in the air, and `ChangeState` to a state such as `Physics` or `Seated`. The design jumps for the first and only holds the others until the next step.
34. The states a new character passes through. The design goes from `None` to `Freefall` or `Running` in its first step.
35. The state of a character sliding down a floor steeper than `MaxSlopeAngle`. The design says `Freefall`.
36. Whether a `Move` direction shorter than 1 walks slower, and whether its vertical part is ignored. The design does both.
37. The character's acceleration, its control in the air, how fast it turns and how it settles at its standing height. All are choices; see [movement](character.md#movement).
38. How wide and high the body of a character is where it meets walls and ceilings. Roblox collides its head and torso; the design has one capsule of radius 1 and height 3 about the root part for both.
39. `CanCollide` and `Transparency` of the root part of a character. The design leaves `CanCollide` at its default and sets `Transparency` to 1.
40. What a track that does not loop does at its end. The design holds its last pose, stops it and fades it out over 0.1 seconds.
41. Whether a stopped track goes on through its clip while it fades out, and whether `DidLoop` fires then. The design moves it on and does not fire.
42. How tracks of different priorities mix when the higher one's weight is under one, and what weights that add up to more than one do. The design is in [playback](rig-and-animation.md#playback).
43. What `Play` does to a track that is already playing. The design keeps its time and only fades its weight and sets its speed.
44. `LoadAnimation` for an `AnimationId` that names nothing loadable. The design warns and gives an empty track.
45. Which properties of an `AnimationTrack` fire `Changed`. The design writes `TimePosition` quietly and announces the others.
46. Where a deferred listener of `Stepped` runs. Roblox's documentation has a script write `Motor6D.Transform` in `Stepped` to pose a joint over an animation, which needs the listener to run before the parts are placed. The design runs deferred listeners at the end of the step, after the simulation and the placing.
47. Which part is the root of an assembly. Roblox chooses by rules of its own; the design takes the part that joints hang from and no joint holds.
48. `Massless` on the parts of a default character, and what the character weighs. The design sets it on none.
49. Every lighting constant and the tone curve. They are fitted to Studio's picture of the Baseplate at three times of day with its own `Lighting` values, so how the picture follows `Brightness`, `ExposureCompensation`, `EnvironmentDiffuseScale`, `EnvironmentSpecularScale` and `ShadowSoftness` at other values is a guess. The two environment scales are not used.
50. How `Ambient` and `OutdoorAmbient` combine, and what counts as indoors. The design takes the larger outdoors and `Ambient` alone under a roof, within 160 studs of the camera, with an edge a few studs soft.
51. How `ColorShift_Top` and `ColorShift_Bottom` tint the light. The design multiplies the sun's light by one plus the first, and lights what faces away from it by the second, a quarter as strong as the sun.
52. How the light and the sky change as the sun rises and sets, and how strong moonlight and its shadows are. The design is fitted at 06:30 and midnight only.
53. How `Atmosphere` thins the view, and how strong `Haze`, `Glare`, `Decay` and `Offset` are. The design is near a plain exponential in `Density`, held to Studio's boards at 0.3; that twice the `Density` hides as much in half the distance is a guess, and the other four follow the words of their pages and are fitted to nothing.
54. Which way round the six `Sky` images lie. The design is in [light, shadow and sky](rendering.md#light-shadow-and-sky); the Baseplate's sky is the same all the way round and cannot tell.
55. How the sun and moon images are blended with the sky. The design adds them, so black adds nothing.
56. When `CharacterAdded` fires. Public documentation says both that it fires before the character is parented to `Workspace` and, for `LoadCharacterAsync`, that `Character` is set, `CharacterAdded` fires and then `Changed` fires. The design parents the character, sets `Character`, which queues `Changed`, and then fires `CharacterAdded`.
57. When `CharacterAppearanceLoaded` fires for a character with nothing to load. The design fires it right after `CharacterAdded`.
58. Where a character stands on a `SpawnLocation`. Public documentation says players spawn above it, at different points on its top. The design puts the root part where it stands, over the middle.
59. Where a character spawns in a place with no usable `SpawnLocation`. The design uses the origin.
60. Whether `Player.RespawnLocation` must be enabled, and what a neutral player does with a team's spawn. The design does not ask `Enabled` of it, and opens a team's spawn only to a player of that team.
61. Whether `StarterPlayer`'s walk and jump settings apply over a `StarterHumanoid` or a `StarterCharacter`. The design leaves both as the place made them.
62. When `LoadCharacter` empties the `PlayerGui`, against `CharacterRemoving` and `CharacterAdded`, and whether an interface a script made there goes too. The design keeps what has `ResetOnSpawn` off, and what the client's scripts made.
63. When `Died` and `HealthChanged` fire after a script sets `Health`. The design looks once a step, after the simulation, so they fire in the step that follows the change; a `Health` set and set back within one step is not noticed.
64. The order of `HealthChanged`, `Died` and `StateChanged` at a death. The design fires `HealthChanged`, then `Died`, and `StateChanged` in the next step.
65. What `Health` and the `Humanoid` do when a character falls below `FallenPartsDestroyHeight`, and whether its parts go one at a time. The design destroys every part in one step, sets `Health` to 0 and fires `Died`.
66. What the parts of a dead R6 character do, and how a dead R15 character's parts are thrown about. Studio shows an R15 character's limbs dropping through the floor, which the design does for every rig; it tips each part 20 degrees and gives it no push.
67. Whether a character that a script destroys, or whose `Humanoid` is removed, is respawned. The design respawns only after the `Humanoid` has died.
68. Whether `RespawnTime` is read at the death or when it is up. The design reads it at the death.
69. What `Humanoid:TakeDamage` does to a dead `Humanoid`, and its errors for a wrong argument. The design does nothing to the dead.
70. Where a `Script` whose `RunContext` is Client runs. Public documentation lets it run in more places than a `LocalScript`, such as `Workspace` and `ReplicatedStorage`. The design runs it only where a `LocalScript` runs.
71. Whether a client script is stopped when it is destroyed, disabled or moved out of its container, and whether enabling one starts it. The design starts a script once and never stops it.
72. When the scripts of `StarterCharacterScripts` reach a character. The design copies them when `CharacterAdded` is delivered, with the character already in `Workspace`, ahead of every listener that connected after the player joined.
73. What `StarterPlayer.CreateDefaultPlayerModule` false does. The design leaves out the default control and camera scripts.
74. Whether a place's `PlayerModule` or `Animate` replaces the default by its name alone. The design asks only the name, whatever the class.
75. Which `StarterPlayer` properties a `Player` takes on joining. The design copies the seven in [the starter containers](client-scripts.md#the-starter-containers).
76. The default keys other than W, A, S, D and Space: the up and down arrows walking, the left and right arrows turning the camera, I and O zooming, Shift for mouse lock. They are as public help pages describe the default controls, and were not measured.
77. Every number of the default camera, and whether it follows its subject rigidly. The design trails a moving subject a little; see [the camera script](client-scripts.md#the-camera-script).
78. Whether the zoom is kept across a respawn, and how long the red flash of a death lasts. The design keeps the zoom, and brings the red in over 0.1 seconds and out over 0.5.
79. The `CameraType` of the camera a player gets. The place file's camera says `Fixed`; the design's camera script sets `Custom` once when it starts.
80. Who turns the character with the camera in first person and under mouse lock. The design's camera script does, through `AutoRotate` and the root part's `CFrame`.
81. How much of a first-person character is hidden, and from what distance a near camera hides it. The design hides every part, in first person and under 1.5 studs.
82. How the camera keeps clear of what is behind it. The design casts one ray and stands 0.7 studs off the surface it hits.
83. What `Workspace:Raycast` gives for a ray that starts inside a part, and its errors for wrong arguments. The design reports the part at distance 0.
84. Where a material's pattern starts on a part, and whether it turns with the part's faces as ours does. The design measures it from the block's centre along the block's own axes.
85. How each material looks in other light and from other distances. The tints and patterns were fitted to one mid grey block of each, 4 studs a side, at 14:30 from about 10 studs; a coloured part, night and a far view were not compared.
86. The corner studs are counted from on the faces other than the top and the front, and which squares of a `Universal` face are bosses. The design counts from the bottom left seen from outside, and puts a hollow in the first square.
87. Whether a `ForceField` or a `Glass` part casts a shadow, and what `Transparency` does to a `ForceField`. In the design a force field casts none, glass casts one only when its `Transparency` is 0, and `Transparency` fades a force field further.
88. The curves of animation easing. The design takes `TweenService`'s cubic, elastic (a period of 0.3) and bounce curves, with a pose's `In` as their out and its `Out` as their in, for `Cubic` and `CubicV2` alike, although the reference calls `Cubic` reversed between the editor and play. A `Constant` pose holds whatever its direction, where the reference says the direction picks the keyframe it snaps to. Every pose in the default animations is `Linear`, so none of this could be checked against them.
89. What a `Pose.Weight` between 0 and 1 does. The design treats any weight above 0 as a full key; Studio saves only 0 and 1 in the default animations.
90. Whether `KeyframeReached` fires for a named keyframe at time 0 when a track starts. The design fires it only when a track wraps round to it.
91. How an animation authored for one `HipHeight` is changed on a character of another. The design scales its moves by the two heights, on an R15 `Humanoid` alone. It takes 1.35, which the reference gives as the standard character's, for the 2 that Studio now writes.
92. The error `Player:LoadCharacter` raises on a client. The design raises `LoadCharacter failed: a character can only be loaded by the game server`.
93. Which side destroys a player's character that fell below `FallenPartsDestroyHeight`, and when `Died` fires on the client for it. In the design the server does, from where the client says the character is, and the client's `Died` follows a frame later.
94. Whether `PlayerAdded` fires on a client for its own player. In the design it fires before any client script has started, so none hears it.
95. How our effects compare with Studio's by ear: the depth of the chorus and the flanger, the curve of the distortion, the length and colour of the reverb, and the quality of the pitch shifter. The design follows the documented numbers, and the levels measured in Studio with an `AudioAnalyzer`.
96. Which `SoundEffect` goes first of several with one `Priority`. The design has a fixed order by class.
97. How terrain water's buoyancy and drag compare with Studio's. The design pushes up with water of density 1 in the share of a part's volume under the surface, tested at up to 4 points along each axis, and slows a part at 10 a second times how much of it is wet times water's density over its own. The drag, the number of points and pushing balls and cylinders through their centre are choices; a 4 stud block of wood, plastic and metal in the terrain place's pond has not been watched in Studio. Nor has a thin, dense `MeshPart`, which the design lifts by what its mesh encloses, or a part whose `CanCollide` is off, alone or massless and welded to another, which the design does not push.
98. Where a ray that starts inside terrain water meets it. The design meets water only where the ray enters it again, so a ray cast up from under the surface finds nothing there.
99. How terrain streams: in what pieces, and whether a piece is in range by its nearest point or its centre. The design [streams](client-and-server.md#streaming-the-terrain) chunks of 128 studs, in range when their nearest point is within `StreamingTargetRadius` of a focus.
100. What a joining client is given of the terrain before it plays. The design gives the chunks within `StreamingMinRadius` with the tree, and the rest of the range after, nearest first.
101. Whether a client keeps being sent changes to terrain it holds beyond its range under `LowMemory`. The design does not send them, and sends the terrain as it is once the client is in range again.
104. How terrain water looks in light other than the terrain place's 14:30 and with an `Atmosphere` of another density. The design's [water](rendering.md#terrain) was held to [Studio's](../terrain-place.md#the-water) on the pond at 14:30, over time and at several values of each property; `WaterTransparency` between 0.3 and 1, a low sun, night, and the haze at a `Density` other than 0.3 are not compared. Studio also mirrors banks from closer in than ours, and shows more glints low across the pond, facing away from the sun.
105. At what speed a swimmer goes from treading water to stroking, and which way it faces with the mouse locked. The design strokes above 2 studs a second, and turns it the way it swims.
140. The curves of [tweens](tweens.md#curves): how far `Back` goes past the end, the period of `Elastic`, how `Elastic` and `Exponential` begin and end, and whether `InOut` is half of `In` and half of `Out` for `Back` and `Elastic`. `TweenService:GetValue` at steps of 0.05 for every style and direction settles it.
141. When a tween moves within a frame, against `PreSimulation`, `Heartbeat` and a thread that `task.wait` resumes. The design moves it before the thread.
142. Whether a tween with a delay reads its start values, and cancels an older tween, when it is played or when the delay is over; and whether the delay comes again before each repeat. The design says when it is over, and once.
143. Whether a tween cancelled for one property goes on with its others. The design stops it altogether.
144. When a tween of a time of 0 ends, and when a boolean and an enum item turn. The design says in the next step, and halfway.
145. Whether `Cancel` on a tween in `Begin` or `Completed` fires `Completed`, and what a tween does when its instance is destroyed. The design fires nothing for the first and cancels the second.
146. The words of the errors of `TweenService:Create`, for an unknown, a read-only and a mistyped property.
147. `GuiObject:TweenPosition` and its like: what is cancelled with `override` true, whether the callback runs when the tween is overridden, and whether an object outside the game is refused.
148. What `tostring` gives for a `NumberRange`, a `Rect`, a sequence, a keypoint, a `Font` and a `TweenInfo`, and the words of the errors for a sequence out of order, with 1 or 21 keypoints, or not from 0 to 1.
149. The order `Color` and `BrickColor`, `FontFace` and `Font`, `ScreenInsets` and `IgnoreGuiInset`, and the four radii and `CornerRadius` of a `UICorner` fire in when one of them is set.
150. What `Clone` does with a service, and with `game`. The design raises an error.
151. Whether `Changed` fires when an attribute is set. The design does not fire it. Also the words of the errors for a bad name and a bad type.
152. What `RunService:IsServer` and `IsClient` give where one process plays the whole game. The design says true for both.
153. The height of the top bar, which is the inset of a `ScreenGui`, and whether it is the same at every window size and display scale. The design has 58 of the game's pixels.
154. Where a `ScreenGui` with each `ScreenInsets` begins and how large it is; above all `TopbarSafeInsets`, which the design gives the whole width of the bar.
155. Whether `MouseEnter`, `MouseMoved` and `InputBegan` with `MouseMovement` fire on an object that another one covers. The design fires them on all.
156. What a button with `Active` off fires. The design fires `MouseButton1Click` and not `Activated`, and lets the press through to the game.
157. What a press tells: down to which object `InputBegan` goes, whether `InputEnded` goes to the object pressed or to the one the button comes up over, and whether `MouseButton1Up` fires on a button that was not pressed. The design goes by what is under the pointer.
158. When a `TextBox` takes the focus, on the press or the release; what Escape does; and what `FocusLost` gives for each way of losing it. The design takes it on the press, and says Enter only for Enter.
159. How far a notch of the wheel scrolls, whether it moves smoothly, and what it does on a frame that scrolls only across. The design moves 100 pixels at once, and scrolls across.
160. How the bars of a `ScrollingFrame` look with the default images, how short a thumb gets, and when the insets take room.
161. What `UIScale` does to offsets, words, corners and strokes inside, what `AbsoluteSize` reads under it, and what one directly in a `ScreenGui` does. The design scales all of them, and not the `ScreenGui`'s own size.
163. Whether a layout leaves out a hidden object, and one inside a folder. The design leaves out both.
164. The room between the pages of a `UIPageLayout`, what `CurrentPage` reads during a turn, and when `PageEnter`, `PageLeave` and `Stopped` fire.
165. How `UITableLayout` shares out what is left with its two fills, and how `UIFlexItem` ratios divide a line.
166. How much a button with `AutoButtonColor` darkens under the pointer and pressed, and whether its image and words do too. The design keeps 0.8 and 0.65 of the background and the image.
167. Whether a `UICorner` hides the border of `BorderSizePixel`, whether that border fades with `BackgroundTransparency`, and how wide the outline of `TextStrokeTransparency` is. The design says yes, yes and 1 pixel.
168. How a `UIGradient` at an angle spans its object, and which way `Offset` goes when it is turned.
169. How a GUI in the world is lit by night, in shadow, with a `LightInfluence` between 0 and 1 and with each `Brightness`, and whether haze and the tone curve lie over one that is `AlwaysOnTop`. The design is held to Studio by day, at a `LightInfluence` of 0 and 1, from 20 to 500 studs away.
170. What a `MaxDistance` of 0 means, whether a `SurfaceGui` shows from behind its face, and what `ZOffset` adds in studs. The design says no limit, no, and 0.01 each.
171. Which pixels `DistanceLowerLimit` and `DistanceUpperLimit` hold a `BillboardGui` at, and which of two that overlap is in front. The design puts the nearer one in front.
172. Whether an interface with `ResetOnSpawn` on is there before `CharacterAdded` fires on the client, and whether one is copied to a player with no character (`CharacterAutoLoads` off). The design copies with the character and not before.
173. The errors of the interface's methods for wrong arguments, and what `SetCoreGuiEnabled` says for a name it does not know.
174. Which 255 `Highlight`s show of more: the design says the first made, those anywhere in the tree and those with nothing to mark counting.
175. What two `Highlight`s on one thing show, and a part or model with one inside a model with another: which fill, and whether both outlines. The design shows the innermost, and of two on one thing the last made.
176. Whether a `Highlight` in a part also marks the parts inside that part, and what one with `Workspace` as its parent or `Adornee` does. The design says no, and nothing.
177. Whether a part with a `Transparency` of 1 is highlighted, such as a `HumanoidRootPart`, and whether one of 0.9 is in full. The design says no and yes.
178. Whether a `ForceField`'s look is highlighted, and whether a mesh is outlined along the cut-out of its image. The design says no and yes.
179. How wide a `Highlight`'s outline is at several window sizes, and whether it lies outside the shape or astride its edge. The design has 3 pixels in 900, outside.
180. What two `Highlight`s that overlap on the screen look like in each pair of `DepthMode`s. The design puts the nearer over the farther, and any `AlwaysOnTop` over any `Occluded`.
181. Whether glass, water and other things that can be seen through hide an `Occluded` one. The design says no.
182. Whether highlights lie over or under a `BillboardGui`, a `SurfaceGui`, water and see-through parts. The design puts them under the first two and over the rest.
183. What a `Servo` without limits does past half a turn. The design goes the short way.
184. Whether a `TorsionSpringConstraint`'s torque is `Stiffness` times the angle in radians or in degrees, and what `MaxTorque` starts as. The design says radians.
185. What a rod's `LimitAngle0` and `LimitAngle1` are measured between. The design measures both from the attachment's X axis to the way from the first attachment to the second.
186. Whether a ball socket's `MaxFrictionTorque` holds each axis or the turn as a whole, and whether its twist limits count with `LimitsEnabled` off. The design says each axis, and no.
187. Where a `LinearVelocity` pushes, and whether one relative to `Attachment1` counts that part's own motion. The design says the centre of mass, and yes.
188. Where the reaction of a `LineForce` acts. The design puts it at `Attachment1`.
189. Whether a winch can push, and how `WinchResponsiveness` scales. The design only pulls, and halves it as for the servos measured.
190. How fast a mover with `RigidityEnabled` closes. The design goes half the way left in each 240th of a second.
191. What `AnimationConstraint.IsKinematic` is in a new one. The reflection database says false, which the design follows; the public documentation says true.
192. What setting the `CFrame` or the `Position` of a welded part that is not the root moves. The design moves the assembly for both.
193. What joins two anchored parts' assemblies. The design keeps them apart, and gives what is welded to both to the nearer.
194. What `WeldConstraint.State` holds and whether the parts of a saved one go where it says. The design keeps them as they stand.
195. What `AlignOrientation` lines up for each `AlignType`, the two older items among them, and with `PrimaryAxisOnly`. The design turns the primary axis alone for `PrimaryAxisParallel`, by the nearer way; across the other for `PrimaryAxisPerpendicular`; and points it at `LookAtPosition`, or at `Attachment1`, for `PrimaryAxisLookAt`.
196. The slowest speed at which a limit's `Restitution` throws back. The design says 0.1.
197. Whether `MotorMaxAcceleration` counts from the speed the axis has or from the one last asked for. The design counts from the speed it has.
198. How stiff a spring may be against a light part before Studio softens it. The design stops at a quarter of what one part of a step could take back.
199. Whether a chain of ropes or rods loses energy as it swings. The design loses none.
200. What each constraint with `Visible` on looks like, whether a disabled one is drawn, and how a slack rope hangs. The design draws none that is disabled.
201. Which way a beam's width lies with `FaceCamera` off, and which edge of its image is where. The design lays it along the attachments' Z, the image's top towards -Z and its left at `Attachment0`.
202. How a trail's image lies: the design has its left at the head and its top at `Attachment0`, and `Static` marks each piece with the distance gone when it was laid.
203. What a beam's `Static` mode and `SetTextureOffset` do together with `TextureSpeed`.
204. What `Drag` does by time. The design halves a particle's speed every 1/`Drag` seconds, towards the wind's where `WindAffectsDrag` is on.
206. Which axes `SpreadAngle`'s X and Y turn about for each `EmissionDirection`: X and Z for up and down, X and Y for front and back, Y and Z for left and right in the design.
207. Where each `Shape` and `ShapeStyle` gives off particles and which way they go. The design has spheres and cylinders give them off outwards, boxes and discs along `EmissionDirection`, a cylinder's axis along it, a box's `Surface` its one face on that side, and `ShapePartial` narrow the end on that side.
208. What order a `Random` flipbook's frames come in, and whether `PingPong` shows its end frames twice. The design does not.
209. Whether `VelocityInheritance` takes a part's physics velocity or how it was seen to move. The design uses the first where there is one, or else the second.
210. The most an emitter's `Rate` gives. The design holds it to 400 a second.
211. What `AlphaErosion` does, which no public page says. The design wears away an image's faintest parts first.
212. What an effect with an empty `Texture` shows: nothing for a particle and a plain ribbon for a beam or trail in the design.
213. The size, colour, speed, number and life of the particles of `Fire`, `Smoke`, `Sparkles` and `Explosion` at each of their values.
214. How a local light falls off to its `Range`, how bright a `Brightness` of 1 is, how soft a `SpotLight`'s edge is, and whether `Range` stops at 60. The design has it fall as (1 - x²)² / (1 + 3x²), x being the share of `Range`.
215. Where a `SpotLight` shines from: the part's centre in the design, and the face for a `SurfaceLight`.
216. How `LightInfluence` lights a particle. The design lights it from all sides alike.
217. How fast an `Explosion` throws a part for its `BlastPressure`, size and distance (the design gives it the speed of that pressure on its area for a moment, up to 300 studs a second, the same anywhere in reach), how long the `Explosion` stays in the tree (3 seconds), and whether it does anything with a `BlastPressure` of 0.
218. Whether a joint breaks when one of its parts is in an explosion's reach or both must be, whether `Hit`'s distance is to the part's centre, and whether a `ForceField` saves a character. The design says one, yes and yes.
219. How the sizes of `BlurEffect` and `BloomEffect` count on screens of other heights, how bright a bloom is, and what its `Threshold` is measured against. The design counts pixels of a picture 1080 high.
220. Which counts when there are several of one post effect. The design takes the strongest blur and bloom, the first depth of field and rays, and every colour correction in turn.
221. How fast depth of field blurs past `InFocusRadius` and how far. The design reaches a blur of 9 pixels at 1080 high.
222. In what order a `ColorCorrectionEffect` works, and in which colours. The design takes brightness, contrast, saturation and then tint, in sRGB numbers.
223. What `ColorGradingEffect`'s `Retro` tones are. The design cuts light off at white.
224. How far the sun's rays reach for each `Spread`, and how bright they are.
225. How high and thick the clouds are, what `Density` does between 0 and 1, `Cover` below 0.65, how light the clouds are from below, and whether they drift in still air. The design has them 1,800 studs up and 700 deep, drifting slowly. One Studio picture, at a `Cover` of 0.9 and a `Density` of 0.8, is about 20 of 255 levels lighter than ours.
226. Whether a post effect blurs a GUI in the world. The design blurs that and not the screen's.
227. What counts as a ladder: the space between rungs, how far one may stand ahead of another, and how near a character takes hold. The design says 0.25 to 2.5 studs, 0.5 and 0.75.
228. How long a character lies in `FallingDown` and in `Ragdoll`, when one trips by itself, and whether `PlatformStand` tips it over. The design says 3 seconds, 1 second, never, and yes.
229. How near `MoveTo` counts as there, and whether a `Move` ends its wait. The design says 1 stud over the ground, and no.
230. How high a seat holds a character, and how soon one that got up may sit in it again. The design says half a stud of room for the legs, and 3 seconds.
231. Where a dropped tool lands and how soon it can be picked up, and whether one picked up goes into an empty hand. The design says 5 studs ahead, 1 second, and yes.
232. How `BodyTypeScale` and `BodyProportionScale` change a body. The design makes it a quarter taller, and then 0.85 times as wide.
233. How an R15 limb shares its piece of the classic clothes template between its parts. The design goes by their heights.
234. What `ApplyDescription` does with limb colours that were never set. The design leaves the limbs as they are.
235. What `Running` tells on a floor that moves. The design tells the speed over that floor.
237. How `RocketPropulsion` steers, brakes and turns, what `CartoonFactor` does, and how near `TargetRadius` it says it is there.
238. How fast `RotateP`, `RotateV` and `VelocityMotor` turn, and whether `Motor.MaxVelocity` counts by the step at 60 a second.
239. How near two parts must be to touch (the design has 0.02 studs, and 0.1 for a limb), and whether a part listened to while it already rests on another is told of that.
240. Whether a client is told of touches between two parts its server moves, and between parts a `NoCollisionConstraint` keeps apart. The design tells of both.
241. In what order the two parts of a touch are told, whether `Humanoid.Touched` comes after its limb's own, and where in the step all of them fire. The design has them before `PostSimulation`.
242. What a query with an unregistered `CollisionGroup` meets: everything, in the design.
243. Whether an overlap query returns `Terrain`, and where a sent shape meets water. The design returns it where its ground is, and tests the water ahead of the shape's middle.
244. How far a `Default` and a `PreciseConvexDecomposition` mesh is from its picture in Studio, and what such a `MeshPart` weighs there.
245. Whether `BreakJoints` also destroys a `WeldConstraint`, and which joint `MakeJoints` makes for each pair of `SurfaceType`s. The design destroys it, and joins nothing to a `SmoothNoOutlines` face.
246. Whether `BindToCollisionSummaries` calls back in a step with no contact. The design does not.
247. What setting the velocity of a character's root part does while it stands: the design takes it off the ground when it goes up, and slows the rest at the rate it walks.
248. What `ApplyImpulse` on one client's own character weighs: the design counts every part of its assembly.
249. What a `TrussPart` with a missing side is solid as. The design has its whole box.
250. What `Random` does with arguments that are not whole or out of order. The design drops the fraction and swaps the two.
251. What `tostring` gives for `Axes`, `Faces`, `Ray`, `Region3`, `PhysicalProperties`, `RaycastParams`, `Content`, `PathWaypoint`, `DateTime` and the curve keys.
252. How `Vector3int16` and `Vector2int16` treat numbers past 16 bits and division. The design rounds down and wraps, and cuts a quotient off towards zero.
253. How `DateTime` writes each format token in languages other than English, and whether `ToIsoDate` gives milliseconds. The design gives them when they are not zero.
254. Whether a running script stops when it moves to a place in the tree where its kind does not run, and what becomes of what a module's code started when the script that required it stops. In the design the first stops and the second goes on.
255. Whether a `Script` runs on the server from a player's `Backpack`, and one whose `RunContext` is Client from `Workspace`. In the design both do.
256. The words of the errors of `require` for a path, of `loadstring` when it is not allowed, and of `BindToClose` on a client.
257. The first values of `UserGameSettings`, such as its sensitivities. The design gives 1.
258. What `Model:MoveTo` does for a model with no `PrimaryPart`, and whether it always turns the model upright. The design moves it by its largest part and does.
259. What `Model:ScaleTo` does to forces, torques, springs, speeds, lights and sounds. The design keeps the motion alike.
260. What an instance's name longer than 100 characters becomes. The design cuts it.
261. Whether an `IntValue` given 2.7 holds 2 or 3. The design holds 2.
262. Which `CloseReason` a server gives when its host stops it, and whether functions bound during the close run.
263. The errors of a selector that cannot be read, and what a selector's property test does with a value of another type.
264. Whether `Model:BreakJoints` kills a `Humanoid` in the same step.
265. What an instance used as a table's key becomes across a remote. The design writes `<Instance> (Name)`.
266. How many events wait on a remote nothing listens to before more are dropped, and how many are reported. The design keeps 256 and says so once.
267. Whether an error in `OnServerInvoke` is also printed on the side it ran on. The design prints it there and raises it in the invoker.
268. What an `InvokeClient` does when its player leaves or its client lacks the `RemoteFunction`. The design raises an error.
269. How near a player must be to be given a loose part, how long it is kept, and how soon after a part is made. The design gives it within 40 studs, keeps it to 50, and decides every 0.2 seconds.
270. What `GetNetworkOwner` gives for a part just given with `SetNetworkOwner`, before the next step. The design gives the player.
271. The `PlayerExitReason` a client's own `PlayerRemoving` is given, and that of a player whose own client kicked it. The design gives `Unknown`.
272. Whether `Changed` on a value object fires for its `Name`, and whether `Changed` on another instance fires for an attribute. The design fires neither.
273. How soon the default loading screen goes when there is something in `ReplicatedFirst`. The design waits 5 seconds.
274. What `SoundService.RespectFilteringEnabled` is in a place that never set it: the reference pages say true and the class data false. The design gives the property the default true.
275. Whether a character that is no player's is given to a player near it as a loose part is, and what becomes of its owner when it dies. The design gives it as any part, and takes a dead one back to the server.
276. Who owns a loose seat with more than one player in what it is part of. The design gives it to who sits in a `VehicleSeat`, and else to the first.
277. Whether a server's `ApplyImpulse` reaches a part a script gave to a player. The reference page says no, and yes for one that is a player's only for being near; the design does the same.
278. On which side `ReachedTarget` of a `BodyPosition` or a `RocketPropulsion` fires when a client moves the part. The design fires it on the side that moves it.
279. How far in the past Studio's client shows the parts another side moves. The design shows them 0.1 seconds ago, as it does characters.
280. Whether a marker at the start of an animation fires as the track starts, and again at each loop. The design fires it each time.
281. What a looped animation of one keyframe does. The design holds the pose and fires no `DidLoop`.
282. Whether `AnimationTrack:Play` on a track that plays starts it again. The design does.
283. What a cubic curve key with no tangent does. The design takes 0 for it. Also how a `RotationCurve` eases a turn between two cubic keys.
284. Whether `AnimationPlayed`, markers and `KeyframeReached` fire on a client for a track the server plays. The design fires them as the client's copy plays.
285. What a joint a track has let go does in the step after: the design puts it back to rest once and then leaves it to scripts.
286. What `Animator:ApplyJointVelocities` does to a joint that is still enabled. The design does nothing.
287. The words of the errors of the curve methods, `GetTimeOfKeyframe` and `LoadAnimation` outside the game.
288. How the graph editor stores a property tied straight to a parameter, a parameter that sets itself back, and the transitions of a state machine; and the bytes of `InputPinData` with pins of a node's own. A graph saved from Studio would show all four.
289. How long an animation graph's transition is when nothing sets it, and whether an input starts again when it is selected. The design takes 0.15 seconds, and starts it again.
290. The weights of a `Blend2D` between its inputs, and what a `PrioritySelect` plays when no condition holds. The design uses gradient bands, and stays with what it plays.
291. The `Length` and `TimePosition` of a graph's track, and what setting `TimePosition` or `Looped` does to one. The design moves nothing.
292. What `Workspace.Retargeting` changes on an R15 character of another height, and whether it does anything to an R6 one. The design scales the moves of an R15 one by its `HipHeight`.
293. Whether a track goes on after the script that played it is destroyed. The design lets it.
294. In what order the interface, `ContextActionService`, the Input Action System and `UserInputService` hear an input, and whether an action that sinks it makes `gameProcessedEvent` true. The design has them in that order, actions and contexts in one line by priority, and does.
295. How far and how long a finger goes for a tap, a long press, a pan and a swipe, and what `TouchPinch`, `TouchPan` and `TouchRotate` pass at their beginning and end.
296. Whether a tap that no interface takes fires `Mouse.Button1Down` and `Button1Up`, and when. The design fires both.
297. How much of a stick and of a trigger is dead, and from how far a trigger is `Begin`. The design has 0.1 for all, without stretching what is left.
298. What `GetStringForKeyCode` gives for each key and each kind of gamepad.
299. How the selection finds the next object, how soon a held stick moves it again, and what `ButtonSelect` selects first. The design takes the nearest that way, again after 0.4 seconds and then every 0.12.
300. Which way each axis of the device's acceleration, gravity and rotation goes, on a phone held upright and on its side.
301. Whether `Player.Idled` fires every 30 seconds after the first two minutes.
302. What the axes of `PointerAction` are and how large a pinch is.
303. Which camera a touch screen has by `Default`. The design has `Follow`, and `Classic` with a mouse.
304. How the `Follow` camera comes round, how fast a vehicle's camera does, and at what distances a character fades.
305. What `Camera:Interpolate`, `ZoomToExtents` and `TiltUnits` do at their limits, and what error each older method raises for a camera that is not `Scriptable`.
306. What `Camera.OrthographicSize` measures in each `OrthographicMode`, and whether what is behind an orthographic camera shows.
307. Whether a drawn `MouseIcon` is centred on the pointer at the image's own size.
308. What the `Mouse` and `InputObject` positions are under a `ScreenGui` with `IgnoreGuiInset`, for a finger as for the mouse.
309. The older fog: whether it is a straight line between `FogStart` and `FogEnd`, and what it does to the sky. The design says a line, and covers the sky by it.
310. How wide shadows' edges are under the older `Technology` items and a `LightingStyle` of `Soft`. The design has 6 studs.
311. Which way `Rotation` turns a `Decal`, and whether `UVOffset` and `UVScale` are taken before or after it.
312. How a `Decal` lies on a `MeshPart`, and on a `SpecialMesh` of a file. The design lays it flat along the face's axis over the box of the mesh.
313. How `Reflectance` looks on each material, and how clear the edge of `Glass` is.
314. How thick a truss's posts, rungs and supports are, in each `Style`, and how a truss lying down is built.
315. What the `Prism`, `Pyramid`, `ParallelRamp` and `RightAngleRamp` of a `SpecialMesh` look like, or whether they show at all.
316. How large the pin of a `Hinge` and a `Motor` surface is, its colour, and on which classes and materials it shows.
317. The sizes and shades of the [adornments](rendering.md#adornments): where `LineThickness` lies, how large a `SelectionSphere` and `Handles` are, which way a cone, a pyramid, a line and an image point, and how strong `XRay` is.
318. A real union: that `ChildData2` or `ChildData` holds its parts as the study says, for a union, a negative, an intersection and a union of unions, in places saved by old and new Studios; that they stand about the union's own middle; that the box they make is `InitialSize`; and which colour a cut face has. The design leaves one that does not come out at the stated size as its box.
319. What `UsePartColor` does to the parts inside a union of unions, and how `SmoothingAngle` treats an edge at just that angle.
320. Whether a `Camera.ViewStretch` of 2 makes things look wider or narrower, and which axis it stretches in each `OrthographicMode`.
321. What sky an orthographic camera shows, how near and how far it draws, and whether haze is measured from the camera's plane.
322. What `BasePart:SubtractAsync` and its like do when nothing would be left, and whether `GeometryService`'s then give an empty array. The design raises an error, and gives one.
323. Whether `SubstituteGeometry` changes the part's `Size`. The design gives it the other's.
324. Where the frame of a part from `FragmentAsync`, `SplitApartAsync` and `SweepPartAsync` is. The design keeps the frame of the part it began with unless `UseOffCenterCoordinates` is false.
325. What `GenerateFragmentSites` gives for a part of each size, and what `CalculateConstraintsToPreserve` takes for a `tolerance` that is not given. The design spaces them by the part's size, and takes 0.1.
326. Which of a file's levels of detail `Automatic` draws at each distance, whether the distance is to the mesh's box or its middle, and how much lower `Performance` is.
327. How a `MeshPart` shows an `EditableMesh` whose size has changed since. The design keeps the scale it had when the part was made of it.
328. Whether `EditableMesh:RaycastLocal` ends where its direction does and meets the backs of faces, and what it gives for a miss. The design ends it there, meets them, and gives nil.
329. Which face's normal, colour and UV a new corner takes when its vertex has several, whether two faces that share one vertex are adjacent, and what `RemoveBone` does to the bones under it. The design takes the oldest face's, says no, and hangs them from the bone above.
330. The words of the errors of solid modelling and of `EditableMesh`, and what a part shows once its `EditableMesh` is destroyed. The design draws it no more, and it still collides.
331. What a loose part feels of a character that stands, walks, jumps and lands on it, and how hard a character pushes one it walks into. The design presses with its weight, up to 4 of them, gives a landing's blow, and pushes with at most 20,000.
332. How a character of `Motor6D`s with `BreakJointsOnDeath` off falls: whether it stays whole, which way and how fast it goes. The design keeps it whole and tips it backwards at 5 radians a second.
333. The shape of an `Explosion`'s crater, and what it does to water. The design takes a ball of `BlastRadius` out of the ground and leaves the water.
334. Every number of `FluidForces`: how fast a plate, a ball and a cube fall in the end, how far a tilted plate glides, whether faces turned away from the air are pulled, and how strong and how large the eddies of `AirTurbulenceIntensity` are. The design is in [air](physics.md#air).
335. Whether characters feel the air.
336. Which `TeleportState`s `OnTeleport` gives on each side, in which order, for a teleport a server's script asks for and one a client's own asks for. The design's order is in [teleports](teleports.md#what-scripts-see).
337. Whether `TeleportAsync` raises, or only fires `TeleportInitFailed`, when no server is found, and what it returns without `TeleportOptions`. The design fires the event, and returns nothing.
338. When `LocalPlayerArrivedFromTeleport` fires against `game.Loaded`, and where the arriving GUI is parented meanwhile. The design fires it first, and keeps the GUI under `CoreGui`.
339. What `GetJoinData` holds for a client's own teleport, whether `Members` is there for a player sent alone, and what `TeleportData` keeps of an instance. The design leaves out where from and the data, gives `Members` for a group alone, and drops the instance with an error in the output.
340. What a teleport does that names a `SpawnLocation` which is disabled, of another team or not there. The design spawns the player as usual.
341. The words of the errors of `TeleportService`.
342. How high a step an agent walks up without jumping, and how steep a slope. The design takes 1.9 studs and 60 degrees.
343. How high, how far down and how wide an agent jumps. The design takes 6.5 studs up, 20 down and what the default character's jump reaches.
344. How deep water is before a path swims, and how high its points are there. The design takes one step, 1.9 studs, and the surface.
345. How far from a floor an end of a path may be. The design takes the floor nearest, up to about 3 studs aside, 16 below the point and 2 above it.
346. Whether a jump is told by the waypoint it leaves from or the one it lands on. The design marks the landing, and a climb and a link at their far ends.
347. What the `Label` of a waypoint on plain ground is. The design leaves it empty.
348. Whether characters are in the way of a path. The design leaves out every part under a model with a `Humanoid`, and collision groups altogether.
349. How much room a path leaves round corners, and how narrow a doorway may be. The design lets an agent through one a little narrower than twice its radius.
350. How long a jump costs over walking, before `Costs`. The design adds 10 studs.
351. Whether the action at the end of a climb is `Walk` or `Custom`. The design gives `Walk` with the label `Climb`.
352. How much a path may take before it is given up as `NoPath`. The design looks at 250,000 floors.
353. What `Path.Status` is before anything is computed. The design gives `NoPath`.
354. Which index `Blocked` gives. The design gives the waypoint that the closed stretch leads to, the first if several closed at once.
355. Which cost counts where modifiers overlap, or where a label and a material both have one. The design takes a label's over the material's, and the dearest of several labels.
356. Whether a modifier's part that does not collide must touch the ground. The design counts one that floats up to a step above it.
357. What `ComputeRawPathAsync` gives for a path longer than its limit. The design cuts it and gives `ClosestOutOfRange`.
358. The words of the errors for wrong agent parameters, whether an unknown key raises one, and the error of `CheckOcclusionAsync` for a start out of range.
359. What `ClickToMove` does where there is no path. The design leaves the character where it is.
360. Whether a `ControllerManager` moves a character whose `Humanoid` has `EvaluateStateMachine` on, or is dead. The design has it do nothing.
361. From where `GroundOffset` and `SearchDistance` are measured. The design takes the underside of the root part, and its front for a ladder.
362. Whether a `GroundController` that loses its floor stops being `Active`. The design says so.
363. How strongly and how softly a `GroundController` lifts, and how `Friction` limits it. The design takes out height at 20 a second with up to 4,000 studs a second squared, and lets it push across with the mixed friction times its weight.
364. How far a `ClimbController` holds the part from what it climbs. The design leaves half a stud.
365. How a `SwimController` lays the body for a `FacingDirection`, and how fast it gains speed. The design turns the top that way with the front down, and takes 0.2 seconds.
366. The shape a `ControllerPartSensor` looks with, whether it sees parts that do not collide, and how its classic modes differ. The design sends a ball as wide as the part, passes those by, and has them look alike.
367. What `OnSensorOutputChanged` does for a sensor nobody reads. The design fires it only when something reads the sensor.
368. Where `CenterOfPressure` is measured from, and what `AtmosphereSensor` says with `FluidForces` off. The design measures from the centre of mass, and tells the air of `Workspace` all the same.
369. What of a character collides while a manager moves it. The design takes a box about its head and trunk.
370. Which joints a `VehicleSeat` counts and turns, and whether it holds the wheels of one nobody sits in. The design takes `Rotate`, `RotateP` and `RotateV`, and lets those of an empty seat with no pedals set run free.
371. What the units of `Torque` and `TurnSpeed` are. The design takes studs a second squared and radians a second.
372. Whether `Humanoid.TargetPoint` crosses to the server. The design keeps it on the client.
373. What each mover, `PlaneConstraint` and `RigidConstraint` with `Visible` on looks like, how long its arrows are, and whether one of no strength is drawn. The design's [looks](constraints.md#what-is-drawn) are ours.
374. Whether a press on a handle reaches `UserInputService` with `gameProcessedEvent` true, and whether one nobody listens to is pressed through. The design says yes to both.
375. Whether `Handles` and `ArcHandles` tell of the button coming up when the pointer has left them, and whether they tell of other handles coming under the pointer while they are pulled. The design says yes, and no.
376. Whether `Handles.MouseDrag`'s distance is positive outwards on every face, whether it goes on by where the handle was when pressed after the part moves, and whether `ArcHandles.MouseDrag`'s angle goes on past half a turn. The design says yes to all three.
377. Whether solid parts hide `Handles` and `ArcHandles` from the eye and the pointer. The design says yes.
378. How wide a `SelectionPartLasso` is and whether it is hidden by parts. The design draws 3 pixels, hidden.
379. Whether `Clouds` cast a shadow on the ground. The design casts none, as no public source says they do.
380. How the poses of a face are mixed: whether moves and turns are added, and whether a combination counts by the product of its controls. The design does both.
381. What `EditableMesh:SetFacsPose` does with no bones, what `GetFacsPose` gives for a unit with no pose, and the errors for a bone that is not virtual, a unit given twice and a left and a right one together. The design clears it, gives two empty tables, and refuses all three.
382. Whether a `Bone` in a head overrides its face. The design says so.
383. Whether a `Mask` of an animation graph takes the controls of a face by their names, or with `Head`. The design takes either.
384. How an R15 animation is fitted to a rig that a `HumanoidRigDescription` describes: whether turns are carried from T-pose to T-pose, what a clavicle or a spine that the animation has not does, and what `OriginOffset` and each joint's `Size` and range do. The design carries turns, holds such joints in the T-pose, and ignores the rest.
385. Whether a pose with a described rig's own name for a joint is used as it is. The design uses it.
386. What each finger's angles are for a control of `DigitsRigDescription`, how long its last bone is taken to be, which way each of `Y` and `Z` turns, what `Range` and `Size` do, and what `GetFingerControl` gives before anything was set. The design is in [fingers](rig-and-animation.md#rigs-that-descriptions-describe).
387. The error of the finger methods for an index that is not 1 to 5. The design raises one of its own.
388. What a new `EditableImage` holds. The design takes clear black.
389. Whether a whole number is the middle of a pixel or its corner for `DrawCircle`, `DrawLine`, `DrawRectangle` and `DrawImage`, and how a number between is rounded. The design takes the middle for the first two and the pixel the point is in for the others.
390. How wide the soft edge of a circle and a line is, and how thick a line is. The design takes half a pixel each side, and one pixel.
391. Which way `DrawImageTransformed` turns, and where its edges fall. The design turns clockwise and lays the image by its edges.
392. Whether combining is done on sRGB numbers. The design does so.
393. The sums of `SoftLight` and of `NormalMapBlend`. The design takes the W3C's soft light, and brings the blended normal back to a length of one.
394. What a pixel partly covered by `Overwrite` becomes. The design mixes the two, each weighed by its alpha.
395. Whether `Position` of a projector is the middle of its box or its near side, and what is drawn on the far side of a mesh. The design takes the middle, and draws all in the box within the `FadeAngle`.
396. How `DrawImageProjected` fades up to `FadeAngle`, and what it and `BlendIntensity` are if not given. The design takes 90 degrees and 1, and 180 for `SampleImageProjected`.
397. What `CreateEditableImageAsync` makes of an image of over 1024 pixels. The design makes it smaller by a whole number.
398. The words of the errors of `EditableImage`, and what its methods do with a region partly outside. The design raises an error for pixels read or written, and leaves out what is drawn outside.
399. What an `ImageLabel`, a decal and a part show once their `EditableImage` is destroyed. The design shows no image.
400. How `ComposeDecalAsync` takes layers of different sizes, and what is under the first layer's maps. The design makes each map as large as the largest, over full roughness, no metalness, a flat normal and no glow.
401. How `UVScale` and `UVOffset` of a layer are applied. The design scales first, then moves, and repeats the maps.
402. What the maps of a composed decal read as. The design has them read as `Opaque` content, where the reference says they are cleared.
403. Which item `PromptCreatePlatformContentAsync` and `CreateAssetAsync` give where there is nowhere to upload. The design gives `UploadFailed`.
404. What `Content` a client made reads as on the server. The design gives `Content.none`.
405. Whether a part's `Size` stretches its cages. The design stretches a cage, with its origin, as it does the part's own mesh.
406. How a point of a garment between the cages is carried. The design has it follow the nearest place on the inner cage, and turn as that does.
407. What `Puffiness` does. The design has 1 lift a garment over all beneath it, 0 press those beneath flat, and below 0 press the garment itself flat, never under 3% of its thickness.
408. What `ShrinkFactor` does. The design scales the height over the inner cage by one less it, so 1 is flat and -1 twice as thick.
409. Which of two garments of one `Order` is under. The design takes the first in the tree.
410. How a garment is worn on a body with no `WrapTarget`. The design keeps its shape and has it move with the limbs.
411. What counts as the body. The design takes the nearest model, and in it the parts with a `WrapTarget` or an animated joint that are not worn or held.
412. Whether a joint that is off still holds a garment to its body. The design counts it, and a body that comes apart keeps the last fit.
413. What a garment with no bones does with `AutoSkin` off. The design fits it and leaves it rigid.
414. How `AutoSkin` shares out weights where limbs meet. The design blends those of the nearest places on the body.
415. Whether `BindOffset` moves the garment or its cages. The design moves the drawn mesh within them.
416. How far the shape is kept where a fitting map is red. The design keeps each patch's shape by the share its red says.
417. Which way a `WrapDeformer` works, and whether clothes fit it. The design goes from the `WrapTarget`'s cage to the deformer's, and lays clothes on that.
418. What a `WrapDeformer`'s methods give where a cage is missing. The design gives the mesh and the frame as they were.
419. What `CreateEditableMeshAsync` gives of a stretched part. The design gives the mesh in studs, as large as the part.
420. What the world origins of a wrap in no part are. The design gives the origin itself.
421. Whether `IsLayered` is corrected on the description given or on the copy the `Humanoid` keeps. The design corrects the copy.
422. How the list of players is ordered: by the first stat, the greatest first, and ties by who joined first. The design does so, with text after numbers and a missing stat last.
423. How many stats the list of players shows at most. The design shows four.
424. Whether a team with nobody on it is headed in the list, in which order teams come, and whether the heading of players on no team is `Neutral`. The design heads every team, in the order of `Teams`, and the rest last.
425. How the list writes large numbers, fractions and values that are no numbers, and what a team's total is for them.
426. On which touch screens the list starts closed. The design closes it where the shorter side is 500 pixels or less.
427. Whether an `IsPrimary` that is false counts. The design reads its value.
428. How long `LoadCharacterAsync` yields. The design goes on in the next step.
429. Whether a mood animation loops at `Core` priority, and which moment of it a face with `StaticFacialAnimation` shows. The design takes the first.
430. Whether a character sits down when its root part or a held tool touches a seat. The design counts the root part and not the tool.
431. The JSON of a font family's asset. The design reads `faces`, each with `weight`, `style` and `assetId`, and draws an id that is a font file as a family of one face.
432. Which picture of a moving GIF an image asset shows. The design takes the first.
433. What an image shows whose id is a model with several decals. The design takes the first in the file's order.
434. Whether `rbxasset://` and `rbxgameasset://` are matched without regard to case. The design matches a file of the assets folder so.
435. What `VolumetricAudio` `Automatic` does. The design takes it as off.
436. How far past a listener a source must go in a step for the Doppler effect to take it as put there. The design takes the speed of sound.
437. Whether Firefox and Safari give an audio worklet and a worker a WebAssembly module, as Chrome does. The browser client's sound and its helpers were tried in Chrome alone.
438. Which parts beyond those with `AudioCanCollide` off a sound goes through, such as those near the source.
439. How far terrain that is not streamed in looks in Studio, and how soon it shows. The design draws it in voxels 32 studs wide, told nearest first at 4 KiB a turn.
441. What terrain shows whose variant has maps but no `ColorMap`, and whose variant has no image at all. The design shows the slot's colour under the maps, and the base material as it is.
442. How `MaterialPattern.Organic` looks on terrain and at what scale. The design mixes copies of the image turned aside, in patches of about a tile and a half, as on parts.
443. Which `TerrainDetail` counts where two name one face. The design takes the first child.
444. Whether grass blades grow on a slot of a place's own whose base is grass, and in what colour under an override. The design grows them on the grass material alone, in its colour.
445. What a slot shows once the `MaterialVariant` it names is deleted and one of that name is made again. The public page says the slot loses the name; the design finds the new one by it.
446. Which material a corner of terrain takes where three or more meet as equals. The design's rule gives another than Studio's at five cells of the terrain place, and no simple change of the rule gives all five.
447. How the stations of [the materials place](../materials-place.md) look in Studio, with their images uploaded: metal, glow and relief on terrain beside the same on parts.
448. How bright a `ViewportFrame` is beside the same parts in `Workspace`: whether its light goes through the tone curve, whether neon and `Reflectance` differ, and whether `LightDirection` is the way the light goes. The design has no tone curve, and takes it for the way it goes.
449. How far a `UIShadow` of a given `BlurRadius` reaches, and whether `Spread` is for each side or for both together. The design blurs by half the radius as a deviation, and spreads each side.
450. How the six `FrameStyle`s and five `ButtonStyle`s look and how far each pads what is in it. The design's are our own drawing.
451. Where a radial gradient ends in a box that is not square, and where a conical one begins. The design ends it at half the mean of the two sides, and begins at the right, clockwise.
452. Whether the limits of a `UIDragDetector` are of one drag or of all of them together. The design takes all.
453. How soon a second click must follow for `Activated` to count 2. The design says half a second.
454. How far past its end a finger takes an elastic canvas, and how fast it springs back.
455. What a `StyleRule` in a rule matches when its selector begins with a class, a tag or a name; which of two sheets' tokens of one name counts; and whether a property set by a script to its class's own default holds against a style.
456. Whether a style's transition changes a boolean or an enum at once, as the design has it, and whether the first thing a style says of an object is there at once.
457. What of a seated rider collides: its parts, as the design has it, or something simpler, and whether a rider's arm that sticks out of a car stops it.
458. How every cell of [the viewports place](../viewports-place.md) looks in Studio.
459. Whether `SetAsync` of an ordered data store returns nil, and whether `IncrementAsync` returns a key info. The design returns nil, and only the value.
460. How many user ids `SetAsync` takes before error 512, which the guide leaves out. The design takes any number.
461. What `GetAsync` and its kin say in a data store opened with `AllScopes` for a key with no scope, and for a version that is not one.
462. Whether a data store's one-time start of 6000 requests, seen in Studio, is the same on a live server, and what `OnUpdate`'s budget of 15 grows by for each player.
463. What a memory store's errors read as in a published game, and whether a transform that cancels returns nil. Studio would not reach the service from an unpublished place.
464. How `MessagingService` words its limits, and whether a message past them is lost or refused.
465. What `ReadAsync` of a queue returns when its time is up. The design gives an empty table and nil.
466. How a notification of `SetCore` looks and moves, and how many show at once. The design's card is our own drawing, three at a time.
467. In what order `BindToAnimation` and `BindToSimulation` run beside the signals of a step in a published game, and whether a slower rate is spread over the steps.
468. Which `Player.LocaleId` Roblox gives for each language and country a machine can be set to. Only `en-us` for `en-gb` was seen.
469. In what order the site's own translations, a place's tables and a `RootLocalizationTable` are asked where all three have a text.
470. Whether a text of the interface shown with rich text is looked for with its tags or without. The design looks for it as `Text` has it.
471. What `FilterStringAsync` says when the service fails, and whether a `TextFilterResult` made in the middle of a game may be asked after its writer has left.
472. How `ContentProvider:PreloadAsync` orders its callbacks. The design calls each as its asset ends.
473. Which weights `GetFamilyInfoAsync` lists for each of Studio's families. The design lists those of the font each is drawn with.
474. Whether `Emit`, `Clear` and `SetTextureOffset` called on a server reach every client, and one that joins just after. The design sends them to those there.
475. What `GetGuiObjectsAtPosition` of a `SurfaceGui` counts its position in. The design takes the pixels of its canvas.
476. How a layout with `SortOrder` `Custom` and no function sorts. The design goes by `LayoutOrder`.
477. How fast the gamepad's pointer moves, how it looks, which button brings it, and whether the mouse ends it.
478. What `Seat:Sit` called on a client does for a seat of the server's. On a seat made by the client Studio did nothing.
479. What an `AdGui` with no ad shows, and when. The design shows its `FallbackImage` always.
480. How many steps Roblox's own menu gives the graphics quality beside Automatic. The design gives 10.
481. What a single-line `TextBox` makes of the line breaks in what is pasted. The design makes each a space, and drops one at the end.
482. Whether `Text` holds what an input method is composing before it is done, on a desktop and on a phone, and what becomes of it when the box is left or pressed in meanwhile.
483. What `ShowNativeInput` changes on a phone and on a desktop.
484. Whether `ReturnPressedFromOnScreenKeyboard` fires before `FocusLost`, whether it fires in a `MultiLine` box, and whether Return on a real keyboard fires it while the on-screen one is up.
485. Whether `ClearTextOnFocus` clears a box whose `TextEditable` is off.
486. Not against Studio but on real machines: composing Japanese, Chinese and Korean natively on Windows and Linux and in a browser on Windows, a Mac and phones, with the candidates at the caret; and the touch keyboard of Windows on a touch screen scaled past 100%, where the design takes the place it reports to be in the screen's scaled pixels.
487. Whether a `VideoFrame` whose video ended and is played again starts over, as the design has it, whether `TimePosition` then stays at the end until it is, and whether `Paused` fires at the end too.
488. Whether naming another video puts a `VideoFrame`'s `TimePosition` back to 0, and whether `Play` on one that plays fires `Played` again.
489. Whether a `VideoFrame` saved with `Playing` on plays for a player who joins, as the design has it, though the property is not replicated.
490. Whether a `VideoFrame` with `Visible` off goes on playing and is heard, and whether one under no interface plays.
491. How loud a `VideoFrame` with `Volume` 1 is beside a `Sound` with `Volume` 1 of the same clip.
492. Whether `MouseClick` fires as the button goes down or as it is let go, and whether it does when the pointer left the part between. The design fires it on letting go over the same detector.
493. When a `DragDetector` fires `MouseClick`. The design does if the pointer moved 5 pixels at most.
494. What a press does on a part whose nearest `DragDetector` is off. The design passes over it to the next above.
495. What `MaxActivationDistance` is measured to: the nearest point of the part, as the design has it, or its middle.
496. Whether two players may drag with one `DragDetector` at once. The design lets the first.
497. Which prompt shows when several share a button. The design takes the nearest to the middle of the view.
498. The default prompt's card: its sizes, its fade and how the ring fills. The design's is our own drawing of what Studio shows, without a fade.
499. What a drag with the physical response does to an anchored part. The design moves it as the geometric one does.
500. What a `Scriptable` permission policy with no function allows. The design allows all.
501. What the translation limits of a `DragDetector` without a `ReferenceInstance` count from in a second drag. The design counts from where that drag began.
502. How big the newer chat's window is on each size of screen, and whether it fades as [the older one](chat.md#the-older-chat) does.
503. How many messages in how many seconds are `Floodchecked`, and the longest text. The design takes 7 in 15 seconds and 200 characters.
504. Whether `Text` of a message holds what was typed with `<` and `&` escaped. The design has it so, as the window reads it as rich text.
505. What `PrefixText` holds for a message of a player, of the system and of a whisper.
506. Which colour each player's name has. The design takes one of its own palette by `UserId`, or the team's.
507. In a place with `ChatVersion` `LegacyChatService`, whether `/` opens the chat while it is closed, which it did not for a key pressed by a tool, and whether the chat starts closed in a published game as it does in Studio.
508. Where a bubble stands over a head, how wide it grows, and what a stack looks like past `MinimizeDistance`.
509. What a `TextChannelWindow` holds and how large its bar is.
510. Whether `SendAsync` in `RBXSystem` is refused, and with which `Status`.
511. How the health bar looks, and whether it goes at once when the character is whole.
512. How the backpack opens on a touch screen, and how long a finger rests before it drags a tool.
513. How the notice that gameplay is paused looks, and after how long it shows. The design shows it at once, in the middle of the window.
514. What `StreamingIntegrityMode` `Default` does, and how far beyond what has come a character may be before the game pauses. The design pauses nothing for the first and leaves 16 studs.
515. How a model with `LevelOfDetail` `StreamingMesh` or `SLIM` looks from afar. The design draws its 64 largest parts as bare shapes.
516. How low on memory a client must be to stream out under `LowMemory`, and how much it gives up. The design starts under 512 MB free and takes a quarter off the radius at a time.
517. What the errors say of the chat's methods called on the wrong side, `CanUserChatAsync` for a user who is not here, a callback set to what is no function, and a `TextChatMessage` written to. The last two the design refuses. Studio was seen to end while a callback was a number, so do not try that one there.
518. In what order a client hears `SendingMessage`, `OnIncomingMessage` and the rest, and whether the words that explain a refused message fire `MessageReceived`. The design fires it.
519. What `GetChatGroupsAsync` gives for players of one group. The design gives each a list of one id, the same for all.
520. Whether `AddConstraintFunction` hands a function the motion when an earlier one failed, and whether a permission function that fails allows. The design goes on with the motion as it was, and does not allow.
521. What `TargetShaping` does. The design has a patch that a fitting map holds keep that share of the size it was made at, in place of the size the body gives it.
522. What the image of a `Decal` with a `WrapTextureTransfer` shows where the part has no `WrapTarget`, and where the transfer cannot be made. The design draws it on its face in the first case and not at all in the second.
523. How a triangle over a seam of a cage's image is laid by a `WrapTextureTransfer`. The design keeps it whole on the side its middle is on.
524. How large the image is that `CreateTextureInCageSpaceAsync` or `CreateTextureInTargetSpaceAsync` gives, and what it holds beside the mesh's surface. The design makes it as large as the one given, clear but for two pixels past each edge.
525. What a `MakeupDescription` whose asset holds several images puts on the head. The design makes a `Decal` of each.
526. What `require` of an asset id says on a client, and of a model with no `MainModule`. The design raises an error in words of its own.
527. Whether `LoadAsset` keeps the `Model` it gives out of the tree until a script parents it, and with which name. The design gives a `Model` named `Model` with no parent.
528. What `GetProductInfo` raises for an asset there is none of, and `GetBundleDetailsAsync` for a bundle.
529. What `GetCharacterAppearanceAsync` holds for a user who wears nothing, and the order of what `GetCharacterAppearanceInfoAsync` lists.
530. Where the image of a shirt or trousers shows between two parts of an R15 limb that is bent. The design shows the row of the image at the joint on the faces that touch.
531. What `SecurityCapabilities.fromCurrent()` and a filter without `Security` hold in a `Script` and in a `LocalScript` of a running game. The design gives both what a game's script may use; Studio was asked from its command bar alone.
532. What `ReflectionService` says of a method that waits: the documented `CanYield` is not in what Studio gives, and is left out here. And what it does when given an instance in place of a class's name.
533. The errors of `EncodingService` for text that is no Base64, a level out of range and data that is not Zstandard, and what it makes of two frames in one buffer. Studio stopped answering when asked with such input, so ask in a place that may be lost.
534. The order in which `SerializeValue` writes a table's keys. The design writes them in the order of their names.
535. The default `dt` of `SmoothDamp` in a `Heartbeat` and in a bound render step, and where a rotation that passes its target stops.
536. How `PlayerListConfiguration`'s `Enabled` and `Open` go with `SetCoreGuiEnabled`, Tab and a client's own change of them, and whether the server's reach the client.
537. What `CompositeValueCurve:GetValueAtTime` gives where a component has no curve or an empty one, and how it rounds an `Offset`. The design gives 0 for it.
538. What a parallel phase says when a script reads an `Unsafe` property, sets a callback or calls `require`, and what `ConnectParallel`, `BindToMessage` and `BindToSimulationParallel` say to a script that may not call them.
539. Whether `Connect`, `Once` and `Wait` may be called in a parallel phase on a signal kept from before, and in which kind of phase such a `Wait` resumes. The design allows them, and resumes it in parallel.
540. Whether `RaycastParams` may be changed in a parallel phase. The design allows it.
541. What becomes of a message sent to an actor before anything is bound to its topic, and of a function in a message or in a bindable's arguments between actors. The design drops the message, and gives nil for the function.
542. Whether a script moved from one actor to another while it runs may go on calling `task.desynchronize`. The design keeps it with the actor it started in.
543. How often a thread may go between parallel and serial within one resumption point. The design has 16 parallel phases in one.
544. The words of a `SharedTable`'s errors, what `tostring` gives for one, the order its elements are gone through in, and whether it takes a buffer, an instance or a table that holds itself.
545. How `GuiService.TopbarInset` moves when `SetCoreGuiEnabled` takes the chat or the list of players away. The design closes the bar up; Studio was only seen with both on, where it begins at 164.
546. What `GetAlliesAsync`, `GetEnemiesAsync` and `GetGroupInfoAsync` do for a group that does not exist, and what `PromptJoinAsync` does when a server calls it. The design gives empty pages, an error, and `None`.
547. How terrain treats a loose part sunk into it: whether one whose middle is under the surface always comes out, which way and how fast, and whether one wholly under it rises, stays or falls. The design lifts the first at 10 studs/s the way the surface faces, and lets the second fall.
548. Which `Bone` a mesh goes with when two parts joined to it each have one of the name, whether a joint that is off still lends bones, and whether a mesh and a part with bones that are welded but both loose in `Workspace` share them. The design takes the one fewer joints away, counts the joint, and shares none in `Workspace`.
549. How deep listeners may nest where events are heard at once, and whether listeners of different signals count together. Roblox's page on deferred events gives a limit of 10 without saying of which mode. The design takes 10, of all signals together.
550. The order of `Destroying` and `DescendantRemoving` where events are heard at once: whether every descendant hears `Destroying` before the top leaves its parent. The design has them all hear it first, then tells the ancestors, then removes.
551. In the `Animate` script: whether setting the `AnimationId` under `toolnone` while a tool is held changes the pose at once, and at which speeds the walk of an R6 character gives way to the run. The design has at once, and from 6.4 to 12.8 studs a second as for an R15 character, which is measured. How a climb and a swim fade, and above which speed, between 0.2 and 0.5, an R6 character walks: the design has 0.15 and 0.3 seconds, and 0.3 studs a second.
552. How grass sways in a steady wind over 9 studs a second, and whether its sway and lean go by `GrassLength`. The design leaves the sway as it is at 8.5, lets the noise drift by at most 8 studs a second for the wind, from 16 on, and moves grass of any length by the same angles; Studio was recorded at a length of 0.3 alone.
553. Whether a `ControlScript` or `CameraScript` in `StarterPlayerScripts` still replaces its default in a new place, whose default scripts are in `StarterPlayer.PlayerModule`. Studio still puts the whole module there, with its input actions, whichever of the two the place has; whether both halves then run was not seen. The design has each replace its own, as the documentation of `StarterPlayerScripts` says.
554. What a place with no `Sky` shows. The design has one colour by day and the default 3,000 stars on a dark sky by night, with no sun or moon; Studio's own picture of it was not compared.
555. How Studio draws an emoji in words: whether `TextColor3` and rich text's colours tint it, whether `TextStrokeTransparency` and `UIStroke` go round it, and how wide it is. The design draws it in its own colours with no stroke, as wide as the line is high.
556. Where a smoothed `IKControl` that is in the place when it starts begins. A control made or cloned in later begins at the joint above its chain, in Studio and here; of three in the place, two began elsewhere in Studio, as if they were solved before the rig was ready. The design has one rule for all.
558. Which limits a Roblox character of other proportions has. Those of a standard R15 character were read in Studio, and the design gives them to every character it builds.
559. The rule by which Studio poses a chain with limits, and how `Pole` turns one of more than two bones. Studio turns each joint about its neighbours, and the pose goes on changing from frame to frame; the design turns the whole chain. Without a `Pole` or limits the two are the same.
560. What an `IKControl` with a NaN in an offset should do. Studio passes it on to the joints; the design skips the control.
561. Whether an `IKControl` follows welds from a limb to a tool as its `EndEffector` or `Target`. The design does.
562. Whether a constraint in `Workspace` on a `Bone`, or words and prompts on an attachment in one, go by the `Transform`s of the bones above. `WorldCFrame` and `TransformedWorldCFrame` do in Studio, and do here; the others go by `CFrame` alone.
563. When `VideoPlayer.PlayFailed` fires. It is documented, and was not seen in 40 seconds of play of an id that is none, nor after a failed `LoadAsync`; the design fires it for each failed try.
564. Why `VideoPlayer.TimeLength` reads 0 in some play-tests in Studio while the player stands still after it has played, with no display wired, and the right length in others. The design gives the length.
565. Whether the server's scripts hear `DidEnd` of a `VideoPlayer` on a published game's server as they do in a play-test in Studio.
566. How a `VideoDisplay` in a `CanvasGroup` with a `GroupTransparency` looks. The design fades it with the rest of the group.
567. How Rojo's plugin finds which instance of an open place is one of the project's, and what it does with attributes and tags that only the place has. The design matches services by class and the rest by name and class, those alike in order, and sets attributes and tags whole. [The steps to compare it with Studio](project-folders.md#a-world-in-a-place-file) are written down.
568. Whether a place that `placewright-cli export` wrote opens in Studio as the place it was. In the repo's folder, with `out` a folder outside it:
     1. `cargo run -p placewright-cli -- import fixtures/places/01-baseplate/Baseplate.rbxlx out/baseplate`
     2. `cargo run -p placewright-cli -- export out/baseplate/default.project.json out/baseplate.rbxl`, and the same again to `out/baseplate.rbxlx`.
     3. Open each file in Studio by File, Open from File. It must open with no error, and the Output window must have none.
     4. Beside it open the fixture itself. In the Explorer each service must have the same children, though in another order, and the view and the properties of `Workspace.Baseplate`, `Workspace.SpawnLocation` and `Lighting` must be the same.
     5. Press Play: the character must spawn and walk. Stop, and save the place under another name: it must save with no error.
     6. Do the same with `04-terrain/Terrain.rbxlx` (the terrain and its water must be there), `06-gui/Gui.rbxlx` (the interface must look the same) and `08-constraints/Constraints.rbxlx` (in Play the stations must move as in the fixture, which shows that references are kept).
569. Whether a Lunit suite passes and fails in Studio as under `placewright-cli test`. With Node, Rojo 7.7.0 and a game of yours that has Lunit tests, in the game's folder and outside this repo:
     1. Compile it: `npx rbxtsc`. Run `placewright-cli test default.project.json --json > ours.jsonl`.
     2. Write `compare.server.luau` with this, and give it a place in a copy of the project file, as `"Compare": { "$path": "compare.server.luau" }` under `ServerScriptService`:
        ```lua
        local include = game:GetService("ReplicatedStorage"):WaitForChild("rbxts_include")
        local TS = require(include.RuntimeLib)
        local lunit = TS.import(script, include, "node_modules", "@rbxts", "lunit", "out")
        lunit.TestRunner.new({ game:GetService("ReplicatedStorage"), game:GetService("ServerScriptService") }):run()
        ```
     3. `rojo build compare.project.json -o compare.rbxlx`, open that file in Studio, turn on Studio's access to API services if tests use the stores, and choose Run, which plays the server alone.
     4. The Output window has Lunit's report. Each test must have ended as in `ours.jsonl`, and the counts be those of its `done` line. Tests of the interface and of `Players.LocalPlayer` need a client, which Run has none of: move the script to `StarterPlayerScripts` as `compare.client.luau` and choose Play for them.
     5. Do the same with Lunit's own tests: clone its repository at version 4.4.1, `pnpm install`, `npx rbxtsc`, and `placewright-cli test package.json`, which gives 93 passed, 1 failed (`TestRunnerApi.runtimeTagsSkipTestsForTheOtherRuntime`) and 1 skipped. In Studio, that one test is expected to fail too.
570. Whether Roblox takes what `placewright-cli assets upload` sends, and shows it in Studio. It takes your own key, and uses up two of your sounds of the month. Use a copy of a game of yours in a folder, with `placewright.toml`, and add to `assets`: `door.png`, `ding.wav`, `wave.rbxm` (a `KeyframeSequence` saved from Studio), and `rock.mesh` with the `rock.fbx` of one mesh it was made from. Name each in a part or a script by `asset://`.
     1. In the Creator Dashboard make a key of your own account with `asset:read`, `asset:write` and `legacy-asset:manage`, and add it in the wizard. Your user id is in the address of your profile.
     2. `placewright-cli assets upload placewright.toml --user <id>` must list the four files and send nothing. With `--yes` each must end with an id. Note how long each takes, and any refusal word for word, above all that of the animation.
     3. Run it again: nothing is sent. Change `door.png` and `rock.fbx`, and run it again: those two alone are sent, the image has a new id and the model in `assets.lock.toml` the one it had. Note whether the mesh's id changed.
     4. `placewright-cli export placewright.toml out.rbxl` must leave no path. Open `out.rbxl` in Studio with the same account: the image, the mesh and the animation must show and the sound play, in Play too. Note whether the sound or the mesh asks to be allowed for the experience, and whether the image shows while Roblox is still looking at it.
     5. Publish it as a new private experience and join that: the same must hold.
     6. Change `ding.wav`, start the upload, and pull the network plug as `sending ding.wav` is said. Run it again: it must say that the file may be there, and not send it. Look for it among your creations, and give `--id` or `--anew` as it says.
     7. With a key of an account with no verified identity, or near the month's limit, note the answer once the sounds are used up, word for word: the design knows a limit by words such as `quota`.
     8. Upload 30 small images at once, and note whether any answer is 429 and how long it asks to wait.
     9. Ask after an operation a day later, with a run stopped by Ctrl-C right after a file was sent: note whether it is still known.
